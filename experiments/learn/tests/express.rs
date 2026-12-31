use std::{env, fs, process::Command, time::SystemTime};
#[test]
fn cold_reference_selection_and_restoration() {
    let nonce = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = env::temp_dir().join(format!("express-{}-{nonce}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("store");
    let invoke = |mode: &str, pin: Option<&str>| {
        Command::new(env!("CARGO_BIN_EXE_selective"))
            .arg(mode)
            .arg(&path)
            .args(pin)
            .output()
            .unwrap()
    };
    let write = invoke("write", None);
    assert!(
        write.status.success(),
        "{}",
        String::from_utf8_lossy(&write.stderr)
    );
    let pin = std::str::from_utf8(&write.stdout).unwrap().trim();
    let run = invoke("verify", Some(pin));
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(report["traces"], 2560);
    assert_eq!(report["withdrawn"], 320);
    assert_eq!(run.stdout, invoke("verify", Some(pin)).stdout);
    let stale = invoke("verify", report["pins"][2].as_str());
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("stale reference checkpoint"));
    fs::remove_dir_all(dir).unwrap();
}
