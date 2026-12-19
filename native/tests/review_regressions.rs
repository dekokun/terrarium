use serde_json::{Value, json};
use std::{fs, process::Command};
use tempfile::tempdir;
use terrarium_cli::storage::Store;
#[test]
fn missing_body_cleanup_preserves_valid_recovery_generations() {
    let t = tempdir().unwrap();
    let p = t.path().join("w");
    let mut s = Store::create(&p).unwrap();
    for n in 1..=3 {
        s.commit(&json!({"n":n}), 3).unwrap();
    }
    fs::remove_file(p.join("gen-00000000000000000002.json")).unwrap();
    // A failed read (including a missing body) is not permission to discard history.
    // Publication succeeds, but cleanup reports failure and preserves every candidate.
    let error = s.commit(&json!({"n":4}), 3).unwrap_err();
    assert!(error.contains("generation 4 published"), "{error}");
    assert!(error.contains("retention cleanup incomplete"), "{error}");
    assert_eq!(s.load().unwrap(), (4, json!({"n":4})));
    assert!(
        p.join("gen-00000000000000000001.json").exists(),
        "broken generation must not evict a valid recovery generation"
    );
    for g in [1, 3, 4] {
        assert!(p.join(format!("gen-{g:020}.json")).exists());
        assert!(p.join(format!("gen-{g:020}.sha256")).exists());
    }
    assert!(p.join("gen-00000000000000000002.sha256").exists());
}
#[test]
fn reaching_a_finite_engine_horizon_saves_completed_ticks() {
    let t = tempdir().unwrap();
    let p = t.path().join("w");
    let path = p.to_str().unwrap();
    let bin = env!("CARGO_BIN_EXE_terrarium");
    assert!(
        Command::new(bin)
            .args(["init", "--world", path])
            .output()
            .unwrap()
            .status
            .success()
    );
    {
        let mut s = Store::open(&p, true).unwrap();
        let (_, mut v) = s.load().unwrap();
        v["world"]["tick"] = json!(999999999_u64);
        s.commit(&v, 3).unwrap();
    }
    let r = Command::new(bin)
        .args([
            "run",
            "--world",
            path,
            "--ticks",
            "2",
            "--cpu-percent",
            "100",
        ])
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let v: Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(v["data"]["changes"]["tickDelta"], 1);
    assert_eq!(v["data"]["metrics"]["reason"], "engine_limit");
    let s = Store::open(&p, false).unwrap();
    let (_, p) = s.load().unwrap();
    assert_eq!(p["world"]["tick"], 1000000000_u64);
}
