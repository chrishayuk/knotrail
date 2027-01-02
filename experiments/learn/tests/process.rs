//! The continuation child has no access to the training process's memory.
use serde_json::Value;
use std::{env, fs, process::Command, time::SystemTime};

fn native() -> Command {
    Command::new(env!("CARGO_BIN_EXE_native"))
}

#[test]
fn independent_reopening_continues_exactly_and_rejects_a_stale_parent() {
    let nonce = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = env::temp_dir().join(format!("learn-{}-{nonce}", std::process::id()));
    let writer = native().args(["cost", "small"]).arg(&dir).output().unwrap();
    assert!(
        writer.status.success(),
        "{}",
        String::from_utf8_lossy(&writer.stderr)
    );
    let report: Value = serde_json::from_slice(&writer.stdout).unwrap();
    let storage = &report["storage"];
    let resume = |pin: &Value| {
        native()
            .arg("resume")
            .arg(&dir)
            .arg(pin.as_str().unwrap())
            .output()
            .unwrap()
    };
    for _ in 0..2 {
        let child = resume(&storage["parent"]);
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        let continued: Value = serde_json::from_slice(&child.stdout).unwrap();
        assert_eq!(continued["next"], storage["verified_reload"]["next"]);
    }
    let stale = resume(&storage["tip"]);
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("stale parent"));
    fs::remove_dir_all(dir).unwrap();
}
