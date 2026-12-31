use knotrail::{ordered2::*, Id, Pin};
pub type R<T> = Result<T, Box<dyn std::error::Error>>;
pub fn hex(p: Pin) -> String {
    p.iter().map(|x| format!("{x:02x}")).collect()
}
pub fn int(r: Record<'_>, key: &str) -> R<i64> {
    if let Some(Value::Int(i)) = r.get(key) {
        Ok(i)
    } else {
        Err("property".into())
    }
}
pub fn attrs(id: Id, tag: &str, props: &[(&str, i64)]) -> R<Edit> {
    let v = props
        .iter()
        .map(|&(k, x)| (k, Value::Int(x)))
        .collect::<Vec<_>>();
    Ok(Edit::PutNode(id, Body::new(tag, id, &v)?))
}
pub fn row(id: Id, refs: &[(Id, &str)]) -> R<Edit> {
    let e = refs
        .iter()
        .enumerate()
        .map(|(i, &(target, role))| -> R<EdgeDecl> {
            let id = id * 4096 + i as Id;
            Ok(EdgeDecl {
                id,
                target,
                port: 0,
                weight: 1.,
                body: Body::new(role, id, &[])?,
            })
        })
        .collect::<R<_>>()?;
    Ok(Edit::SetRow(id, e))
}

pub fn link(g: &Graph, id: Id, role: &str) -> R<Id> {
    let r = g.row(id)?;
    let mut ids = r
        .uses()
        .iter()
        .filter(|u| u.record.label == role)
        .map(|u| u.target);
    let first = ids.next().ok_or("missing port")?;
    if ids.next().is_some() {
        return Err("duplicate port".into());
    }
    Ok(first)
}
pub type Policy = [usize; 7];
pub fn read(g: &Graph, root: Id) -> R<(Policy, [Id; 7])> {
    let (p, ids) = read_dag(g, root)?;
    if ids.iter().enumerate().any(|(i, id)| ids[..i].contains(id)) {
        return Err("expected distinct tree sites".into());
    }
    Ok((p, ids))
}
pub fn read_dag(g: &Graph, root: Id) -> R<(Policy, [Id; 7])> {
    let mut ids = [root; 7];
    let mut times = [0; 7];
    for i in 0..7 {
        let id = ids[i];
        let r = g.get(id)?.record;
        if r.label != "Audit" {
            return Err("invalid tree".into());
        }
        times[i] = int(r, "time")?.try_into()?;
        if i < 3 {
            ids[2 * i + 1] = link(g, id, "Weak")?;
            ids[2 * i + 2] = link(g, id, "Useful")?;
        }
    }
    if !legal(&times) {
        return Err("invalid ordering".into());
    }
    Ok((times, ids))
}
pub fn legal(p: &Policy) -> bool {
    p.iter()
        .enumerate()
        .all(|(i, &x)| x % 4 == 0 && x < 64 && (i == 0 || x > p[(i - 1) / 2]))
}
pub fn graph(p: Policy, ids: [Id; 7]) -> R<Vec<Edit>> {
    let mut e = vec![];
    for (i, id) in ids.into_iter().enumerate() {
        e.push(attrs(id, "Audit", &[("time", p[i] as i64)])?);
        if i < 3 {
            e.push(row(
                id,
                &[(ids[2 * i + 1], "Weak"), (ids[2 * i + 2], "Useful")],
            )?);
        }
    }
    Ok(e)
}
