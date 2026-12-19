use serde_json::{Value, json};
use std::{fs, process::Command};
use tempfile::tempdir;
use terrarium_cli::storage::Store;
#[test]
fn disabled_observation_does_not_advertise_old_read_samples_as_a_new_candidate() {
    let t = tempdir().unwrap();
    let p = t.path().join("w");
    let path = p.to_str().unwrap();
    ok(&["init", "--world", path]);
    {
        let mut s = Store::open(&p, true).unwrap();
        let (_, mut v) = s.load().unwrap();
        v["observations"]["instructions"] = json!(1);
        v["observations"]["read_attempts"] = json!(1);
        v["observations"]["read_successes"] = json!(1);
        s.commit(&v, 3).unwrap();
    }
    let r = ok(&[
        "run",
        "--world",
        path,
        "--ticks",
        "2",
        "--observe",
        "none",
        "--cpu-percent",
        "100",
    ]);
    assert_eq!(r["noNewResearchCandidateDetected"], true);
}
#[test]
fn killed_batch_is_not_misreported_as_the_previous_completed_batch() {
    let t = tempdir().unwrap();
    let p = t.path().join("w");
    let path = p.to_str().unwrap();
    ok(&["init", "--world", path]);
    let mut child = Command::new(bin())
        .args([
            "run",
            "--world",
            path,
            "--seconds",
            "30",
            "--cpu-percent",
            "100",
            "--checkpoint-seconds",
            "0.05",
            "--observe",
            "none",
        ])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(250));
    unsafe {
        libc::kill(child.id() as i32, libc::SIGKILL);
    }
    child.wait().unwrap();
    let r = ok(&["status", "--world", path]);
    assert_eq!(r["lastRun"]["status"], "in_progress");
    assert_eq!(r["lastRun"]["throughTick"], r["summary"]["tick"]);
    let obs = ok(&["inspect", "--world", path, "--kind", "telemetry"]);
    assert!(!obs["coverage"]["gaps"].as_array().unwrap().is_empty());
}
fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_terrarium")
}
fn run(args: &[&str]) -> std::process::Output {
    Command::new(bin()).args(args).output().unwrap()
}
fn ok(args: &[&str]) -> Value {
    let o = run(args);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice::<Value>(&o.stdout).unwrap()["data"].clone()
}
#[test]
fn newly_added_watch_is_visible_without_advancing_a_tick() {
    let t = tempdir().unwrap();
    let p = t.path().join("w");
    let p = p.to_str().unwrap();
    ok(&["init", "--world", p]);
    ok(&["run", "--world", p, "--ticks", "1", "--cpu-percent", "100"]);
    ok(&["watch", "--world", p, "--label", "new", "--lineages", "1"]);
    let v = ok(&["inspect", "--world", p, "--kind", "cohorts"]);
    assert_eq!(v["items"][0]["label"], "new");
}
#[test]
fn recover_rejects_semantically_incompatible_world_before_publishing_head() {
    let t = tempdir().unwrap();
    let p = t.path().join("w");
    let path = p.to_str().unwrap();
    ok(&["init", "--world", path]);
    let good;
    {
        let mut s = Store::open(&p, true).unwrap();
        let (g, mut v) = s.load().unwrap();
        good = g;
        v["world"]["version"] = json!(999);
        s.commit(&v, 3).unwrap();
    }
    assert!(!run(&["status", "--world", path]).status.success());
    let recovered = ok(&["recover", "--world", path]);
    assert_eq!(recovered["generation"], good);
    ok(&["verify", "--world", path]);
}
#[test]
fn invalid_alive_only_value_is_an_error_and_genome_missing_is_explicit() {
    let t = tempdir().unwrap();
    let p = t.path().join("w");
    let p = p.to_str().unwrap();
    ok(&["init", "--world", p]);
    assert!(
        !run(&[
            "inspect",
            "--world",
            p,
            "--kind",
            "lineages",
            "--alive-only",
            "perhaps"
        ])
        .status
        .success()
    );
    let value = ok(&[
        "inspect", "--world", p, "--kind", "genome", "--id", "999999",
    ]);
    assert!(value.is_null() || value["missing"] == true);
    let _ = fs::read_dir(t.path()).unwrap();
}
