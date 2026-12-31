//! Eligibility experiments. The full execution archive is never truncated.
use super::*;
use std::cmp::Reverse;
use world::{shuffle, Input};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Policy {
    Window(usize),
    Full,
    Context,
    Indexed,
    Sham,
    Bandit,
    Random,
    Exhaustive,
}
use Policy::*;
const ARMS: [Policy; 13] = [
    Window(0),
    Window(4),
    Window(8),
    Window(16),
    Window(32),
    Window(64),
    Window(128),
    Full,
    Context,
    Sham,
    Bandit,
    Random,
    Exhaustive,
];

#[derive(Default)]
struct Ucb {
    pulls: [usize; 2],
    wins: [usize; 2],
}
impl Ucb {
    fn choose(&self) -> usize {
        if let Some(i) = self.pulls.iter().position(|n| *n == 0) {
            return i;
        }
        let t = self.pulls.iter().sum::<usize>() as f64;
        let value = |i: usize| {
            let n = self.pulls[i] as f64;
            self.wins[i] as f64 / n + (2. * t.ln() / n).sqrt()
        };
        usize::from(value(1) > value(0))
    }
    fn reward(&mut self, i: usize, success: bool) {
        self.pulls[i] += 1;
        self.wins[i] += usize::from(success);
    }
}

#[derive(Default, Serialize)]
struct Totals {
    trials: usize,
    teacher_queries: usize,
    search_primitives: usize,
    promotions: usize,
    context_work: Work,
    context_rows: usize,
    prior_programs_tested: usize,
    exact: usize,
    novel_tasks: usize,
    novel_exact: usize,
    repeat_exact: usize,
    keyed_exact: usize,
    distinct: usize,
    direct_calls: usize,
    switches: usize,
    contexts: usize,
    blocks: Vec<usize>,
}

// No task identifier enters the promotion decision. Ties prefer later
// certificates. Reestablish temporal order for both ranking and linking.
fn promoted(
    bank: &Library,
    policy: Policy,
    maps: &Maps,
    rows: &[Lesson],
    t: &mut Totals,
) -> Vec<usize> {
    let len = bank.len();
    match policy {
        Window(n) => (len.saturating_sub(n)..len).collect(),
        Full => (0..len).collect(),
        Exhaustive => vec![],
        Context | Sham => {
            let mut observed = rows
                .iter()
                .filter(|r| matches!(r.input, Input::Tile(_, false)));
            let probes = [observed.next().unwrap(), observed.next().unwrap()];
            t.context_rows += 2;
            t.prior_programs_tested += len;
            let mut scored: Vec<_> = bank
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let mut matches = 0;
                    for (j, r) in probes.iter().enumerate() {
                        let y = p.run(maps, r.input, &mut t.context_work);
                        matches +=
                            usize::from(y == probes[j ^ usize::from(policy == Sham)].label());
                    }
                    Reverse((matches, i))
                })
                .collect();
            scored.sort_unstable();
            let mut picked: Vec<_> = scored
                .into_iter()
                .take(16)
                .map(|Reverse((_, i))| i)
                .collect();
            picked.sort_unstable();
            picked
        }
        _ => unreachable!(),
    }
}

fn eligible(bank: &Library, ids: &[usize]) -> Index<Dense> {
    let mut index = Index::default();
    for &i in ids {
        index.push(bank[i].clone());
    }
    index
}

fn play(lab: &Lab, goals: &[Rule], strategy: Policy) -> Value {
    let mut probes = probes::Probes::default();
    let mut bank = Library::new();
    let mut keyed: Vec<(Rule, Option<Rc<Program>>)> = vec![];
    let mut learner = Ucb::default();
    let mut last = None;
    let mut t = Totals {
        blocks: vec![0; 10],
        ..Totals::default()
    };
    let mut hits = String::new();
    let mut actions = String::new();
    let mut receipt = vec![];
    for (i, &goal) in goals.iter().enumerate() {
        let seed = lab.seed * 10000 + i as u64;
        let action = match strategy {
            Bandit => [Window(16), Context][learner.choose()],
            Random => {
                let mut pair = [Window(16), Context];
                shuffle(&mut pair, seed + 900_000);
                pair[0]
            }
            other => other,
        };
        t.switches += usize::from(last.is_some_and(|p| p != action));
        last = Some(action);
        t.contexts += usize::from(action == Context);
        if matches!(strategy, Bandit | Random) {
            actions.push(if action == Context { 'c' } else { 'r' });
        }
        let rows = lab.panel(goal, false);
        let ids = if action == Indexed {
            t.context_rows += 2;
            probes.select(bank.len(), &rows, &mut t.prior_programs_tested)
        } else {
            promoted(&bank, action, &lab.maps, &rows, &mut t)
        };
        t.promotions += ids.len();
        let index = eligible(&bank, &ids);
        let arm = if action == Exhaustive {
            Arm::Exhaustive
        } else {
            Arm::Inherited
        };
        let (mut p, a) = index.search(grammar(goal), seed, arm, &lab.maps, &rows);
        if strategy == Bandit {
            learner.reward(usize::from(action == Context), p.is_some());
        }
        update(&mut p, i);
        t.trials += a.work.candidates;
        t.teacher_queries += a.work.teacher_queries;
        t.search_primitives += a.work.execution.primitives;
        t.direct_calls += usize::from(a.parent_stage.is_some());
        let exact = lab.hits(goal, p.as_deref(), &mut Work::default()) == 16;
        hits.push(if exact { '1' } else { '0' });
        t.exact += usize::from(exact);
        t.blocks[i * 10 / goals.len()] += usize::from(exact);
        let slot = keyed.iter().position(|(r, _)| *r == goal);
        if slot.is_none() {
            t.novel_tasks += 1;
            t.novel_exact += usize::from(exact);
        } else {
            t.repeat_exact += usize::from(exact);
        }
        let j = slot.unwrap_or_else(|| {
            keyed.push((goal, None));
            keyed.len() - 1
        });
        receipt.push((
            ids,
            a.winner,
            a.parent_stage,
            a.work.candidates,
            a.counterexample_ids,
        ));
        if let Some(winner) = p {
            if action == Indexed {
                probes.add(&winner, bank.len(), &lab.maps, &mut t.context_work);
            }
            keyed[j].1 = Some(winner.clone());
            bank.push(winner);
        }
    }
    t.distinct = keyed.len();
    t.keyed_exact = keyed
        .iter()
        .filter(|(k, p)| lab.hits(*k, p.as_deref(), &mut Work::default()) == 16)
        .count();
    let pin = knotrail::pin(&serde_json::to_vec(&receipt).unwrap());
    json!({"strategy":format!("{strategy:?}"),"totals":t,"promotion_and_decisions":pin,"successes":hits,"choices":actions})
}

fn dormant(lab: &Lab) -> Value {
    let [a, b, c, ..] = lab.ids;
    let target = Rule::Branch(a, b, c);
    let mut bank = Library::new();
    let mut setup = 0;
    let keys = std::iter::once(target).chain(
        catalogue(3, lab.seed + 802)
            .into_iter()
            .filter(|r| *r != target)
            .take(128),
    );
    for (i, k) in keys.enumerate() {
        let (mut p, a) = discover(
            3,
            lab.seed * 10000 + i as u64,
            Arm::Exhaustive,
            &vec![],
            &lab.maps,
            &lab.panel(k, false),
        );
        setup += a.work.candidates;
        assert_eq!(a.winner, Some(k));
        update(&mut p, i);
        bank.push(p.unwrap());
    }
    let mut probes = vec![];
    for gap in [1, 8, 24, 48, 80, 128] {
        let history = bank[..=gap].to_vec();
        let rows = lab.panel(target, false);
        assert_eq!(
            lab.hits(target, Some(&history[0]), &mut Work::default()),
            16
        );
        for policy in [
            Some(Full),
            Some(Window(16)),
            Some(Context),
            Some(Sham),
            Some(Window(0)),
            None,
        ] {
            let mut t = Totals::default();
            let ids = match policy {
                Some(p) => promoted(&history, p, &lab.maps, &rows, &mut t),
                None => (1..=gap).chain([0]).collect(),
            };
            let (winner, r) =
                eligible(&history, &ids).trial(3, lab.seed * 10000 + 200, &lab.maps, &rows);
            let exact = lab.hits(target, winner.as_deref(), &mut Work::default()) == 16;
            probes.push(
                json!({"gap":gap,"strategy":policy.map_or("Oracle".into(),|p|format!("{p:?}")),
        "old_eligible":ids.contains(&0),"old_parent":r.parent_stage==Some(1),"exact":exact,
        "trials":r.work.candidates,"context_primitives":t.context_work.primitives}),
            );
        }
    }
    json!({"setup_trials":setup,"probes":probes})
}

fn curriculum(lab: &Lab) -> Vec<Rule> {
    let seed = lab.seed;
    let mut goals = lab.schedule(false);
    if seed >= 33 {
        for block in 1..10 {
            goals.extend(lab.curriculum(false, seed + 100 * block));
        }
    }
    goals
}
pub fn context(mode: &str) -> Value {
    let policy = match mode {
        "recent" => Window(16),
        "indexed" => Indexed,
        "context" => Context,
        "exhaustive" => Exhaustive,
        _ => panic!(),
    };
    Value::Array(
        (33..=48)
            .map(|seed| {
                let lab = Lab::new(seed);
                play(&lab, &curriculum(&lab), policy)
            })
            .collect(),
    )
}

pub fn report() -> Value {
    let mut results = vec![];
    for seed in 17..=48 {
        let lab = Lab::new(seed);
        let goals = curriculum(&lab);
        let arms: Vec<_> = ARMS
            .into_iter()
            .map(|strategy| play(&lab, &goals, strategy))
            .collect();
        let cached = play(&lab, &goals, Indexed);
        let reference = arms.iter().find(|v| v["strategy"] == "Context").unwrap();
        for k in ["successes", "promotion_and_decisions"] {
            assert_eq!(cached[k], reference[k]);
        }
        for k in [
            "exact",
            "keyed_exact",
            "search_primitives",
            "teacher_queries",
            "trials",
            "blocks",
        ] {
            assert_eq!(cached["totals"][k], reference["totals"][k]);
        }
        results.push(json!({"seed":seed,"goals":goals,"arms":arms,"recovery":dormant(&lab)}));
    }
    json!({"protocol":"promotion/1","histories":results})
}

// Conditional one-step comparisons. Advance only the declared parent.
// A "remote reuse" requires an actual parent outside the most recent 16
// certificates and the same rule, not just a match to a component.
fn paired(lab: &Lab, advance_context: bool) -> Value {
    let mut bank = Library::new();
    let mut probes = probes::Probes::default();
    let mut seen = vec![];
    let mut receipts = vec![];
    let mut counts = [[0usize; 4]; 2];
    let mut losses = vec![];
    let mut remote = 0;
    let mut max_active = 0;
    let mut max_visits = 0;
    let mut remote_gains = 0;
    let mut max_distance = 0;
    let mut distinct = vec![];
    for (i, k) in curriculum(lab).into_iter().enumerate() {
        let lesson = lab.panel(k, false);
        let repeat = seen.contains(&k);
        if !repeat {
            seen.push(k);
        }
        let seed = lab.seed * 10000 + i as u64;
        let mut visits = 0;
        let ids = probes.select(bank.len(), &lesson, &mut visits);
        assert_eq!(
            ids,
            promoted(&bank, Context, &lab.maps, &lesson, &mut Totals::default())
        );
        max_active = max_active.max(ids.len());
        max_visits = max_visits.max(visits);
        let recent = promoted(
            &bank,
            Window(16),
            &lab.maps,
            &lesson,
            &mut Totals::default(),
        );
        let try_with = |offers: &[usize]| {
            let (mut p, a) = eligible(&bank, offers).trial(grammar(k), seed, &lab.maps, &lesson);
            update(&mut p, i);
            let exact = lab.hits(k, p.as_deref(), &mut Work::default()) == 16;
            (p, exact, a)
        };
        let (context, c_ok, c) = try_with(&ids);
        let (short, r_ok, r) = try_with(&recent);
        counts[usize::from(repeat)][2 * usize::from(r_ok) + usize::from(c_ok)] += 1;
        if let Some(p) = &context {
            if let Some(parent) = &p.parent {
                let j = *ids.iter().find(|&&j| Rc::ptr_eq(&bank[j], parent)).unwrap();
                if p.rule == parent.rule && bank.len() - j > 16 && c_ok {
                    remote += 1;
                    remote_gains += usize::from(!r_ok);
                    max_distance = max_distance.max(bank.len() - j);
                }
            }
        }
        if r_ok && !c_ok {
            // Diagnostic only. Do not expose the goal, ranks or held outcome to policy.
            let explain = |positions: &[usize]| {
                let index = eligible(&bank, positions);
                let all = catalogue(grammar(k), seed);
                let n = all.len();
                let ordered = index.order(all, Arm::Inherited, seed, n);
                let rank = ordered.iter().position(|r| *r == k).unwrap() + 1;
                let offers = positions
                    .iter()
                    .map(|&j| (bank[j].stage + 1, bank[j].rule))
                    .collect::<Vec<_>>();
                let responses = positions
                    .iter()
                    .map(|&j| {
                        lesson
                            .iter()
                            .step_by(2)
                            .map(|l| bank[j].run(&lab.maps, l.input, &mut Work::default()))
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>();
                json!({"offers":offers,"rank":rank,"flag_off":responses})
            };
            losses.push(json!({"stage":i+1,"goal":k,"flag_off":lesson.iter().step_by(2).map(|l|l.label()).collect::<Vec<_>>(),"context":explain(&ids),"recent":explain(&recent),
              "prior_exact":bank.iter().filter(|p|p.rule==k).map(|p|p.stage+1).collect::<Vec<_>>() }));
        }
        receipts.push((
            ids,
            c.winner,
            c.parent_stage,
            r.winner,
            r.parent_stage,
            c_ok,
            r_ok,
        ));
        if let Some(p) = if advance_context { context } else { short } {
            if !distinct.contains(&p.rule) {
                distinct.push(p.rule);
            }
            probes.add(&p, bank.len(), &lab.maps, &mut Work::default());
            bank.push(p);
        }
    }
    json!({"seed":lab.seed,"parent":if advance_context{"context"}else{"recent"},
        "losses":losses,"first":counts[0],"repeat":counts[1],"remote_exact_calls":remote,
        "remote_gains":remote_gains,"max_distance":max_distance,
        "retained":bank.len(),"distinct":distinct.len(),"max_active":max_active,
        "max_posting_visits":max_visits,"pin":knotrail::pin(&serde_json::to_vec(&receipts).unwrap())})
}

pub fn followup() -> Value {
    let histories: Vec<_> = (49..=64)
        .flat_map(|seed| [false, true].map(|advance| paired(&Lab::new(seed), advance)))
        .collect();
    json!({"protocol":"paired/1","outcomes":["neither","context_only","recent_only","both"],"histories":histories})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equal_probe_answers_can_hide_a_known_rule() {
        let row = paired(&Lab::new(61), true);
        let loss = &row["losses"][0];
        assert_eq!(loss["stage"], 271);
        assert_eq!(loss["context"]["rank"], 49);
        assert_eq!(loss["recent"]["rank"], 48);
        for response in loss["context"]["flag_off"].as_array().unwrap() {
            assert_eq!(response[0], loss["flag_off"][0]);
            assert_eq!(response[1], loss["flag_off"][1]);
            assert_ne!(*response, loss["flag_off"]);
        }
    }
    #[test]
    fn outcomes_only_update_the_chosen_arm() {
        let mut u = Ucb::default();
        assert_eq!(u.choose(), 0);
        u.reward(0, false);
        assert_eq!(u.choose(), 1);
        u.reward(1, true);
        assert_eq!(u.choose(), 1);
        assert_eq!(u.wins, [0, 1]);
    }
    #[test]
    fn context_can_promote_an_older_certificate_without_modifying_the_archive() {
        let lab = Lab::new(17);
        let r = dormant(&lab);
        let rows = r["probes"].as_array().unwrap();
        let last = |name: &str| {
            rows.iter()
                .find(|p| p["gap"] == 128 && p["strategy"] == name)
                .unwrap()
        };
        assert_eq!(last("Window(16)")["old_eligible"], false);
        assert_eq!(last("Context")["old_parent"], true);
        assert_eq!(last("Oracle")["old_parent"], true);
    }
}
