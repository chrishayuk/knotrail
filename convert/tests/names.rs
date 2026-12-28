#![cfg(unix)]
//! One old file under several names, and one that holds several things.
mod older;

use older::*;
use serde_json::json;
use std::{fs, os::unix::fs::symlink, process::Command};

const JOURNAL: &str = "--journal";
const REPOSITORY: &str = "--repository";
const HEADS: [(&str, &str); 2] = [
    (
        "main",
        "f5c4f50e80a6f6ad594a662ba18cb0add9b7b3c0c0e368a39d64d023174f65fc",
    ),
    (
        "side",
        "450555738d81f3f7b66283e73b056d85ce0a927d9cd57abd918cfe4ecb3dbac7",
    ),
];

/// Both branches with the commits that were only in the log.
fn is_whole(home: &Home, name: &str) {
    let heads = heads(&home.path(name));
    let expected = HEADS.map(|(branch, tip)| (branch.into(), tip.into(), 2));
    assert_eq!(heads, expected);
}

// ---- Links ----

/// SQLite keeps the log beside the file, whatever link leads to it.
#[test]
fn the_log_is_found_through_every_link() {
    let home = Home::both("links");
    let elsewhere = home.path("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    symlink("../ln", elsewhere.join("twice")).unwrap();
    symlink(home.path("elsewhere/twice"), home.path("again")).unwrap();
    symlink("..", elsewhere.join("up")).unwrap();
    let names = ["ln", "elsewhere/twice", "again", "elsewhere/up/ln"];
    for (n, name) in names.into_iter().enumerate() {
        let new = format!("new{n}");
        let made = home.converts(&[REPOSITORY, name, &new]);
        assert_eq!(made["branches"][0]["commits"], 2, "{name}");
        is_whole(&home, &new);
    }
}
/// Nobody can know the names of all links, so the message asks for the right one.
#[test]
fn a_pack_of_an_unknown_link_is_asked_for() {
    let home = Home::both("unknown-link");
    home.refused(
        &[REPOSITORY, "old", "new"],
        "If the repository was written through a link",
    );
}
/// The log lies beside only one of the names, and the file does not say which.
#[test]
fn a_file_with_a_second_name_is_refused() {
    let home = Home::both("hard-link");
    fs::hard_link(home.path("old"), home.path("second")).unwrap();
    symlink("second", home.path("other")).unwrap();
    for name in ["old", "ln", "second", "other"] {
        for part in [REPOSITORY, JOURNAL] {
            home.refused(&[part, name, "new"], "several names (hard links)");
        }
    }
    fs::remove_file(home.path("second")).unwrap();
    fs::remove_file(home.path("other")).unwrap();
    home.converts(&[REPOSITORY, "ln", "new"]);
    is_whole(&home, "new");
}
/// SQLite would take such a name for something else than a file.
#[test]
fn names_that_begin_with_file_are_names() {
    let home = Home::both("uri");
    symlink("ln", home.path("file:old")).unwrap();
    home.converts(&[REPOSITORY, "file:old", "file:new"]);
    is_whole(&home, "file:new");
    home.converts(&[JOURNAL, "file:old", "file:journal"]);
    assert_eq!(heads(&home.path("file:journal"))[0].2, 2);
}

// ---- A journal and a repository in one file ----

#[test]
fn a_journal_and_a_repository_in_one_file_are_converted_one_by_one() {
    let home = Home::both("both");
    let root = "10d3f0c89430ad6e4032c5b140f86a01d5d397e2bb40773e31ca1f04d0674e5d";
    let both = "holds an ordered1 journal and a repository";
    home.refused(&["ln", "new"], both);
    home.refused(&["ln", "new", root], both);
    home.refused(&[REPOSITORY, "ln", "new", root], "leave ROOT out");

    let made = home.converts(&[REPOSITORY, "ln", "new"]);
    assert_eq!(made["part_left_in_old_file"], "journal");
    is_whole(&home, "new");
    let made = home.converts(&[JOURNAL, "ln", "journal"]);
    assert_eq!(made["part_left_in_old_file"], "repository");
    assert_eq!(made["revisions"].as_array().unwrap().len(), 2);
    let made = home.converts(&[JOURNAL, "ln", "earlier", root]);
    assert_eq!(made["revisions"][0]["root"], root);
    assert_eq!(made["revisions"].as_array().unwrap().len(), 1);
}
#[test]
fn a_part_that_is_not_there_is_refused() {
    let home = Home::new("one-part", V080);
    home.refused(
        &[JOURNAL, "old", "new"],
        "is no ordered1 snapshot or journal",
    );
    let made = home.converts(&[REPOSITORY, "old", "new"]);
    assert_eq!(made["part_left_in_old_file"], json!(null));
    let home = Home::new("no-repository", V080);
    let snapshot = include_bytes!("../../workbench/Fixtures/grid.ktr");
    fs::write(home.path("old"), snapshot).unwrap();
    home.refused(
        &[REPOSITORY, "old", "new"],
        "holds no repository of v0.4 to v0.8",
    );
}

// ---- What another converter has there ----

/// One on another machine can have the same number and convert to the same name. The
/// shell gives its own number to the program that it becomes.
#[test]
fn what_another_converter_is_writing_stays() {
    let home = Home::both("another");
    for (part, theirs) in [
        (REPOSITORY, "new.reading-$$/old"),
        (JOURNAL, "new.reading-$$/old"),
        (JOURNAL, "new.partial-$$"),
    ] {
        let script = format!(
            "mkdir -p \"$(dirname {theirs})\" && echo theirs > {theirs} && echo $$ \
             && exec \"$0\" {part} ln new"
        );
        let mut shell = Command::new("sh");
        shell.current_dir(&home.0).args(["-c", &script, BIN]);
        let out = shell.output().unwrap();
        assert!(!out.status.success(), "{theirs}");
        let number = String::from_utf8(out.stdout).unwrap();
        let theirs = theirs.replace("$$", number.trim());
        let kept = fs::read_to_string(home.path(&theirs));
        assert_eq!(kept.ok().as_deref(), Some("theirs\n"), "{part} {theirs}");
        assert!(!home.path("new").exists());
    }
}

// ---- What a stopped process left ----

#[test]
fn a_log_without_its_index_is_refused_with_what_repairs_it() {
    let home = Home::both("no-index");
    fs::remove_file(home.path("old-shm")).unwrap();
    for part in [REPOSITORY, JOURNAL] {
        home.refused(
            &[part, "ln", "new"],
            "Open the file once with the release that wrote it",
        );
    }
    home.refused(&["ln", "new"], "a process was stopped while it wrote to ln");
}
/// How a journal begins that SQLite did not finish.
const TO_UNDO: [u8; 8] = [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7];
#[test]
fn a_journal_to_undo_is_refused_with_what_repairs_it() {
    for old in [V042, V080] {
        let home = Home::new("undo", old);
        fs::write(home.path("old-journal"), TO_UNDO).unwrap();
        home.refuses("Open the file once with the release that wrote it");
        // One that is finished can stay there, and counts for nothing.
        fs::write(home.path("old-journal"), [0; 8]).unwrap();
        home.convert();
    }
}
#[test]
fn a_file_of_sessions_is_refused_by_its_name() {
    let home = Home::new("only-sessions", V080);
    let saved = include_bytes!("../../tests/data/saved-0.7.7.db");
    fs::write(home.path("saved"), saved).unwrap();
    for args in [&["saved", "new"][..], &[JOURNAL, "saved", "new"]] {
        home.refused(args, "a file of sessions saved by v0.4 to v0.8");
    }
}
