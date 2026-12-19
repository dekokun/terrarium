use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};
use terrarium_cli::{engine::World, observation::Observations, storage::Store};
static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}
fn err(message: impl ToString) -> String {
    message.to_string()
}
fn emit(command: &str, data: Value) {
    println!(
        "{}",
        json!({"schemaVersion":1,"ok":true,"command":command,"data":data})
    );
}
fn cpu() -> f64 {
    unsafe {
        let mut r: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut r);
        r.ru_utime.tv_sec as f64
            + r.ru_utime.tv_usec as f64 / 1e6
            + r.ru_stime.tv_sec as f64
            + r.ru_stime.tv_usec as f64 / 1e6
    }
}
fn rss() -> u64 {
    unsafe {
        let mut r: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut r);
        r.ru_maxrss as u64 * 1024
    }
}
fn memory_limit(mb: u64) -> Result<(), String> {
    if !(32..=65536).contains(&mb) {
        return Err("memory-mb must be 32..65536".into());
    }
    let n = mb * 1024 * 1024;
    let lim = libc::rlimit {
        rlim_cur: n as _,
        rlim_max: n as _,
    };
    if unsafe { libc::setrlimit(libc::RLIMIT_AS, &lim) } != 0 {
        return Err(format!(
            "memory limit failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}
fn num(
    map: &BTreeMap<String, String>,
    key: &str,
    default: f64,
    min: f64,
    max: f64,
) -> Result<f64, String> {
    let n = map
        .get(key)
        .map(|s| s.parse::<f64>().map_err(err))
        .unwrap_or(Ok(default))?;
    if !n.is_finite() || n < min || n > max {
        return Err(format!("{key} outside {min}..{max}"));
    }
    Ok(n)
}
fn int(
    map: &BTreeMap<String, String>,
    key: &str,
    default: u64,
    min: u64,
    max: u64,
) -> Result<u64, String> {
    let n = map
        .get(key)
        .map(|s| s.parse::<u64>().map_err(err))
        .unwrap_or(Ok(default))?;
    if n < min || n > max {
        return Err(format!("{key} outside {min}..{max}"));
    }
    Ok(n)
}
fn required<'a>(m: &'a BTreeMap<String, String>, key: &str) -> Result<&'a str, String> {
    m.get(key)
        .map(String::as_str)
        .ok_or(format!("missing --{key}"))
}
fn read_json(path: &Path, mb: u64) -> Result<Value, String> {
    let meta = fs::symlink_metadata(path).map_err(err)?;
    if meta.file_type().is_symlink()
        || !meta.is_file()
        || meta.len() > 512 * 1024 * 1024
        || meta.len() > mb * 1024 * 1024 / 3
    {
        return Err("input file is unsafe, too large, or exceeds memory admission bound".into());
    }
    serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)
}
fn summary(world: &World) -> Result<Value, String> {
    world.observe("survey", &json!({}))
}
fn validate_payload(mut p: Value) -> Result<(), String> {
    if p["format"] != 1 {
        return Err("unsupported CLI payload version".into());
    }
    World::from_value(p["world"].take())?;
    Observations::from_value(&p["observations"])?;
    Ok(())
}
fn delta(before: &Value, after: &Value) -> Value {
    let mut stats = serde_json::Map::new();
    if let Some(m) = after["stats"].as_object() {
        for (k, v) in m {
            stats.insert(
                k.clone(),
                json!(v.as_i64().unwrap_or(0) - before["stats"][k].as_i64().unwrap_or(0)),
            );
        }
    }
    json!({"fromTick":before["tick"],"throughTick":after["tick"],"tickDelta":after["tick"].as_i64().unwrap_or(0)-before["tick"].as_i64().unwrap_or(0),"populationDelta":after["population"].as_i64().unwrap_or(0)-before["population"].as_i64().unwrap_or(0),"stats":stats,"currentSequenceCountBefore":before["liveCurrentSequences"],"currentSequenceCountAfter":after["liveCurrentSequences"]})
}
fn parse() -> Result<(String, BTreeMap<String, String>), String> {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or("help".into());
    let command = match command.as_str() {
        "--help" | "-h" => "help".into(),
        "--version" => "version".into(),
        _ => command,
    };
    let mut options = BTreeMap::new();
    while let Some(a) = args.next() {
        if a == "--help" {
            return Ok(("help".into(), BTreeMap::new()));
        }
        let key = a
            .strip_prefix("--")
            .ok_or(format!("unexpected argument: {a}"))?;
        let value = args.next().ok_or(format!("missing value for {a}"))?;
        if value.starts_with("--") || options.insert(key.to_string(), value).is_some() {
            return Err(format!("missing value or duplicate option {a}"));
        }
    }
    Ok((command, options))
}
fn help() -> Value {
    json!({"version":env!("CARGO_PKG_VERSION"),"platform":"Linux x86_64; release is fully static musl","commands":["init --world DIR [--seed N] [--config JSON] [--import SNAPSHOT]","run --world DIR [--seconds 10] [--ticks N] [--cpu-percent 25] [--memory-mb 512] [--checkpoint-seconds 2] [--keep 3] [--observe full|none] [--sample-every 100] [--bin-size 128]","status --world DIR","diff --world DIR","inspect --world DIR --kind population|lineages|genome|trace|resources|regions|cohorts|telemetry [--id N] [--offset N] [--limit N]","events --world DIR [--type TYPE] [--id N] [--since TICK] [--limit N] [--offset N]","watch --world DIR --label NAME [--ids 1,2] [--lineages 4]","fork --world SOURCE --to TARGET","verify --world DIR","recover --world DIR","export --world DIR --output FILE","help","version"],"output":{"schemaVersion":1,"ok":"boolean","command":"string","data":"object; errors use stderr.error{code,message}"},"defaults":{"seconds":10,"cpuPercent":25,"memoryMiB":512,"generations":3,"observation":"full"},"limits":["wall duration includes preparation; final checkpoint I/O may extend it","CPU percent is cooperative single-core pacing, not a cgroup quota","memory limit is Linux address-space RLIMIT_AS; an allocation failure can abort, keeping previous committed checkpoints","a single tick is atomic and can overrun time/cpu budget; no invented partial-tick checkpoint"]})
}
fn validate_options(cmd: &str, o: &BTreeMap<String, String>) -> Result<(), String> {
    let own: &[&str] = match cmd {
        "help" | "version" => &[],
        "init" => &["seed", "config", "import"],
        "run" => &[
            "seconds",
            "ticks",
            "cpu-percent",
            "checkpoint-seconds",
            "keep",
            "observe",
            "sample-every",
            "bin-size",
        ],
        "inspect" => &["kind", "id", "offset", "limit", "alive-only"],
        "events" => &["type", "id", "since", "until", "offset", "limit"],
        "watch" => &["label", "ids", "lineages"],
        "fork" => &["to"],
        "export" => &["output"],
        "status" | "diff" | "verify" | "recover" => &[],
        _ => return Err(format!("unknown command: {cmd}")),
    };
    for k in o.keys() {
        if k != "world" && k != "memory-mb" && !own.contains(&k.as_str()) {
            return Err(format!("unknown --{k} for {cmd}"));
        }
    }
    Ok(())
}
fn main() {
    let started = Instant::now();
    let result = parse().and_then(|(cmd, o)| {
        validate_options(&cmd, &o)?;
        dispatch(&cmd, &o, started).map(|v| (cmd, v))
    });
    match result {
        Ok((cmd, v)) => emit(&cmd, v),
        Err(message) => {
            let code = if message.to_lowercase().contains("lock") {
                "WORLD_BUSY"
            } else if message.contains("missing --")
                || message.contains("unknown")
                || message.contains("outside")
            {
                "INVALID_ARGUMENT"
            } else {
                "WORLD_ERROR"
            };
            eprintln!(
                "{}",
                json!({"schemaVersion":1,"ok":false,"error":{"code":code,"message":message}})
            );
            std::process::exit(2);
        }
    }
}
fn dispatch(cmd: &str, o: &BTreeMap<String, String>, started: Instant) -> Result<Value, String> {
    if cmd == "help" {
        return Ok(help());
    }
    if cmd == "version" {
        return Ok(
            json!({"version":env!("CARGO_PKG_VERSION"),"engine":"terrarium-v2-rust","snapshotVersion":2,"checkpointFormat":1}),
        );
    }
    let mb = int(o, "memory-mb", 512, 32, 65536)?;
    memory_limit(mb)?;
    let path = PathBuf::from(required(o, "world")?);
    if cmd == "init" {
        if o.contains_key("import") && o.contains_key("config") {
            return Err("--import and --config are mutually exclusive".into());
        }
        let world = if let Some(file) = o.get("import") {
            World::from_value(read_json(Path::new(file), mb)?)?
        } else {
            let config = serde_json::from_str(o.get("config").map(String::as_str).unwrap_or("{}"))
                .map_err(err)?;
            World::new(config, int(o, "seed", 1, 0, u32::MAX as u64)? as u32)?
        };
        let baseline = summary(&world)?;
        let mut payload = json!({"format":1,"observations":Observations::default().value(),"baseline":baseline,"lastSummary":baseline,"lastRun":null});
        payload["world"] = world.to_value();
        let mut store = Store::create(&path)?;
        let generation = store.commit(&payload, 3)?;
        return Ok(
            json!({"world":path,"generation":generation,"summary":baseline,"initialized":true}),
        );
    }
    let write = matches!(cmd, "run" | "recover" | "watch");
    let mut store = Store::open(&path, write)?;
    if cmd == "recover" {
        return store.recover_validated(validate_payload);
    }
    if cmd == "verify" {
        let report = store.verify()?;
        let (_, p) = store.load()?;
        validate_payload(p)?;
        return Ok(
            json!({"storage":report,"worldValidated":true,"observationStateValidated":true}),
        );
    }
    let (generation, mut payload) = store.load()?;
    if payload["format"] != 1 {
        return Err("unsupported CLI payload version".into());
    }
    let mut world = World::from_value(payload["world"].take())?;
    if cmd == "status" {
        return Ok(
            json!({"world":path,"generation":generation,"summary":summary(&world)?,"lastRun":payload["lastRun"]}),
        );
    }
    if cmd == "diff" {
        return Ok(
            json!({"baseline":"start of latest run batch, not a mutable read cursor","changes":delta(&payload["baseline"],&summary(&world)?),"lastRun":payload["lastRun"]}),
        );
    }
    if cmd == "fork" {
        let target = PathBuf::from(required(o, "to")?);
        payload["world"] = world.to_value();
        payload["fork"] = json!({"source":path,"generation":generation,"tick":world.tick(),"conditionsChanged":false});
        let mut destination = Store::create(&target)?;
        let next = destination.commit(&payload, 3)?;
        return Ok(
            json!({"source":path,"destination":target,"sourceGeneration":generation,"generation":next,"tick":world.tick(),"conditionsChanged":false}),
        );
    }
    if cmd == "export" {
        use std::io::Write;
        let output = PathBuf::from(required(o, "output")?);
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&output)
            .map_err(err)?;
        serde_json::to_writer(&mut f, &world.to_value()).map_err(err)?;
        f.flush().map_err(err)?;
        f.sync_all().map_err(err)?;
        return Ok(json!({"output":output,"tick":world.tick(),"snapshotVersion":2}));
    }
    let mut observations = Observations::from_value(&payload["observations"])?;
    if cmd == "watch" {
        let selectors = |key: &str| -> Result<Vec<u64>, String> {
            o.get(key)
                .map(|s| {
                    s.split(',')
                        .map(|v| v.parse::<u64>().map_err(err))
                        .collect()
                })
                .unwrap_or(Ok(vec![]))
        };
        let watch = observations.watch(
            required(o, "label")?.into(),
            selectors("ids")?,
            selectors("lineages")?,
            &world.census(),
        )?;
        payload["world"] = world.to_value();
        payload["observations"] = observations.value();
        let next = store.commit(&payload, 3)?;
        return Ok(json!({"generation":next,"watch":watch,"worldTickUnchanged":world.tick()}));
    }
    if cmd == "inspect" || cmd == "events" {
        let kind = if cmd == "events" {
            "events"
        } else {
            required(o, "kind")?
        };
        if matches!(kind, "regions" | "cohorts" | "telemetry") {
            observations.sample(&world.census());
            let report = observations.report();
            return Ok(if kind == "telemetry" {
                report
            } else {
                json!({"tick":world.tick(),"measurement":"current read-only sample; not persisted","items":report["latestFrame"][kind].clone()})
            });
        }
        let mut params = serde_json::Map::new();
        for k in ["id", "offset", "limit", "since", "until"] {
            if let Some(v) = o.get(k) {
                let n = v.parse::<u64>().map_err(err)?;
                if k == "limit" && n > 1000 {
                    return Err("limit outside 0..1000".into());
                }
                params.insert(k.into(), json!(n));
            }
        }
        if let Some(t) = o.get("type") {
            params.insert("type".into(), json!(t));
        }
        if let Some(v) = o.get("alive-only") {
            if !["true", "false"].contains(&v.as_str()) {
                return Err("alive-only must be true or false".into());
            }
            params.insert("aliveOnly".into(), json!(v == "true"));
        }
        return world.observe(kind, &Value::Object(params));
    }
    if cmd != "run" {
        return Err("unsupported command".into());
    }
    let ticks = if o.contains_key("ticks") {
        int(o, "ticks", 1, 1, 1_000_000_000)?
    } else {
        u64::MAX
    };
    let seconds = if o.contains_key("seconds") {
        num(o, "seconds", 10.0, 0.001, 86400.0)?
    } else if ticks != u64::MAX {
        86400.0
    } else {
        10.0
    };
    let percent = num(o, "cpu-percent", 25.0, 1.0, 100.0)?;
    let interval = num(o, "checkpoint-seconds", 2.0, 0.05, 3600.0)?;
    let keep = int(o, "keep", 3, 2, 32)? as usize;
    let mode = o.get("observe").map(String::as_str).unwrap_or("full");
    if !["full", "none"].contains(&mode) {
        return Err("observe must be full or none".into());
    }
    observations.configure(
        int(o, "sample-every", observations.sample_every, 1, 1_000_000)?,
        int(o, "bin-size", observations.bin_size as u64, 1, 8192)? as usize,
    )?;
    unsafe {
        libc::signal(libc::SIGTERM, stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, stop as *const () as libc::sighandler_t);
    }
    let initial = summary(&world)?;
    let initial_tick = world.tick();
    let reads_before = observations.read_attempts;
    let execution = Instant::now();
    let cpu_start = cpu();
    let mut checkpoint = Instant::now();
    let mut saved = 0;
    let mut steps = 0;
    let mut engine_limit: Option<String> = None;
    while steps < ticks
        && started.elapsed().as_secs_f64() < seconds
        && !STOP.load(Ordering::Relaxed)
    {
        let previous_tick = world.tick();
        let outcome = if mode == "full" {
            world.step(Some(&mut observations))
        } else {
            world.step(None)
        };
        if let Err(error) = outcome {
            if world.tick() == previous_tick && error.starts_with("finite ") {
                engine_limit = Some(error);
                break;
            }
            return Err(error);
        }
        if mode == "full" && observations.due(world.tick()) {
            observations.sample(&world.census());
        }
        steps += 1;
        if checkpoint.elapsed().as_secs_f64() >= interval {
            payload["world"] = world.to_value();
            let mut saved_observations = observations.clone();
            if mode == "none" {
                saved_observations.gap(initial_tick, world.tick());
            }
            payload["observations"] = saved_observations.value();
            payload["baseline"] = initial.clone();
            payload["lastRun"] = json!({"status":"in_progress","initialTick":initial_tick,"throughTick":world.tick(),"observationMode":mode});
            store.commit(&payload, keep)?;
            saved += 1;
            checkpoint = Instant::now();
        }
        if percent < 100.0 {
            terrarium_cli::limits::pace(
                || (cpu() - cpu_start) * 100.0 / percent - execution.elapsed().as_secs_f64(),
                || (seconds - started.elapsed().as_secs_f64()).max(0.0),
                || STOP.load(Ordering::Relaxed),
                std::thread::sleep,
            );
        }
    }
    if mode == "none" {
        observations.gap(initial_tick, world.tick());
    } else {
        observations.sample(&world.census());
    }
    let after = summary(&world)?;
    let changes = delta(&initial, &after);
    let compute_seconds = execution.elapsed().as_secs_f64();
    let reason = if engine_limit.is_some() {
        "engine_limit"
    } else if STOP.load(Ordering::Relaxed) {
        "signal"
    } else if steps >= ticks {
        "ticks"
    } else {
        "time"
    };
    let before_save = started.elapsed().as_secs_f64();
    let mut metrics = json!({"status":if reason=="signal"{"interrupted"}else{"completed"},"ticksExecuted":steps,"executionWallSeconds":compute_seconds,"commandSecondsBeforeFinalSave":before_save,"ticksPerSecond":if compute_seconds>0.0{steps as f64/compute_seconds}else{0.0},"cpuSeconds":cpu()-cpu_start,"peakRssBytes":rss(),"resourceMeasurementScope":"before final checkpoint","cpuPercent":percent,"memoryMiB":mb,"reason":reason,"periodicCheckpoints":saved,"observationMode":mode});
    payload["world"] = world.to_value();
    payload["observations"] = observations.value();
    payload["baseline"] = initial;
    payload["lastSummary"] = after.clone();
    payload["lastRun"] = metrics.clone();
    let next = store.commit(&payload, keep)?;
    metrics["peakRssBytes"] = json!(rss());
    metrics["resourceMeasurementScope"] =
        json!("through final checkpoint; persisted lastRun is pre-commit");
    let new_reads = observations.read_attempts.saturating_sub(reads_before);
    let candidates = if new_reads > 0 {
        json!([{"question":"Do repeated READ partners affect behavior or reproduction?","readAttemptsThisBatch":new_reads,"evidence":"bounded READ records available","notEstablished":["heritable information transfer","cooperation","multicellularity"]}])
    } else {
        json!([])
    };
    Ok(
        json!({"world":path,"generation":next,"summary":after,"changes":changes,"metrics":metrics,"totalWallSeconds":started.elapsed().as_secs_f64(),"observations":observations.report(),"researchCandidates":candidates,"noNewResearchCandidateDetected":candidates.as_array().is_none_or(|x|x.is_empty()),"notes":["diff compares this batch's start/end, not fitness","a time budget may be overrun by one whole tick plus checkpoint I/O","counts can include mutation inflow; candidates are not discoveries"]}),
    )
}
