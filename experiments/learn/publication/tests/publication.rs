use knotrail::ordered2::{commit, Body, Durability, Edit, Graph, Repository, Value, Verify};
use knotrail::Pin;
use knotrail_learn::history::{Decision, Evidence, History};
use learn_publication::*;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Barrier};

const AUTH: &str = "client";
const RUNTIME: &str = "calculate-v1";
const CONTRACT: &str = "held-panel";
const RUN: Permissions = Permissions {
    execute: true,
    promote: false,
};
const OFFER: Permissions = Permissions {
    execute: false,
    promote: true,
};

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("learn-publication-{}-{name}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> PathBuf {
        self.0.join("study.db")
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(file: &Path) -> Repository {
    Repository::open(file, Durability::System).unwrap()
}

fn append(repo: &mut Repository, id: u64, d: Decision) -> Pin {
    let store = repo.load(Verify::Now).unwrap();
    let authority = History::open(&store, repo.head(AUTH).unwrap().unwrap()).unwrap();
    let c = authority.append(&store, id, id * 10, &d).unwrap();
    repo.publish(AUTH, &c, &[]).unwrap()
}
fn qualify(repo: &mut Repository, id: u64, permissions: Permissions) -> Pin {
    append(
        repo,
        id,
        Decision::Qualify {
            acquisition: 10,
            scope: scope(CONTRACT, RUNTIME),
            evidence: vec![Evidence {
                node: 3,
                group: Some("held".into()),
            }],
            complete: true,
            permissions,
            reason: "separate held assessment".into(),
        },
    )
}
fn revoke(repo: &mut Repository, target: u64) -> Pin {
    append(
        repo,
        30,
        Decision::Revoke {
            target,
            finding: 4,
            reason: "withdrawn witness".into(),
        },
    )
}

fn start(dir: &Scratch) -> (Repository, Request) {
    let mut repo = Repository::create(&dir.path(), Durability::System).unwrap();
    let edits = [
        Edit::PutNode(
            1,
            Body::new("Scale", 1, &[("factor", Value::Uint(7))]).unwrap(),
        ),
        Edit::PutNode(2, Body::new("Observed", 2, &[]).unwrap()),
        Edit::PutNode(3, Body::new("Assessment", 3, &[]).unwrap()),
        Edit::PutNode(4, Body::new("Correction", 4, &[]).unwrap()),
    ];
    let store = repo.load(Verify::Now).unwrap();
    let first = commit(&store, &[], &edits).unwrap();
    let executable = Definition {
        revision: repo.publish(AUTH, &first, &[]).unwrap(),
        node: 1,
    };
    append(
        &mut repo,
        10,
        Decision::Acquire {
            subject: 1,
            evidence: vec![Evidence {
                node: 2,
                group: Some("train".into()),
            }],
            parents: vec![],
            offers: vec![],
            complete: true,
            reason: "fitted scale".into(),
        },
    );
    let authority = qualify(&mut repo, 11, RUN);
    (
        repo,
        Request {
            executable,
            authority,
            acquisition: 10,
            qualification: 11,
            scope: CONTRACT.into(),
            version: RUNTIME.into(),
        },
    )
}

fn evaluate(g: &Graph<'_>, id: u64) -> u64 {
    let node = g.get(id).unwrap();
    assert_eq!(node.record.label, "Scale");
    let Some(Value::Uint(factor)) = node.record.get("factor") else {
        panic!("missing coefficient")
    };
    factor * 6
}

#[test]
fn bound_inputs_and_independent_permissions() {
    let dir = Scratch::new("exact");
    let (mut repo, r) = start(&dir);
    for change in [
        (|q: &mut Request| q.scope.push('x')) as fn(&mut Request),
        |q| q.version.push('2'),
        |q| q.executable.node = 2,
        |q| q.executable.revision = q.authority,
        |q| q.acquisition = 11,
        |q| q.qualification = 10,
    ] {
        let mut bad = r.clone();
        change(&mut bad);
        assert!(publish(&mut repo, None, &bad).is_err());
    }
    assert_ne!(scope("a/b", "c"), scope("a", "b/c"));
    let staged = stage(&mut repo, None, &r).unwrap();
    assert_eq!(head(&repo).unwrap(), None);
    assert!(historical(&repo, staged.candidate().head).is_err());
    let live = activate(&mut repo, staged).unwrap();
    assert_ne!(live.permission, live.head);
    assert_eq!(execute(&repo, live.head, &r, evaluate).unwrap(), 42);
    assert!(matches!(
        promote(&repo, live.head, &r, evaluate),
        Err(Error::Denied)
    ));
    let mut bad = r.clone();
    bad.scope.push('x');
    assert!(execute(&repo, live.head, &bad, |_, _| panic!("unbound")).is_err());
    let authority = qualify(&mut repo, 12, OFFER);
    let mut second = Request {
        authority,
        ..r.clone()
    };
    assert!(matches!(
        publish(&mut repo, Some(live.head), &second),
        Err(Error::Stale)
    ));
    second.qualification = 12;
    let next = publish(&mut repo, Some(live.head), &second).unwrap();
    assert!(matches!(
        execute(&repo, next.head, &second, evaluate),
        Err(Error::Denied)
    ));
    assert_eq!(
        promote(&repo, next.head, &second, |g, id| (g.commit(), id)).unwrap(),
        (r.executable.revision, 1)
    );
    assert!(matches!(
        execute(&repo, live.head, &r, evaluate),
        Err(Error::Stale)
    ));
    assert!(current(&repo, next.head, &r).is_err());
    assert_eq!(historical(&repo, live.head).unwrap(), live);
}

#[test]
fn revoked_and_obsolete_authority_cannot_be_republished() {
    let dir = Scratch::new("revoked");
    let (mut repo, r) = start(&dir);
    let original = publish(&mut repo, None, &r).unwrap();
    let fresh = Request {
        authority: revoke(&mut repo, 10),
        ..r.clone()
    };
    let denied = publish(&mut repo, Some(original.head), &fresh).unwrap();
    assert_eq!(denied.standing, None);
    assert!(matches!(
        publish(&mut repo, Some(denied.head), &r),
        Err(Error::Stale)
    ));
    assert!(matches!(
        execute(&repo, denied.head, &fresh, evaluate),
        Err(Error::Denied)
    ));
    assert_eq!(reproduce(&repo, original.head, evaluate).unwrap(), 42);
    assert_eq!(head(&repo).unwrap(), Some(denied.head));

    // Raw Core can copy a complete old manifest onto a later live parent.
    // Even though its projection and old history agree, the lineage regresses.
    let store = repo.load(Verify::Now).unwrap();
    let body = Body::new(
        "PublicationV1",
        1,
        &[
            ("authority", Value::Bytes(&r.authority)),
            ("executable", Value::Bytes(&r.executable.revision)),
            ("root", Value::Uint(1)),
            ("permission", Value::Bytes(&original.permission)),
        ],
    )
    .unwrap();
    let rollback = commit(&store, &[denied.head], &[Edit::PutNode(1, body)]).unwrap();
    let bad = repo.publish(PUBLISHED, &rollback, &[]).unwrap();
    assert!(matches!(
        execute(&repo, bad, &r, evaluate),
        Err(Error::Stale)
    ));
}

#[test]
fn head_changed_during_execution_discards_output() {
    let dir = Scratch::new("race-read");
    let (mut repo, r) = start(&dir);
    let first = publish(&mut repo, None, &r).unwrap();
    let fresh = Request {
        authority: revoke(&mut repo, 11),
        ..r.clone()
    };
    let prepared = stage(&mut repo, Some(first.head), &fresh).unwrap();
    let reader = open(&dir.path());
    let result = execute(&reader, first.head, &r, |g, id| {
        let value = evaluate(g, id);
        activate(&mut repo, prepared).unwrap();
        value
    });
    assert!(matches!(result, Err(Error::Stale)));
}

#[test]
fn competing_writers_publish_at_most_once() {
    let dir = Scratch::new("race-write");
    let (mut repo, r) = start(&dir);
    let first = publish(&mut repo, None, &r).unwrap();
    let second = Request {
        authority: qualify(&mut repo, 12, OFFER),
        qualification: 12,
        ..r.clone()
    };
    let third = Request {
        authority: qualify(&mut repo, 13, Permissions::default()),
        qualification: 13,
        ..r.clone()
    };
    let a = stage(&mut repo, Some(first.head), &second).unwrap();
    let b = stage(&mut repo, Some(first.head), &third).unwrap();
    let gate = Arc::new(Barrier::new(2));
    let workers = [a, b].map(|prepared| {
        let barrier = gate.clone();
        let path = dir.path();
        std::thread::spawn(move || {
            let mut writer = open(&path);
            barrier.wait();
            activate(&mut writer, prepared)
        })
    });
    let outcomes = workers.map(|h| h.join().unwrap());
    assert_eq!(outcomes.iter().filter(|r| r.is_ok()).count(), 1);
    let winner = outcomes.into_iter().find_map(|r| r.ok()).unwrap();
    let cold = open(&dir.path());
    assert_eq!(
        current(&cold, winner.head, &winner.request).unwrap(),
        winner
    );
    assert!(matches!(
        publish(&mut repo, Some(first.head), &third),
        Err(Error::Stale)
    ));
}

// These workers are independent test processes. The publisher never runs
// destructors on forced termination. Only the native repository is shared.
#[test]
fn process_worker() {
    let Ok(mode) = std::env::var("PUBLICATION_TEST_MODE") else {
        return;
    };
    let path = std::env::var_os("PUBLICATION_TEST_DB").unwrap();
    let mut repo = open(Path::new(&path));
    let at = head(&repo).unwrap().unwrap();
    let snapshot = historical(&repo, at).unwrap();
    let r = snapshot.request;
    match mode.as_str() {
        "live" => {
            assert_eq!(execute(&repo, at, &r, evaluate).unwrap(), 42);
        }
        "revoked" => {
            assert_eq!(current(&repo, at, &r).unwrap().standing, None);
            assert!(matches!(
                execute(&repo, at, &r, evaluate),
                Err(Error::Denied)
            ));
            let store = repo.load(Verify::Now).unwrap();
            let old = Graph::open(&store, at).unwrap().parents().unwrap()[0];
            assert_eq!(reproduce(&repo, old, evaluate).unwrap(), 42);
            assert!(matches!(
                execute(
                    &repo,
                    old,
                    &historical(&repo, old).unwrap().request,
                    evaluate
                ),
                Err(Error::Stale)
            ));
        }
        "before" | "after" | "racing" => {
            let fresh = Request {
                authority: revoke(&mut repo, r.qualification),
                ..r
            };
            let staged = stage(&mut repo, Some(at), &fresh).unwrap();
            let candidate = hex(staged.candidate().head);
            if mode == "after" {
                activate(&mut repo, staged).unwrap();
                println!("READY {candidate}");
                std::io::stdout().flush().unwrap();
            } else {
                println!("READY {candidate}");
                std::io::stdout().flush().unwrap();
                if mode == "racing" {
                    activate(&mut repo, staged).unwrap();
                }
            }
            loop {
                std::thread::park();
            }
        }
        _ => unreachable!(),
    }
}

fn worker(file: &Path, mode: &str) -> Command {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        "process_worker",
        "--nocapture",
        "--test-threads=1",
    ])
    .env("PUBLICATION_TEST_MODE", mode)
    .env("PUBLICATION_TEST_DB", file);
    cmd
}

fn hex(pin: Pin) -> String {
    pin.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn process_interruption_and_cold_reconstruction() {
    for (phase, delay_us) in [
        ("before", 0),
        ("racing", 0),
        ("racing", 200),
        ("racing", 600),
        ("racing", 1200),
        ("after", 0),
    ] {
        let dir = Scratch::new(&format!("{phase}-{delay_us}"));
        let (mut repo, r) = start(&dir);
        let initial = publish(&mut repo, None, &r).unwrap();
        drop(repo);
        let mut child = worker(&dir.path(), phase)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let candidate = lines
            .map_while(std::result::Result::ok)
            .find_map(|line| line.split_once("READY ").map(|(_, p)| p.to_owned()))
            .unwrap();
        std::thread::sleep(std::time::Duration::from_micros(delay_us));
        child.kill().unwrap();
        assert!(!child.wait().unwrap().success());
        let reopened = open(&dir.path());
        let selected = head(&reopened).unwrap().unwrap();
        let status = if selected == initial.head {
            assert_ne!(phase, "after");
            "live"
        } else {
            assert_ne!(phase, "before");
            assert_eq!(hex(selected), candidate);
            "revoked"
        };
        drop(reopened);
        let verifier = worker(&dir.path(), status).output().unwrap();
        assert!(
            verifier.status.success(),
            "{}",
            String::from_utf8_lossy(&verifier.stderr)
        );
    }
}

#[test]
fn session_refuses_native_backup_and_survives_compaction() {
    let dir = Scratch::new("session");
    let backup = Scratch::new("backup");
    let (mut repo, r) = start(&dir);
    let first = publish(&mut repo, None, &r).unwrap();
    let session = bind(&repo, first.head, &r).unwrap();
    assert_eq!(session.execute(&repo, evaluate).unwrap(), 42);
    let store = repo.load(Verify::Now).unwrap();
    repo.compact(&store, &[], 1 << 20).unwrap();
    assert_eq!(session.execute(&repo, evaluate).unwrap(), 42);
    let other = repo.backup(&backup.path()).unwrap();
    assert_eq!(head(&other).unwrap(), Some(first.head));
    assert_ne!(other.copy(), repo.copy());
    assert!(session
        .execute(&other, |_, _| panic!("wrong repository"))
        .is_err());
    let reader = Live::open(&backup.path()).unwrap();
    assert_eq!(
        reader
            .bind(first.head, &r)
            .unwrap()
            .execute(evaluate)
            .unwrap(),
        42
    );
}

#[test]
fn frozen_snapshot_does_not_control_a_live_session() {
    let dir = Scratch::new("snapshot");
    let (mut writer, r) = start(&dir);
    let first = publish(&mut writer, None, &r).unwrap();
    let reader = Live::open(&dir.path()).unwrap();
    let session = reader.bind(first.head, &r).unwrap();
    assert_eq!(session.execute(evaluate).unwrap(), 42);
    assert!(matches!(session.promote(|_, _| ()), Err(Error::Denied)));
    let next = Request {
        authority: revoke(&mut writer, 11),
        ..r.clone()
    };
    let mut ready = Some(stage(&mut writer, Some(first.head), &next).unwrap());
    Repository::look(&dir.path(), |frozen| {
        assert_eq!(frozen.head(PUBLISHED)?, Some(first.head));
        let new = activate(&mut writer, ready.take().unwrap()).unwrap();
        assert_eq!(frozen.head(PUBLISHED)?, Some(first.head));
        assert_eq!(reader.head().unwrap(), Some(new.head));
        assert!(matches!(
            session.execute(|_, _| panic!("old live head")),
            Err(Error::Stale)
        ));
        assert!(matches!(reader.bind(first.head, &r), Err(Error::Stale)));
        assert_eq!(reader.current(new.head, &next).unwrap().standing, None);
        Ok(())
    })
    .unwrap();
}

#[test]
fn projection_cannot_invent_a_grant() {
    let dir = Scratch::new("overrule");
    let (mut repo, r) = start(&dir);
    let original = publish(&mut repo, None, &r).unwrap();
    let denied = Request {
        authority: qualify(&mut repo, 12, Permissions::default()),
        qualification: 12,
        ..r
    };
    // A native writer claims the exact new grant, but copies a stale execute bit.
    let forged = Body::new(
        "PermissionV1",
        1,
        &[
            ("authority", Value::Bytes(&denied.authority)),
            ("executable", Value::Bytes(&denied.executable.revision)),
            ("root", Value::Uint(1)),
            ("acquisition", Value::Uint(10)),
            ("qualification", Value::Uint(12)),
            ("scope", Value::Text(CONTRACT)),
            ("version", Value::Text(RUNTIME)),
            ("live", Value::Bool(true)),
            ("execute", Value::Bool(true)),
            ("promote", Value::Bool(false)),
        ],
    )
    .unwrap();
    let store = repo.load(Verify::Now).unwrap();
    let invalid = commit(&store, &[], &[Edit::PutNode(1, forged)]).unwrap();
    let permission = repo.publish("incorrect-projection", &invalid, &[]).unwrap();
    let manifest = Body::new(
        "PublicationV1",
        1,
        &[
            ("authority", Value::Bytes(&denied.authority)),
            ("executable", Value::Bytes(&denied.executable.revision)),
            ("root", Value::Uint(1)),
            ("permission", Value::Bytes(&permission)),
        ],
    )
    .unwrap();
    let bad = commit(&store, &[original.head], &[Edit::PutNode(1, manifest)]).unwrap();
    let bad_head = repo.publish(PUBLISHED, &bad, &[]).unwrap();
    let live = Live::open(&dir.path()).unwrap();
    assert!(matches!(
        live.bind(bad_head, &denied),
        Err(Error::Invalid(_))
    ));
}
