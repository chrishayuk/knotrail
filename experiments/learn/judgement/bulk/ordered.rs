/// Research-only first import. Each sorted declaration optionally has one ordered row.
/// The caller cannot publish partial imports. No replacement of existing identifiers.
pub fn ordered_import(
    store: &Store<'_>,
    count: usize,
    edits: impl Iterator<Item = Result<Edit, Error>>,
) -> Result<Commit, Error> {
    use super::{
        schema::{node_key, slot_key},
        wire::{Kind, Writer},
    };
    let mut stage = Stage::new(store);
    let mut assembler = Assembler::new();
    let mut changes = Writer::object(Kind::Edits);
    changes.u64(count as u64);
    let mut seen = 0usize;
    let mut current = 0;
    let mut row_written = false;
    for next in edits {
        let e = next?;
        match &e {
            Edit::PutNode(id, body) if *id > current => {
                current = *id;
                row_written = false;
                assembler.node(&mut stage, node_key(*id), body.as_bytes())?;
            }
            Edit::SetRow(owner, row) if *owner == current && current > 0 && !row_written => {
                for (i, edge) in row.iter().enumerate() {
                    assembler.edge(&mut stage, slot_key(*owner, i), &edge.encode()?)?;
                }
                row_written = true;
            }
            _ => return Err(Error::Invalid),
        }
        e.encode(&mut changes)?;
        seen += 1;
    }
    if seen != count {
        return Err(Error::Invalid);
    }
    let roots = assembler.finish(&mut stage)?;
    Ok(Commit::seal(stage, &[], &roots, changes.finish()))
}
