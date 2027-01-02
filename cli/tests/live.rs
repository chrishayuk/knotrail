//! Every command is a fresh process, so each step is also a restart.
use knotrail_cli::live::{Change, Live};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

struct Home(PathBuf);
impl Home {
    fn new(test: &str) -> Self {
        let name = format!("knotrail-live-{test}-{}", std::process::id());
        let home = std::env::temp_dir().join(name);
        fs::create_dir(&home).unwrap();
        Self(home)
    }
    fn command(&self, args: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_knotrail"));
        command.current_dir(&self.0).arg("live");
        command.args(args.split_whitespace());
        command
    }
    fn output(&self, args: &str) -> Output {
        self.command(args).output().unwrap()
    }
    fn ok(&self, args: &str) -> Value {
        let out = self.output(args);
        let reason = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args}: {reason}");
        let mut said: Value = serde_json::from_slice(&out.stdout).unwrap();
        let format = said.as_object_mut().unwrap().remove("format");
        assert_eq!(format, Some(json!(knotrail_cli::FORMAT)));
        said
    }
    fn refuses(&self, args: &str, reason: &str) {
        let out = self.output(args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args}");
        assert!(out.stdout.is_empty() && stderr.contains(reason), "{stderr}");
    }
    fn plan(&self, operations: Value) {
        let plan = json!({ "operations": operations });
        fs::write(self.0.join("plan.json"), plan.to_string()).unwrap();
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn operation<'v>(status: &'v Value, name: &str) -> &'v Value {
    let all = status["operations"].as_array().unwrap();
    all.iter().find(|o| o["name"] == name).unwrap()
}
fn waits(status: &Value, name: &str) -> Vec<String> {
    let waits = operation(status, name)["waits_for"].as_array().unwrap();
    let names = waits
        .iter()
        .map(|w| w["name"].as_str().unwrap().to_string());
    names.collect()
}
fn ran(status: &Value) -> Vec<(u64, &str)> {
    let ran = status["ran"].as_array().unwrap().iter();
    ran.map(|r| (r["tick"].as_u64().unwrap(), r["id"].as_str().unwrap()))
        .collect()
}

#[test]
fn an_order_waits_across_processes() {
    let home = Home::new("order");
    let new = home.ok("demo shop");
    assert_eq!((&new["tick"], &new["ticks"]), (&json!(null), &json!(0)));
    assert!(operation(&new, "payment").get("value").is_none());

    let a = home.ok("observe shop ada=1");
    assert_eq!(waits(&a, "payment"), ["price", "grace", "edsger"]);
    let b = home.ok("observe shop price=2.5");
    assert_eq!(operation(&b, "total")["value"], 30.0);
    assert_eq!(waits(&b, "payment"), ["grace", "edsger"]);
    // One arrival completes the approval and the payment behind it.
    let c = home.ok("observe shop 3=1");
    assert_eq!(operation(&c, "payment")["value"], 30.0);
    assert!([(2, "3"), (2, "5"), (2, "7")]
        .iter()
        .all(|r| ran(&c).contains(r)));

    let withdrawn = home.ok("withdraw shop 2 grace");
    assert_eq!(waits(&withdrawn, "payment"), ["grace", "edsger"]);
    let back = home.ok("reinstate shop 2 grace");
    assert_eq!(back["operations"], c["operations"]);
    home.ok("withdraw shop 2 grace");
    // Two refusals settle it: nothing is left to wait for.
    let refused = home.ok("observe shop grace=0 edsger=0");
    assert_eq!(operation(&refused, "payment")["value"], 0.0);
    assert_eq!(home.ok("status shop 1")["operations"], b["operations"]);
}
#[test]
fn a_correction_removes_what_was_learned() {
    let home = Home::new("stock");
    let reads = |status: &Value| operation(status, "stock")["reads"].clone();
    home.ok("demo shop");
    home.ok("observe shop delivery=10 backup=4");
    let short = home.ok("observe shop delivery=3");
    assert_eq!(operation(&short, "stock")["value"], 3.0);
    assert_eq!(
        (reads(&short), &short["graphs_derived"]),
        (json!(["8"]), &json!(1))
    );
    let learned = home.ok("observe shop");
    assert_eq!(operation(&learned, "stock")["value"], 7.0);
    assert_eq!(reads(&learned), json!(["9", "8"]));
    let again = home.ok("observe shop delivery=2");
    assert_eq!(
        (reads(&again), &again["graphs_derived"]),
        (json!(["9", "8"]), &json!(0))
    );

    let fixed = home.ok("correct shop 1 delivery 12");
    assert_eq!(
        (reads(&fixed), &fixed["changed_tick"]),
        (json!(["8"]), &json!(1))
    );
    // The later shortage now is the first one.
    let next = home.ok("observe shop");
    assert_eq!(
        (reads(&next), operation(&next, "stock")["value"].clone()),
        (json!(["9", "8"]), json!(6.0))
    );
    let undone = home.ok("correct shop 1 delivery original");
    assert_eq!(home.ok("status shop 3")["operations"], again["operations"]);
    assert_eq!(undone["tick"], 4);
    assert_eq!(home.ok("status shop 0")["commit"], short["commit"]);
}
#[test]
fn refusals_change_nothing() {
    let home = Home::new("refusals");
    home.ok("demo shop");
    home.refuses("demo shop", "shop cannot be made");
    let before = home.ok("observe shop price=2");
    for (args, reason) in [
        ("observe shop price=x", "expected a number"),
        ("observe shop price=inf", "expected a number"),
        ("observe shop price", "NAME=VALUE"),
        ("observe shop price=1 1=2", "two values"),
        ("observe shop total=2", "not an input"),
        ("observe shop nobody=2", "no operation nobody"),
        ("observe shop price=1e308", "finite"),
        (
            "withdraw shop 0 ada",
            "nothing was observed for ada at tick 0",
        ),
        ("correct shop 1 price 3", "there are only 1 ticks"),
        ("status shop 1", "only 1 ticks"),
        ("status elsewhere", "not a live graph"),
        ("dance shop", "knotrail live"),
    ] {
        home.refuses(args, reason);
    }
    assert_eq!(home.ok("status shop")["operations"], before["operations"]);
}
#[test]
fn a_plan_is_checked_before_anything_is_created() {
    let home = Home::new("plans");
    let input = |id: u64, name: &str| json!({"id": id, "name": name, "does": "input"});
    let sum = |id: u64, name: &str, from: u64| json!({"id": id, "name": name, "does": "sum", "reads": [{"from": from}]});
    let connect = |from: u64, to: u64| json!({"id": 9, "name": "c", "does": {"connect": {"below": 1, "from": from, "to": to}}});
    for (operations, reason) in [
        (json!([]), "expected 1"),
        (json!([input(1, "a"), input(1, "b")]), "unique"),
        (json!([input(1, "a"), input(2, "a")]), "unique"),
        (json!([input(0, "a")]), "zero"),
        (json!([input(1, "7")]), "letter"),
        (json!([input(1, "a=b")]), "letter"),
        (json!([sum(1, "a", 5)]), "does not exist"),
        (
            // 5 only leads to the cycle, so it is not named.
            json!([sum(1, "a", 2), sum(2, "b", 1), sum(5, "d", 2)]),
            "a cycle runs through 1, 2\n",
        ),
        (
            json!([input(1, "a"), sum(2, "b", 1), sum(3, "d", 2), connect(3, 2)]),
            "a cycle runs through 2, 3\n",
        ),
        (
            json!([{"id": 1, "name": "a", "does": {"at_least": {"needed": 1}}}]),
            "needed",
        ),
        (json!([input(1, "a"), connect(1, 1)]), "sum or a product"),
        (json!([input(1, "a"), connect(1, 7)]), "sum or a product"),
        (
            json!([{"id": 1, "name": "a", "does": "guess"}]),
            "unknown variant",
        ),
        (
            json!([{"id": 1, "name": "a", "does": "input", "weight": 1}]),
            "unknown field",
        ),
    ] {
        home.plan(operations);
        home.refuses("start new plan.json", reason);
        assert!(!home.0.join("new").exists());
    }
    home.plan(json!([input(1, "a"), {"id": 2, "name": "double", "does": "sum", "reads": [{"from": 1, "weight": 2}]}]));
    home.ok("start new plan.json");
    let value = home.ok("observe new a=4");
    assert_eq!(operation(&value, "double")["value"], 8.0);
}
#[test]
fn swapping_operands_runs_the_audit_and_keeps_the_bill() {
    let home = Home::new("audit");
    let plan = |name: &str| format!("{}/plans/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let ids = |status: &Value, field: &str| -> Vec<String> {
        let all = status[field].as_array().unwrap().iter();
        all.map(|o| o["id"].as_str().unwrap().into()).collect()
    };
    let (first, swapped) = (plan("audit"), plan("audit-swapped"));
    home.ok(&format!("start sales {first}"));
    let before = home.ok("observe sales left=3 right=4");

    let after = home.ok(&format!("revise sales {swapped}"));
    let value = |status: &Value, name: &str| operation(status, name)["value"].clone();
    assert_eq!(
        (value(&after, "total"), value(&after, "bill")),
        (json!(7.0), json!(70.0))
    );
    assert_ne!(value(&after, "audit"), value(&before, "audit"));
    assert_ne!(after["commit"], before["commit"]);
    assert_eq!(ids(&after, "ran"), ["3", "5"]);
    assert_eq!(ids(&after, "kept_with_new_provenance"), ["4"]);
    assert_eq!(after["spent"]["invalidated"], 3);

    let back = home.ok(&format!("revise sales {first}"));
    assert_eq!(
        (&back["operations"], &back["commit"]),
        (&before["operations"], &before["commit"])
    );
    assert_eq!(ids(&back, "ran"), [""; 0]);

    // Another read elsewhere leaves the connections of the bill alone.
    let input = |id: u64, name: &str| json!({"id": id, "name": name, "does": "input"});
    let rest = [
        json!({"id": 4, "name": "bill", "does": "sum", "reads": [{"from": 3, "weight": 10}]}),
        json!({"id": 5, "name": "audit", "does": "fingerprint", "reads": [{"from": 3}]}),
    ];
    let total = json!({"id": 3, "name": "total", "does": "sum",
        "reads": [{"from": 1}, {"from": 2}, {"from": 1, "weight": 0}]});
    let [bill, audit] = rest;
    home.plan(json!([
        input(1, "left"),
        input(2, "right"),
        total,
        bill,
        audit
    ]));
    let wider = home.ok("revise sales plan.json");
    assert_eq!(ids(&wider, "ran"), ["3", "5"]);
    assert_eq!(ids(&wider, "kept_with_new_provenance"), ["4"]);

    // Each result is put in doubt once, however many ticks are worked out.
    home.ok("observe sales left=5");
    home.ok("observe sales right=1");
    let all = home.ok(&format!("revise sales {first}"));
    assert_eq!(all["spent"]["invalidated"], 9);

    // An observation must not end up at something else, and a refusal leaves
    // nothing behind.
    let kept = home.ok("status sales");
    let stored = fs::read(home.0.join("sales/graph.db")).unwrap();
    let sum = json!({"id": 1, "name": "left", "does": "sum", "reads": [{"from": 2}]});
    for (plan, why) in [
        (
            json!([input(9, "other")]),
            "the plan lacks an operation that was observed",
        ),
        (
            json!([input(1, "right"), input(2, "left")]),
            "must stay an input",
        ),
        (json!([sum, input(2, "right")]), "must stay an input"),
    ] {
        home.plan(plan);
        home.refuses("revise sales plan.json", why);
        assert_eq!(home.ok("status sales"), kept);
        assert_eq!(fs::read(home.0.join("sales/graph.db")).unwrap(), stored);
    }
}
#[test]
fn a_plan_can_replace_a_graph_that_changed_itself() {
    let home = Home::new("wired");
    home.ok("demo shop");
    let learned = home.ok("observe shop delivery=3 backup=20");
    let plan = concat!(env!("CARGO_MANIFEST_DIR"), "/plans/shop.json");
    let mut wired: Value = serde_json::from_slice(&fs::read(plan).unwrap()).unwrap();
    let stock = &mut wired["operations"][9];
    assert_eq!(stock["name"], "stock");
    stock["reads"] = json!([{"from": 8}, {"from": 9}]);
    home.plan(wired["operations"].take());
    home.ok("revise shop plan.json");
    // Later commands load everything from disk.
    let status = home.ok("status shop");
    let reads = |status: &Value| operation(status, "stock")["reads"].clone();
    assert_eq!(reads(&status), json!(["8", "9"]));
    home.ok(&format!("revise shop {plan}"));
    let status = home.ok("status shop");
    assert_eq!(status["operations"], learned["operations"]);
    let checked = home.ok("check shop");
    assert_eq!(checked["mismatches"], json!([]));
    assert_eq!(checked["not_compared"], json!(0));
    assert!(checked["compared"].as_u64() > Some(0));
    assert!(checked["spent"]["physical"]["operations"].as_u64() > Some(0));
    assert_eq!(home.ok("status shop"), status);
}
#[test]
fn commands_at_the_same_time_lose_nothing() {
    const WRITERS: usize = 6;
    let home = Home::new("writers");
    home.ok("demo shop");
    let start = |_| {
        let mut writer = home.command("observe shop price=1");
        writer.stdout(Stdio::null()).spawn().unwrap()
    };
    let writers: Vec<_> = (0..WRITERS).map(start).collect();
    let finished = writers.into_iter().map(|mut w| w.wait().unwrap().success());
    let done = finished.filter(|is_done| *is_done).count();
    assert!(done > 0);
    assert_eq!(home.ok("status shop")["ticks"], done);
}

/// SQLite would read the path of the lock as a URI and look somewhere else.
#[test]
fn a_directory_that_looks_like_a_uri_is_a_path() {
    let home = Home::new("uri");
    home.ok("demo file:shop");
    assert_eq!(home.ok("observe file:shop price=1")["ticks"], 1);
    assert!(home.0.join("file:shop/lock.db").is_file());
}
#[test]
fn a_change_that_takes_too_much_is_refused() {
    let home = Home::new("most");
    home.ok("demo shop");
    home.ok("observe shop ada=1 grace=1");
    // The price wakes the total and then the payment. What else is counted
    // was looked at again because an observation ended or a day passed.
    let whole = home.ok("observe shop price=2.5");
    let needed = whole["spent"]["logical"]["operations"].as_u64().unwrap();
    assert!(needed >= 3);

    let home = Home::new("most-again");
    home.ok("demo shop");
    home.ok("observe shop ada=1 grace=1");
    let before = home.ok("status shop");
    let less = needed - 1;
    home.refuses(
        &format!("--most {less} observe shop price=2.5"),
        "too few logical operations, so nothing was changed",
    );
    assert_eq!(home.ok("status shop"), before);
    let again = home.ok(&format!("--most {needed} observe shop price=2.5"));
    assert_eq!(again["operations"], whole["operations"]);
    home.refuses("--most 5 status shop", "knotrail live");
}
#[test]
fn a_plan_is_tried_on_the_history_without_following_it() {
    let home = Home::new("try");
    let cells = |bill: Value| {
        json!([
            {"id": 1, "name": "amount", "does": "input"},
            {"id": 2, "name": "discount", "does": "input"},
            {"id": 3, "name": "net", "does": "sum", "reads": [{"from": 1}, {"from": 2, "weight": -1}]},
            bill,
            {"id": 5, "name": "letter", "does": "sum", "reads": [{"from": 4}]},
        ])
    };
    let write = |reads: Value| {
        home.plan(cells(
            json!({"id": 4, "name": "bill", "does": "sum", "reads": reads}),
        ))
    };
    write(json!([{"from": 3, "weight": 2}]));
    home.ok("start sales plan.json");
    // Forgets the discount, and drops an operation.
    let mut forgetful =
        cells(json!({"id": 4, "name": "bill", "does": "sum", "reads": [{"from": 1, "weight": 2}]}));
    forgetful.as_array_mut().unwrap().remove(2);
    home.plan(forgetful);
    assert_eq!(home.ok("try sales plan.json")["is_noticed"], json!(null));
    home.ok("observe sales amount=10 discount=0");
    let before = home.ok("status sales");

    let same = home.ok("try sales plan.json");
    assert_eq!(same["is_noticed"], false);
    assert_eq!(
        same["replaced"],
        json!([{"id": "3", "name": "net", "is_gone": true}, {"id": "4", "name": "bill"}])
    );
    assert_eq!((&same["noticed"], &same["new"]), (&json!([]), &json!([])));
    assert_eq!(home.ok("status sales"), before);

    home.ok("observe sales discount=1");
    let other = home.ok("try sales plan.json");
    assert_eq!(other["is_noticed"], true);
    let first = json!({"tick": 1, "before": 18.0, "after": 20.0});
    assert_eq!(
        other["noticed"],
        json!([{"id": "5", "name": "letter", "first_difference": first}])
    );
    home.refuses("--most 1 try sales plan.json", "too few logical operations");
    // Following it changes exactly what was announced.
    let after = home.ok("revise sales plan.json");
    assert_eq!(operation(&after, "letter")["value"], 20.0);
}
#[test]
fn a_live_graph_goes_on_after_a_what_if_as_if_nobody_had_asked() {
    let home = Home::new("suppose");
    for dir in ["asked", "plain"] {
        home.ok(&format!("demo {dir}"));
        home.ok(&format!("observe {dir} ada=1 delivery=10 backup=4 price=2"));
    }
    let open = |dir| Live::resume(&home.0.join(dir)).unwrap();
    let (mut asked, mut plain) = (open("asked"), open("plain"));
    let before = asked.status(None).unwrap();
    // A short delivery makes the buyer connect the backup from the next tick on.
    let short = Change::Observe(vec![("delivery", 3.0)]);
    let quiet = Change::Observe(vec![]);
    let report = asked.suppose(&[short, quiet]).unwrap();
    let changed = report["changed"].as_array().unwrap();
    let stock = changed.iter().find(|o| o["name"] == "stock").unwrap();
    assert_eq!(stock["after"]["value"], 7.0);
    assert_eq!(asked.status(None).unwrap(), before);

    // One that is refused halfway is taken back as well.
    let short = Change::Observe(vec![("delivery", 3.0)]);
    let reason = asked.suppose(&[short, Change::Withdraw(0, "grace")]);
    assert_eq!(
        reason.unwrap_err(),
        "nothing was observed for grace at tick 0"
    );
    assert_eq!(asked.status(None).unwrap(), before);

    for change in [
        Change::Observe(vec![("delivery", 3.0)]),
        Change::Observe(vec![("grace", 1.0)]),
        Change::Correct(1, "delivery", 12.0),
    ] {
        let after = [&mut asked, &mut plain].map(|live| {
            live.change(&change).unwrap();
            live.status(None).unwrap()
        });
        assert_eq!(after[0], after[1]);
    }
    drop((asked, plain));
    assert_eq!(home.ok("status asked"), home.ok("status plain"));
    assert_eq!(home.ok("check asked")["mismatches"], json!([]));
}
fn input(id: u64, name: &str) -> Value {
    json!({"id": id, "name": name, "does": "input"})
}
#[test]
fn a_refusal_of_the_engine_is_said_in_words() {
    let home = Home::new("words");
    // A sum of two numbers that has no end.
    home.plan(json!([
        input(1, "a"),
        input(2, "b"),
        {"id": 3, "name": "both", "does": "sum", "reads": [{"from": 1}, {"from": 2}]}
    ]));
    home.ok("start sums plan.json");
    let refused = home.output("observe sums a=1e308 b=1e308");
    let reason = String::from_utf8_lossy(&refused.stderr).to_string();
    assert_eq!(refused.status.code(), Some(1));
    let said = "both refused at tick 0: the result is not a finite number";
    assert!(reason.contains(said), "{reason}");
    assert_eq!(home.ok("status sums")["ticks"], 0);

    // A plan without an operation that carries a correction.
    home.ok("observe sums a=1 b=2");
    home.ok("correct sums 0 both 9");
    home.plan(json!([input(1, "a"), input(2, "b")]));
    for command in ["revise", "try"] {
        home.refuses(
            &format!("{command} sums plan.json"),
            "the plan lacks an operation that was observed, corrected or withdrawn",
        );
    }
    home.ok("correct sums 0 both original");
    home.ok("revise sums plan.json");
}
#[test]
fn a_long_chain_is_checked_as_fast_as_a_wide_plan() {
    // As many operations as a plan may have, each reading the one before, and
    // the last two reading each other. Only one operation at a time is free of
    // needs, and looking through all of them for each took seconds.
    const LENGTH: u64 = 4096;
    let link = |id: u64| {
        let reads: Vec<Value> = match id {
            1 => vec![],
            id if id == LENGTH - 1 => vec![json!({"from": id - 1}), json!({"from": LENGTH})],
            id => vec![json!({"from": id - 1})],
        };
        json!({"id": id, "name": format!("n{id}"), "does": "sum", "reads": reads})
    };
    let home = Home::new("chain");
    home.plan((1..=LENGTH).map(link).collect());
    let began = std::time::Instant::now();
    home.refuses("start chain plan.json", "a cycle runs through 4095, 4096");
    assert!(began.elapsed().as_secs() < 4, "{:?}", began.elapsed());
    assert!(!home.0.join("chain").exists());
}
#[test]
fn a_way_through_the_graph_explains_a_dependency() {
    let home = Home::new("why");
    home.ok("demo shop");
    let names = |found: &Value| -> Vec<String> {
        let each = found.as_array().unwrap().iter();
        each.map(|o| o["name"].as_str().unwrap().to_string())
            .collect()
    };
    let payment = home.ok("reach shop payment");
    assert_eq!(
        names(&payment["depends_on"]),
        ["total", "approval", "price", "ada", "grace", "edsger"]
    );
    assert_eq!(payment["needed_by"], json!([]));
    let ada = home.ok("reach shop 2");
    assert_eq!(names(&ada["needed_by"]), ["approval", "payment"]);
    assert_eq!(ada["depends_on"], json!([]));

    let named = |id: u64, name: &str| json!({"id": id.to_string(), "name": name});
    let why = home.ok("why shop payment grace");
    assert_eq!(
        why,
        json!({
            "id": "7", "name": "payment", "on": named(3, "grace"), "is_dependent": true,
            "path": [
                {"id": "7", "name": "payment", "slot": 1, "reads": named(5, "approval")},
                {"id": "5", "name": "approval", "slot": 1, "reads": named(3, "grace")},
            ],
        })
    );
    // The other way round there is nothing, until a connection is learned.
    let none = |found: &Value| found["is_dependent"] == false && found["path"].is_null();
    assert!(none(&home.ok("why shop grace payment")));
    assert!(none(&home.ok("why shop stock backup")));
    home.ok("observe shop delivery=3 backup=4");
    home.ok("observe shop");
    let learned = home.ok("why shop stock backup");
    assert_eq!(names(&learned["path"]), ["stock"]);
    assert_eq!(home.ok("why shop stock stock")["path"], json!([]));
    home.refuses("why shop stock nothing", "there is no operation nothing");
    home.refuses("reach shop nothing", "there is no operation nothing");
}
/// Programs read this output, so a field that goes, moves or changes its type
/// breaks them. Whoever changes this file on purpose has to say so.
#[test]
fn a_whole_status_stays_as_it_was() {
    let home = Home::new("whole");
    home.ok("demo shop");
    home.ok("observe shop ada=1 price=2.5");
    let expected: Value = serde_json::from_str(include_str!("data/live-status.json")).unwrap();
    assert_eq!(home.ok("status shop"), expected);
}
