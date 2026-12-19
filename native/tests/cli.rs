use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Child, Command},
    time::Duration,
};
use tempfile::tempdir;
fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_terrarium")
}
fn invoke(args: &[&str]) -> std::process::Output {
    Command::new(bin()).args(args).output().unwrap()
}
fn ok(args: &[&str]) -> Value {
    let out = invoke(args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["schemaVersion"], 1);
    assert_eq!(v["ok"], true);
    v["data"].clone()
}
fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}
fn init(p: &Path) {
    ok(&[
        "init",
        "--world",
        s(p),
        "--config",
        r#"{"mutationRate":0,"insertionRate":0,"deletionRate":0}"#,
    ]);
}
#[test]
fn finite_batch_diff_and_read_only_commands() {
    let t = tempdir().unwrap();
    let w = t.path().join("world");
    init(&w);
    let result = ok(&[
        "run",
        "--world",
        s(&w),
        "--ticks",
        "100",
        "--cpu-percent",
        "100",
    ]);
    assert_eq!(result["changes"]["tickDelta"], 100);
    assert_eq!(result["metrics"]["reason"], "ticks");
    let before = ok(&["status", "--world", s(&w)]);
    let d = ok(&["diff", "--world", s(&w)]);
    assert_eq!(d["changes"]["tickDelta"], 100);
    ok(&["events", "--world", s(&w), "--limit", "3"]);
    ok(&[
        "inspect",
        "--world",
        s(&w),
        "--kind",
        "population",
        "--limit",
        "3",
    ]);
    let after = ok(&["status", "--world", s(&w)]);
    assert_eq!(before, after);
    ok(&["verify", "--world", s(&w)]);
}
#[test]
fn exact_split_resume_and_fork() {
    let t = tempdir().unwrap();
    let a = t.path().join("a");
    let b = t.path().join("b");
    init(&a);
    ok(&["fork", "--world", s(&a), "--to", s(&b)]);
    ok(&[
        "run",
        "--world",
        s(&a),
        "--ticks",
        "200",
        "--cpu-percent",
        "100",
        "--observe",
        "none",
    ]);
    ok(&[
        "run",
        "--world",
        s(&b),
        "--ticks",
        "80",
        "--cpu-percent",
        "100",
    ]);
    ok(&[
        "run",
        "--world",
        s(&b),
        "--ticks",
        "120",
        "--cpu-percent",
        "100",
    ]);
    let aa = t.path().join("a.json");
    let bb = t.path().join("b.json");
    ok(&["export", "--world", s(&a), "--output", s(&aa)]);
    ok(&["export", "--world", s(&b), "--output", s(&bb)]);
    let x: Value = serde_json::from_slice(&fs::read(aa).unwrap()).unwrap();
    let y: Value = serde_json::from_slice(&fs::read(bb).unwrap()).unwrap();
    assert_eq!(
        x, y,
        "observation and batch boundaries must not change physics"
    );
}
#[test]
fn explicit_errors_and_unrelated_directory_protection() {
    let t = tempdir().unwrap();
    let w = t.path().join("world");
    fs::create_dir(&w).unwrap();
    fs::write(w.join("canary"), "untouched").unwrap();
    for args in [
        vec!["init", "--world", s(&w)],
        vec!["status", "--world", s(&w)],
        vec!["run", "--world", s(&w), "--memory-mb", "1"],
    ] {
        let o = invoke(&args);
        assert!(!o.status.success());
        let v: Value = serde_json::from_slice(&o.stderr).unwrap();
        assert_eq!(v["ok"], false);
        assert!(v["error"]["message"].is_string());
    }
    assert_eq!(fs::read_to_string(w.join("canary")).unwrap(), "untouched");
    assert!(!invoke(&["unknown"]).status.success());
}
#[test]
fn short_wall_batch_and_cpu_pacing() {
    let t = tempdir().unwrap();
    let w = t.path().join("world");
    init(&w);
    let result = ok(&[
        "run",
        "--world",
        s(&w),
        "--seconds",
        "0.3",
        "--cpu-percent",
        "25",
        "--checkpoint-seconds",
        "0.05",
    ]);
    assert_eq!(result["metrics"]["reason"], "time");
    assert!(result["metrics"]["ticksExecuted"].as_u64().unwrap() > 0);
    assert!(result["totalWallSeconds"].as_f64().unwrap() < 5.0);
    assert!(result["metrics"]["cpuSeconds"].as_f64().unwrap() < 0.5);
}
struct KillOnDrop(Child);
impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[test]
fn sigkill_releases_writer_lock_and_preserves_a_verified_generation() {
    let t = tempdir().unwrap();
    let w = t.path().join("world");
    init(&w);
    let child = Command::new(bin())
        .args([
            "run",
            "--world",
            s(&w),
            "--seconds",
            "30",
            "--cpu-percent",
            "100",
            "--checkpoint-seconds",
            "0.05",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut child = KillOnDrop(child);
    std::thread::sleep(Duration::from_millis(250));
    assert!(child.0.try_wait().unwrap().is_none());
    let busy = invoke(&["run", "--world", s(&w), "--ticks", "1"]);
    assert!(!busy.status.success());
    unsafe {
        libc::kill(child.0.id() as i32, libc::SIGKILL);
    }
    child.0.wait().unwrap();
    ok(&["verify", "--world", s(&w)]);
    ok(&[
        "run",
        "--world",
        s(&w),
        "--ticks",
        "1",
        "--cpu-percent",
        "100",
    ]);
}
#[test]
fn help_and_version_are_machine_readable() {
    let help = ok(&["help"]);
    assert!(help["commands"].as_array().unwrap().len() >= 10);
    assert_eq!(ok(&["version"])["version"], "0.1.0");
    assert!(
        !invoke(&["run", "--world", "never-created", "--typo", "1"])
            .status
            .success()
    );
    assert!(!Path::new("never-created").exists());
    let _ = json!({});
}
