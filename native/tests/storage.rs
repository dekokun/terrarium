#[path = "../src/storage.rs"]
mod storage;
use serde_json::json;
use std::os::unix::{fs::symlink, process::ExitStatusExt};
use std::process::{Command, Stdio};
use storage::Store;

fn worker(path: &std::path::Path, mode: &str) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "storage_subprocess_helper", "--nocapture"])
        .env("STORAGE_TEST_DIR", path)
        .env("STORAGE_TEST_MODE", mode)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

#[test]
fn storage_subprocess_helper() {
    let Ok(path) = std::env::var("STORAGE_TEST_DIR") else {
        return;
    };
    match std::env::var("STORAGE_TEST_MODE").unwrap().as_str() {
        "commit" => {
            Store::open(std::path::Path::new(&path), true)
                .unwrap()
                .commit(&json!({"n":2}), 2)
                .unwrap();
        }
        "recover" => {
            Store::open(std::path::Path::new(&path), true)
                .unwrap()
                .recover()
                .unwrap();
        }
        "refuse" => {
            assert!(Store::open(std::path::Path::new(&path), true).is_err());
        }
        "hold" => {
            let _store = Store::open(std::path::Path::new(&path), true).unwrap();
            std::fs::write(std::env::var("STORAGE_TEST_READY").unwrap(), b"ready").unwrap();
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
        _ => panic!("unknown worker mode"),
    }
}

#[test]
fn real_sigkill_at_each_commit_phase_preserves_atomic_head_and_releases_lock() {
    for phase in [
        "file_half_written",
        "file_written",
        "checkpoint_synced",
        "checkpoint_published",
        "generation_synced",
        "head_synced",
        "head_renamed",
        "head_directory_synced",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("world");
        let mut store = Store::create(&path).unwrap();
        store.commit(&json!({"n":1}), 2).unwrap();
        assert!(worker(&path, "refuse").status().unwrap().success());
        drop(store);
        let status = worker(&path, "commit")
            .env("TERRARIUM_STORAGE_CRASH_PHASE", phase)
            .status()
            .unwrap();
        assert_eq!(status.signal(), Some(libc::SIGKILL), "phase {phase}");
        let mut reopened = Store::open(&path, true).unwrap();
        let expected = if ["head_renamed", "head_directory_synced"].contains(&phase) {
            2
        } else {
            1
        };
        assert_eq!(
            reopened.load().unwrap(),
            (expected, json!({"n":expected})),
            "phase {phase}"
        );
        reopened.commit(&json!({"n":3}), 2).unwrap();
        assert_eq!(reopened.load().unwrap().1, json!({"n":3}));
        let report = reopened.verify().unwrap();
        assert_eq!(report["ok"], true, "phase {phase}: {report}");
        assert_eq!(
            report["validGenerations"].as_array().unwrap().len(),
            2,
            "phase {phase}"
        );
        println!(
            "SIGKILL phase={phase}: head={expected}, lock released, subsequent commit verified"
        );
    }
}

#[test]
fn interrupted_recoveries_do_not_accumulate_temporary_files() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    let mut store = Store::create(&path).unwrap();
    store.commit(&json!({"n":1}), 2).unwrap();
    drop(store);
    for _ in 0..12 {
        let status = worker(&path, "recover")
            .env("TERRARIUM_STORAGE_CRASH_PHASE", "file_written")
            .status()
            .unwrap();
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        assert!(
            std::fs::read_dir(&path).unwrap().count() <= 5,
            "recovery temps must not accumulate"
        );
    }
    let mut store = Store::open(&path, true).unwrap();
    store.recover().unwrap();
    assert_eq!(store.verify().unwrap()["temporaryFiles"], 0);
}

#[test]
fn dropping_store_unlocks_even_during_an_unrelated_fork_exec_window() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    let store = Store::create(&path).unwrap();
    let mut pipe = [0; 2];
    assert_eq!(
        unsafe { libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) },
        0
    );
    let pid = unsafe { libc::fork() };
    assert!(pid >= 0);
    if pid == 0 {
        // Only async-signal-safe libc in the fork child; no Rust allocator or destructors.
        unsafe {
            libc::close(pipe[1]);
            let mut byte = 0u8;
            libc::read(pipe[0], (&mut byte as *mut u8).cast(), 1);
            libc::_exit(0);
        }
    }
    unsafe {
        libc::close(pipe[0]);
    }
    drop(store);
    let reopened = Store::open(&path, true);
    unsafe {
        libc::close(pipe[1]);
        libc::waitpid(pid, std::ptr::null_mut(), 0);
    }
    assert!(
        reopened.is_ok(),
        "Store drop must unlock despite an unrelated inherited descriptor"
    );
}

#[test]
fn repeated_crashes_do_not_accumulate_unbounded_orphans() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    let mut store = Store::create(&path).unwrap();
    store.commit(&json!({"n":1}), 2).unwrap();
    drop(store);
    for _ in 0..12 {
        let status = worker(&path, "commit")
            .env("TERRARIUM_STORAGE_CRASH_PHASE", "generation_synced")
            .status()
            .unwrap();
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        assert!(
            std::fs::read_dir(&path).unwrap().count() <= 8,
            "crash leftovers must be bounded before the next commit"
        );
    }
    let mut store = Store::open(&path, true).unwrap();
    assert_eq!(store.load().unwrap(), (1, json!({"n":1})));
    store.commit(&json!({"n":99}), 2).unwrap();
    assert_eq!(store.verify().unwrap()["ok"], true);
}

#[test]
fn first_checkpoint_crash_requires_explicit_recovery_not_reinitialization() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    drop(Store::create(&path).unwrap());
    let status = worker(&path, "commit")
        .env("TERRARIUM_STORAGE_CRASH_PHASE", "generation_synced")
        .status()
        .unwrap();
    assert_eq!(status.signal(), Some(libc::SIGKILL));
    let mut store = Store::open(&path, true).unwrap();
    assert!(store.load().is_err());
    assert!(
        store
            .commit(&json!({"n":999}), 2)
            .unwrap_err()
            .contains("explicit recover")
    );
    let report = store.recover().unwrap();
    assert_eq!(report["generation"], 1);
    assert_eq!(report["previousGeneration"], serde_json::Value::Null);
    assert_eq!(store.load().unwrap(), (1, json!({"n":2})));
}

#[test]
fn manifest_paths_are_validated_before_any_file_read() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    std::fs::write(tmp.path().join("canary"), b"private outside data").unwrap();
    let mut store = Store::create(&path).unwrap();
    store.commit(&json!({}), 2).unwrap();
    let original = std::fs::read(path.join("head.json")).unwrap();
    for invalid in [
        "../canary",
        "/etc/passwd",
        "gen-1.json",
        "gen-00000000000000000002.json",
    ] {
        let mut m: serde_json::Value = serde_json::from_slice(&original).unwrap();
        m["file"] = json!(invalid);
        std::fs::write(path.join("head.json"), serde_json::to_vec(&m).unwrap()).unwrap();
        assert!(store.load().unwrap_err().contains("filename"));
    }
    std::fs::write(path.join("head.json"), &original).unwrap();
    assert_eq!(store.verify().unwrap()["ok"], true);
    assert_eq!(
        std::fs::read(tmp.path().join("canary")).unwrap(),
        b"private outside data"
    );
}

#[test]
fn lock_holder_sigkill_releases_kernel_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    drop(Store::create(&path).unwrap());
    let ready = tmp.path().join("ready");
    let mut child = worker(&path, "hold")
        .env("STORAGE_TEST_READY", &ready)
        .spawn()
        .unwrap();
    for _ in 0..200 {
        if ready.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(ready.exists());
    assert!(Store::open(&path, false).is_err());
    child.kill().unwrap();
    assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGKILL));
    assert!(Store::open(&path, true).is_ok());
}

#[test]
fn explicit_recovery_checks_sha_version_and_reports_gap() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    let mut store = Store::create(&path).unwrap();
    for n in 1..=3 {
        store.commit(&json!({"n":n}), 3).unwrap();
    }
    std::fs::write(path.join("gen-00000000000000000003.json"), b"corrupt").unwrap();
    assert!(store.load().unwrap_err().contains("checksum"));
    assert_eq!(store.verify().unwrap()["ok"], false);
    assert!(store.commit(&json!({}), 3).is_err());
    let r = store.recover().unwrap();
    assert_eq!(r["generation"], 2);
    assert_eq!(r["gap"], 1);
    assert_eq!(store.load().unwrap().1, json!({"n":2}));
    std::fs::remove_file(path.join("head.json")).unwrap();
    assert!(store.load().is_err());
    assert!(store.commit(&json!({}), 3).is_err());
    assert_eq!(store.recover().unwrap()["generation"], 2);
    let mut m: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.join("head.json")).unwrap()).unwrap();
    m["version"] = json!(999);
    std::fs::write(path.join("head.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    assert!(store.load().unwrap_err().contains("version"));
    assert_eq!(store.recover().unwrap()["generation"], 2);
}

#[test]
fn recovery_rejects_checksum_valid_unknown_envelope_version() {
    use sha2::{Digest, Sha256};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    let mut store = Store::create(&path).unwrap();
    store.commit(&json!({"n":1}), 2).unwrap();
    store.commit(&json!({"n":2}), 2).unwrap();
    let name = "gen-00000000000000000002.json";
    let mut e: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.join(name)).unwrap()).unwrap();
    e["version"] = json!(900);
    let bytes = serde_json::to_vec(&e).unwrap();
    std::fs::write(path.join(name), &bytes).unwrap();
    let mut m: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.join("head.json")).unwrap()).unwrap();
    m["bytes"] = json!(bytes.len());
    m["sha256"] = json!(format!("{:x}", Sha256::digest(&bytes)));
    let meta = serde_json::to_vec(&m).unwrap();
    std::fs::write(path.join("head.json"), &meta).unwrap();
    std::fs::write(path.join("gen-00000000000000000002.sha256"), &meta).unwrap();
    assert!(store.load().unwrap_err().contains("version"));
    assert_eq!(store.recover().unwrap()["generation"], 1);
}

#[test]
fn unsafe_inputs_readonly_and_retention_are_bounded() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    let mut store = Store::create(&path).unwrap();
    for k in [0, 1, 33, usize::MAX] {
        assert!(store.commit(&json!({}), k).is_err());
    }
    assert!(store.load().is_err());
    for n in 1..=40 {
        assert_eq!(store.commit(&json!({"n":n}), 2).unwrap(), n);
    }
    assert_eq!(store.verify().unwrap()["validGenerations"], json!([39, 40]));
    assert!(Store::create(&path).is_err());
    drop(store);
    let mut reader = Store::open(&path, false).unwrap();
    assert!(
        reader
            .commit(&json!({}), 2)
            .unwrap_err()
            .contains("read-only")
    );
    assert!(reader.recover().is_err());
    drop(reader);
    let unrelated = tmp.path().join("unrelated");
    std::fs::create_dir(&unrelated).unwrap();
    std::fs::write(unrelated.join("precious"), b"canary").unwrap();
    assert!(Store::create(&unrelated).is_err());
    assert!(Store::open(&unrelated, true).is_err());
    assert_eq!(
        std::fs::read(unrelated.join("precious")).unwrap(),
        b"canary"
    );
    let linked = tmp.path().join("linked");
    symlink(&path, &linked).unwrap();
    assert!(Store::open(&linked, true).is_err());
    symlink(&unrelated, path.join(".tmp-123-1")).unwrap();
    assert!(Store::open(&path, true).is_err());
    assert_eq!(
        std::fs::read(unrelated.join("precious")).unwrap(),
        b"canary"
    );
}

#[test]
fn pinned_root_survives_directory_replacement_without_writing_outside() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    let outside = tmp.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("canary"), b"untouched").unwrap();
    let mut store = Store::create(&path).unwrap();
    store.commit(&json!({"n":1}), 2).unwrap();
    let moved = tmp.path().join("moved");
    std::fs::rename(&path, &moved).unwrap();
    symlink(&outside, &path).unwrap();
    store.commit(&json!({"n":2}), 2).unwrap();
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    assert_eq!(std::fs::read(outside.join("canary")).unwrap(), b"untouched");
    assert_eq!(store.load().unwrap().0, 2);
    assert!(Store::open(&path, true).is_err());
}

#[test]
fn unrelated_files_hardlinks_and_scan_overflow_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    let mut store = Store::create(&path).unwrap();
    store.commit(&json!({}), 2).unwrap();
    drop(store);
    std::fs::write(path.join("foreign"), b"safe").unwrap();
    assert!(
        Store::open(&path, true)
            .unwrap_err_string()
            .contains("unrelated")
    );
    std::fs::remove_file(path.join("foreign")).unwrap();
    std::fs::hard_link(path.join("head.json"), tmp.path().join("alias")).unwrap();
    assert!(Store::open(&path, true).is_err());
    std::fs::remove_file(tmp.path().join("alias")).unwrap();
    for n in 0..257 {
        std::fs::write(path.join(format!(".tmp-1-{n}")), b"").unwrap();
    }
    assert!(
        Store::open(&path, true)
            .unwrap_err_string()
            .contains("scan limit")
    );
}

trait StoreError {
    fn unwrap_err_string(self) -> String;
}
impl StoreError for Result<Store, String> {
    fn unwrap_err_string(self) -> String {
        match self {
            Err(e) => e,
            Ok(_) => panic!("expected refusal"),
        }
    }
}

#[test]
fn durable_roundtrip_and_lifetime_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    let mut store = Store::create(&path).unwrap();
    assert!(store.load().unwrap_err().contains("head"));
    assert!(Store::open(&path, true).is_err());
    assert!(Store::open(&path, false).is_err());
    assert_eq!(
        store
            .commit(
                &json!({"world":{"rng":17},"observations":[],"baseline":null}),
                3
            )
            .unwrap(),
        1
    );
    let expected = store.load().unwrap();
    drop(store);
    let reader = Store::open(&path, false).unwrap();
    let reader2 = Store::open(&path, false).unwrap();
    assert_eq!(reader.load().unwrap(), expected);
    assert!(Store::open(&path, true).is_err());
    drop((reader, reader2));
    assert!(Store::open(&path, true).is_ok());
}

#[test]
fn recovery_skips_oversized_corrupt_generation_without_silent_rollback() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    let mut store = Store::create(&path).unwrap();
    store.commit(&json!({"n":1}), 3).unwrap();
    store.commit(&json!({"n":2}), 3).unwrap();
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(path.join("gen-00000000000000000002.json"))
        .unwrap();
    file.set_len(512 * 1024 * 1024 + 1).unwrap();
    assert!(store.load().is_err());
    assert!(store.commit(&json!({"n":3}), 3).is_err());
    let report = store.recover().unwrap();
    assert_eq!(report["generation"], 1);
    assert_eq!(report["rollback"], true);
    assert_eq!(report["gap"], 1);
    assert_eq!(store.load().unwrap(), (1, json!({"n":1})));
}

#[test]
fn incomplete_orphan_does_not_displace_last_good_checkpoint() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("world");
    let mut store = Store::create(&path).unwrap();
    store.commit(&json!({"n":1}), 2).unwrap();
    // A real interrupted publish leaves exactly this incomplete generation.
    std::fs::write(path.join("gen-00000000000000000002.json"), b"incomplete").unwrap();
    assert_eq!(store.commit(&json!({"n":3}), 2).unwrap(), 3);
    let report = store.verify().unwrap();
    assert_eq!(report["validGenerations"], json!([1, 3]));
    assert_eq!(report["invalidGenerations"], json!([]));
}
