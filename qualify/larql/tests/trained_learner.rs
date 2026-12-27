//! All steps of the trained learner on a small model with random weights, with
//! processes that are killed.
use std::{env, fs, process, process::Command};

#[test]
fn all_steps_on_random_weights() {
    // Cargo builds examples next to where it puts tests.
    let own = env::current_exe().unwrap();
    let built = own.parent().unwrap().parent().unwrap();
    let learner = built
        .join("examples")
        .join(format!("trained_learner{}", env::consts::EXE_SUFFIX));
    let directory = env::temp_dir().join(format!("knotrail-trained-{}", process::id()));
    let output = Command::new(learner).arg("random").arg(&directory).output();
    let _ = fs::remove_dir_all(&directory);
    let output = output.unwrap();
    let [printed, reason] = [output.stdout, output.stderr].map(|b| String::from_utf8(b).unwrap());
    println!("{printed}");
    assert!(output.status.success(), "{reason}");
    for step in 1..=8 {
        let start = format!("{step} ");
        assert!(
            printed.lines().any(|line| line.starts_with(&start)),
            "no step {step}"
        );
    }
}
