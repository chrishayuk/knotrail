//! Repositories that older versions wrote, against what the converter makes of
//! them. The one of v0.8.0 was written with the released crate.
mod older;

use knotrail::ordered2::Repository;
use older::*;
use rusqlite::Connection;
use serde_json::json;
use std::{fs, process::Command};

#[test]
fn a_repository_of_v0_4_2_keeps_its_commits() {
    let home = Home::new("042", V042);
    let made = home.convert();
    assert_eq!(made["notes"], 0);
    assert_eq!(made["sessions_left_in_old_file"], json!([]));
    same_heads(&home, &[2, 3]);
}
#[test]
fn a_repository_of_v0_8_0_keeps_commits_branches_and_notes() {
    let home = Home::new("080", V080);
    let made = home.convert();
    let merge = "da88b0b478498f19934c0e176b5779edf32d62e9f90d44485c26f75f98edd256";
    assert_eq!(
        made["branches"][0],
        json!({"branch": "main", "commit": merge, "commits": 4})
    );
    same_heads(&home, &[4, 2]);
    let notes = Repository::look(&home.path("new"), |made| made.notes("why"));
    assert_eq!(notes.unwrap(), [&b"a third one"[..], b"another one"]);
    home.refuses("must not exist yet");
}
/// Others may have a session in the same file. It is named and stays there.
#[test]
fn saved_sessions_are_named_and_stay() {
    let home = Home::new("sessions", V080);
    home.change(
        "CREATE TABLE compute_session(name TEXT); INSERT INTO compute_session VALUES('a'),('b');",
    );
    assert_eq!(
        home.convert()["sessions_left_in_old_file"],
        json!(["a", "b"])
    );
    same_heads(&home, &[4, 2]);
}
/// The newest commits can be only in the log.
#[test]
fn what_is_only_in_the_log_is_converted_too() {
    let home = Home::new("log", V080);
    let db = Connection::open(home.path("old")).unwrap();
    db.execute_batch(
        "INSERT INTO ordered2_head SELECT 'late',tip FROM ordered2_head WHERE branch='side'",
    )
    .unwrap();
    assert!(home.path("old-wal").metadata().unwrap().len() > 0);
    home.convert();
    drop(db);
    same_heads(&home, &[2, 4, 2]);
}
#[test]
fn damage_is_refused_and_leaves_no_repository() {
    for sql in [
        "UPDATE ordered2_segment SET data=zeroblob(length(data))",
        "DELETE FROM ordered2_segment",
        "DELETE FROM ordered2_pack",
        "UPDATE ordered2_head SET tip=zeroblob(32)",
        "UPDATE ordered2_note SET data=x'00'",
    ] {
        let home = Home::new("damage", V080);
        home.change(sql);
        home.refuses("");
    }
    let home = Home::new("gone", V080);
    fs::remove_file(home.path(format!("old.{}.pack", V080.2))).unwrap();
    home.refuses("cannot be read");
}
/// A later version would take such a note for the engine's own word.
#[test]
fn notes_of_a_kind_of_the_engine_are_refused_by_name() {
    let home = Home::new("reserved", V080);
    home.change("UPDATE ordered2_note SET kind='knotrail.released'");
    home.refuses("2 notes of the kind knotrail.released");
}
/// Killed again and again a little later. What has the new name is complete, and
/// what else was left is in nobody's way.
#[test]
fn a_stop_leaves_nothing_that_opens_and_is_not_complete() {
    let home = Home::new("killed", V080);
    let mut unfinished = 0;
    for wait in 0..60 {
        let mut command = Command::new(BIN);
        command.current_dir(&home.0).args(["old", "new"]);
        let mut child = command.spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_micros(wait * 500));
        child.kill().unwrap();
        child.wait().unwrap();
        if home.path("new").exists() {
            same_heads(&home, &[4, 2]);
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let _ = fs::remove_file(home.path(format!("new{suffix}")));
            }
        } else {
            unfinished += 1;
        }
    }
    assert!(unfinished > 0);
    home.convert();
    same_heads(&home, &[4, 2]);
}

// ---- What stays only in the old file ----

#[test]
fn commits_that_no_branch_reaches_are_counted() {
    let home = Home::new("unreached", V080);
    assert_eq!(home.convert()["commits_left_in_old_file"], 0);
    for (old, branch, commits, left) in [(V080, "main", 2, 2), (V042, "main", 2, 1)] {
        let home = Home::new("unreached-more", old);
        home.change(&format!(
            "DELETE FROM ordered2_head WHERE branch='{branch}'"
        ));
        assert_eq!(home.convert()["commits_left_in_old_file"], left, "{branch}");
        same_heads(&home, &[commits]);
    }
}
/// The pack holds what was there before it was made, and the tables what came
/// later. Nothing reaches either without a branch.
#[test]
fn commits_in_a_pack_are_counted_when_no_branch_reaches_them() {
    for (old, commits) in [(V080, 4), (V042, 3)] {
        let home = Home::new("unreached-packed", old);
        home.change("DELETE FROM ordered2_head");
        assert_eq!(home.convert()["commits_left_in_old_file"], commits);
        same_heads(&home, &[]);
    }
}
#[test]
fn tables_of_others_are_named() {
    let home = Home::new("tables", V080);
    assert_eq!(home.convert()["tables_left_in_old_file"], json!([]));
    fs::remove_file(home.path("new")).unwrap();
    home.change(
        "CREATE TABLE mine(a INTEGER PRIMARY KEY AUTOINCREMENT);
        CREATE VIEW compute_view AS SELECT * FROM mine;",
    );
    let made = home.convert();
    assert_eq!(
        made["tables_left_in_old_file"],
        json!(["compute_view", "mine"])
    );
}

/// Each byte of a pack counts, also of what no branch reaches.
#[test]
fn a_damaged_pack_is_named_and_leaves_no_repository() {
    let name = format!("old.{}.pack", V080.2);
    for at in [0, 40, V080.1.len() / 2, V080.1.len() - 1] {
        let home = Home::new("damaged-pack", V080);
        home.change("DELETE FROM ordered2_head");
        let mut pack = V080.1.to_vec();
        pack[at] ^= 1;
        fs::write(home.path(&name), pack).unwrap();
        home.refuses(&format!("{name} cannot be used"));
    }
}
