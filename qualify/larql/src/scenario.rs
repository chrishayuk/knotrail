//! What is done to the model. Each group asks one question.
use crate::program::{put, Part, Plan, Program, Rows, ADD, NORM, SUBTRACT, TOKEN};
use knotrail::snapshot::Id;
use knotrail_qualify::{exchanged, Change, Dice, Expect, Outcome, Qualification, Step, Way};

pub type Model<'s> = Qualification<'s, Program, Rows>;
/// Left out of repeated runs, because the session has to be asked again to
/// stop early afterwards.
pub const AUDITED: &str = "exchange, with an audit";
/// `He` and `.`, two tokens that a short story can have anywhere.
const OTHERS: [usize; 2] = [1544, 13];

/// Every addition of the model by position: that of token and place, and two
/// for each layer.
pub fn additions(plan: &Plan) -> Vec<(&'static str, Id)> {
    let mut out = vec![];
    for position in 0..plan.positions {
        out.push(("exchange, embedding", plan.start(position)));
        for layer in 0..plan.layers {
            let group = match layer < plan.layers / 2 {
                true => "exchange, early layers",
                false => "exchange, late layers",
            };
            for part in [Part::AttentionSum, Part::FeedSum] {
                out.push((group, plan.part(layer, position, part)));
            }
        }
    }
    out
}
fn exchange(model: &Model<'_>, group: &'static str, id: Id) -> Outcome<Step<Vec<f32>>> {
    let edit = exchanged(&model.graph()?, id, [0, 1])?;
    let step = Step::new(group, format!("exchange {id}"), Change::Edit(vec![edit]));
    Ok(step.expecting(Expect::Same { ran: 1 }))
}
/// Can values alone stop a change, at every place where they should?
pub fn exchange_all(model: &mut Model<'_>, plan: &Plan) -> Outcome<()> {
    for (n, (group, id)) in additions(plan).into_iter().enumerate() {
        let step = exchange(model, group, id)?;
        // Some are stopped halfway at one point after another first.
        model.step(match n % 16 {
            5 => step.by(Way::Interrupted),
            _ => step,
        })?;
    }
    Ok(())
}
/// Does a change go wherever it has to, and nowhere else?
pub fn change_values(model: &mut Model<'_>, plan: &Plan, tokens: &[usize]) -> Outcome<()> {
    let last = plan.positions - 1;
    for position in [0, plan.positions / 2, last] {
        for token in [OTHERS[0], OTHERS[1], tokens[position]] {
            let edit = put(plan.token(position), TOKEN, token)?;
            let step = Step::new(
                "another token",
                format!("token {position}"),
                Change::Edit(vec![edit]),
            );
            let last_input = plan.input_of(plan.layers, last);
            let reached = vec![plan.start(position), last_input, plan.scores()];
            model.step(step.expecting(Expect::Changes(reached)))?;
        }
    }
    for layer in 0..plan.layers {
        let sum = plan.part(layer, last, Part::AttentionSum);
        let [into, mixed] = [
            plan.input_of(layer, last),
            plan.part(layer, last, Part::Attention),
        ];
        for uses in [&[into][..], &[into, mixed]] {
            let edits = vec![plan.reads(sum, uses)?];
            let step = Step::new(
                "cut attention",
                format!("layer {layer}"),
                Change::Edit(edits),
            );
            model.step(step.expecting(Expect::Changes(vec![sum, plan.scores()])))?;
        }
    }
    // On paper the order of what attention sums up means nothing. In 32 bits
    // the last ones can differ.
    for layer in [0, plan.layers / 2, plan.layers - 1] {
        let attention = plan.part(layer, last, Part::Attention);
        let earlier = last - model_from(model, attention)?;
        if earlier < 2 {
            continue;
        }
        let row = model.graph()?.row(attention)?;
        let mut uses: Vec<_> = row.uses().iter().map(|u| u.declaration()).collect();
        uses.swap(1, earlier);
        uses.swap(1 + earlier, 2 * earlier);
        let edit = knotrail::ordered2::Edit::SetRow(attention, uses);
        let name = format!("layer {layer}");
        model.step(Step::new("reorder sources", name, Change::Edit(vec![edit])))?;
    }
    Ok(())
}
/// The first position that an attention reads.
fn model_from(model: &Model<'_>, attention: Id) -> Outcome<usize> {
    let graph = model.graph()?;
    let node = graph.get(attention)?;
    match node.record.get("from") {
        Some(knotrail::ordered2::Value::Uint(n)) => Ok(n as usize),
        _ => Err("this is no attention".into()),
    }
}
/// Does an edit that changed no value still count once a later one makes it
/// matter?
pub fn hide_and_show(model: &mut Model<'_>, plan: &Plan, tokens: &[usize]) -> Outcome<()> {
    const HIDDEN: &str = "hidden difference";
    const SHOWN: &str = "shown by a later edit";
    let hidden =
        |name: &str, change, ran| Step::new(HIDDEN, name, change).expecting(Expect::Same { ran });
    let shown =
        |name: &str, change, ids| Step::new(SHOWN, name, change).expecting(Expect::Changes(ids));
    let scores = plan.scores();
    // The same token twice. The later one is read from the earlier place, which
    // is the same until the earlier token is another one.
    let equal = |a: &usize| (0..*a).find(|b| tokens[*b] == tokens[*a]);
    let twice = (0..plan.positions)
        .rev()
        .find_map(|a| Some((equal(&a)?, a)));
    let (one, two) = twice.ok_or("no token comes twice")?;
    let sum = plan.start(two);
    let bind = |to| {
        Ok::<_, Box<dyn std::error::Error>>(plan.reads(sum, &[plan.token(to), plan.place(two)])?)
    };
    let token = |position, token| put(plan.token(position), TOKEN, token);
    model.step(hidden("read the twin", Change::Edit(vec![bind(one)?]), 1))?;
    let changed = vec![plan.start(one), sum, scores];
    let edit = token(one, OTHERS[0])?;
    model.step(shown(
        "change the twin",
        Change::Edit(vec![edit]),
        changed.clone(),
    ))?;
    // Nobody reads this one any more.
    let step = Step::new(
        "unread token",
        "change it",
        Change::Edit(vec![token(two, OTHERS[1])?]),
    );
    model.step(step.expecting(Expect::Changes(vec![plan.token(two)])))?;
    let edits = vec![token(one, tokens[one])?, token(two, tokens[two])?];
    model.step(shown("both back", Change::Edit(edits), changed))?;
    model.step(hidden(
        "read the own one",
        Change::Edit(vec![bind(two)?]),
        1,
    ))?;

    for layer in [0, plan.layers / 2, plan.layers - 1] {
        let position = plan.positions - 1;
        let sum = plan.part(layer, position, Part::AttentionSum);
        // A difference depends on the order that a sum did not depend on.
        let mut step = exchange(model, HIDDEN, sum)?;
        step.name = "exchange before subtracting".into();
        model.step(step)?;
        for label in [SUBTRACT, ADD] {
            let change = Change::Edit(vec![put(sum, label, 0)?]);
            model.step(shown(label, change, vec![sum, scores]))?;
        }
        // Its own value in the place of a result, then another one before it.
        let into = plan.input_of(layer, position);
        let own = model.value(sum).ok_or("no value")?.clone();
        model.step(hidden(
            "pin to its own value",
            Change::Replace(sum, own.clone()),
            0,
        ))?;
        let mut other = model.value(into).ok_or("no value")?.clone();
        other.iter_mut().for_each(|n| *n = -*n);
        let step = Step::new(
            "behind a pin",
            "change before it",
            Change::Replace(into, other),
        );
        model.step(step.expecting(Expect::Changes(vec![into])))?;
        model.step(shown("unpin", Change::Restore(sum), vec![sum, scores]))?;
        model.step(shown(
            "back",
            Change::Restore(into),
            vec![into, sum, scores],
        ))?;
    }
    Ok(())
}
/// Do operations that refuse leave everything as it was?
pub fn refuse(model: &mut Model<'_>, plan: &Plan) -> Outcome<()> {
    for position in [0, plan.positions - 1] {
        for layer in [0, plan.layers - 1] {
            let norm = plan.part(layer, position, Part::FeedNorm);
            let edits = vec![put(norm, NORM, 999)?];
            let step = Step::new("refused", "no such norm", Change::Edit(edits));
            model.step(step.expecting(Expect::Refused))?;
        }
    }
    Ok(())
}
/// Is whoever depends on history told of a change that no value shows?
pub fn audit(model: &mut Model<'_>, plan: &Plan) -> Outcome<()> {
    let last = plan.scores();
    let step = Step::new(
        "begin an audit",
        "begin",
        Change::Edit(plan.audit_of(last)?),
    );
    model.step(step.expecting(Expect::Changes(vec![plan.audit()])))?;
    let middle = plan.part(plan.layers / 2, plan.positions / 2, Part::FeedSum);
    let late = plan.part(plan.layers - 1, plan.positions - 1, Part::FeedSum);
    for id in [plan.start(0), middle, late] {
        for _ in 0..2 {
            let step = exchange(model, AUDITED, id)?;
            let told = Expect::Changes(vec![plan.audit()]);
            model.step(step.expecting(told))?;
        }
    }
    let edits = vec![
        knotrail::ordered2::Edit::SetRow(plan.audit(), vec![]),
        knotrail::ordered2::Edit::RemoveNode(plan.audit()),
    ];
    model.step(Step::new("end an audit", "end", Change::Edit(edits)))?;
    model.skip_again()
}
/// Any operation but the last, evenly.
fn any(dice: &mut Dice, plan: &Plan) -> Id {
    1 + dice.below(plan.scores() as usize - 1) as Id
}
/// Put something in the place of any result, mostly in probes.
pub fn intervene(model: &mut Model<'_>, plan: &Plan, dice: &mut Dice, count: usize) -> Outcome<()> {
    for n in 0..count {
        let id = any(dice, plan);
        let own = model.value(id).ok_or("no value")?.clone();
        let value: Vec<f32> = match n % 4 {
            0 => vec![0.0; own.len()],
            // The smallest possible difference in one number.
            1 => {
                let at = dice.below(own.len());
                let mut near = own;
                near[at] = f32::from_bits(near[at].to_bits() ^ 1);
                near
            }
            2 => own.iter().map(|n| n * 2.0).collect(),
            _ => model.value(any(dice, plan)).ok_or("no value")?.clone(),
        };
        let group = match n % 4 {
            0 => "probe, zeros",
            1 => "probe, one bit",
            2 => "probe, doubled",
            _ => "probe, another row",
        };
        let name = format!("operation {id}");
        let step = Step::new(group, &name, Change::Replace(id, value));
        // Every tenth for good, and taken back after the next one.
        if n % 10 == 9 {
            let next = any(dice, plan);
            model.step(Step {
                group: "replace",
                ..step
            })?;
            let edit = Change::Replace(next, vec![0.5; plan_width(model, next)?]);
            model.step(Step::new("probe behind a replacement", &name, edit).by(Way::Try))?;
            model.step(Step::new("restore", name, Change::Restore(id)))?;
        } else {
            model.step(step.by(Way::Try))?;
        }
    }
    for n in 0..count / 8 {
        let additions = additions(plan);
        let (_, id) = additions[dice.below(additions.len())];
        model.step(exchange(model, "probe, exchange", id)?.by(Way::Try))?;
        let edit = put(plan.token(dice.below(plan.positions)), TOKEN, OTHERS[n % 2])?;
        let step = Step::new("probe, another token", "token", Change::Edit(vec![edit]));
        model.step(step.by(Way::Try))?;
    }
    Ok(())
}
fn plan_width(model: &Model<'_>, id: Id) -> Outcome<usize> {
    Ok(model.value(id).ok_or("no value")?.len())
}
