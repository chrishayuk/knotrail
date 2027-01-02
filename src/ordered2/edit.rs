//! Requested changes and their recorded form.
use super::{
    edge::EdgeDecl,
    record::{Body, Record},
    wire::{Kind, Reader, Writer},
};
use crate::{Error, Id};

/// One requested change. A batch is judged by its final state.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Declare or replace an occurrence. Its row stays as it is.
    PutNode(Id, Body),
    /// Remove an occurrence. Nothing may refer to it afterwards, and its own row
    /// must be empty, so add `SetRow(id, vec![])` to the batch if it has uses.
    RemoveNode(Id),
    /// Insert a new use before the given slot. Later slots move, IDs do not.
    InsertEdge(Id, usize, EdgeDecl),
    /// Replace the declaration of an existing use in place.
    ReplaceEdge(EdgeDecl),
    /// Remove one use. Equal siblings remain.
    RemoveEdge(Id),
    /// Replace the complete ordered row of an owner.
    SetRow(Id, Vec<EdgeDecl>),
}
/// Stored discriminants of [`Edit`].
pub(crate) mod op {
    pub const PUT_NODE: u8 = 0;
    pub const REMOVE_NODE: u8 = 1;
    pub const INSERT_EDGE: u8 = 2;
    pub const REPLACE_EDGE: u8 = 3;
    pub const REMOVE_EDGE: u8 = 4;
    pub const SET_ROW: u8 = 5;
}
impl Edit {
    fn encode(&self, w: &mut Writer) -> Result<(), Error> {
        match self {
            Edit::PutNode(id, body) => {
                w.byte(op::PUT_NODE);
                w.u64(*id);
                w.blob(body.as_bytes());
            }
            Edit::RemoveNode(id) => {
                w.byte(op::REMOVE_NODE);
                w.u64(*id);
            }
            Edit::InsertEdge(owner, slot, edge) => {
                w.byte(op::INSERT_EDGE);
                w.u64(*owner);
                w.u64(*slot as u64);
                w.blob(&edge.encode()?);
            }
            Edit::ReplaceEdge(edge) => {
                w.byte(op::REPLACE_EDGE);
                w.blob(&edge.encode()?);
            }
            Edit::RemoveEdge(id) => {
                w.byte(op::REMOVE_EDGE);
                w.u64(*id);
            }
            Edit::SetRow(owner, row) => {
                w.byte(op::SET_ROW);
                w.u64(*owner);
                w.u64(row.len() as u64);
                for edge in row {
                    w.blob(&edge.encode()?);
                }
            }
        }
        Ok(())
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        let edge = |r: &mut Reader<'_>| EdgeDecl::decode(r.blob()?);
        Ok(match r.byte()? {
            op::PUT_NODE => Edit::PutNode(r.u64()?, Record::decode(r.blob()?)?.into()),
            op::REMOVE_NODE => Edit::RemoveNode(r.u64()?),
            op::INSERT_EDGE => Edit::InsertEdge(r.u64()?, r.size()?, edge(r)?),
            op::REPLACE_EDGE => Edit::ReplaceEdge(edge(r)?),
            op::REMOVE_EDGE => Edit::RemoveEdge(r.u64()?),
            op::SET_ROW => {
                let (owner, len) = (r.u64()?, r.size()?);
                Edit::SetRow(owner, (0..len).map(|_| edge(r)).collect::<Result<_, _>>()?)
            }
            _ => return Err(Error::Unsupported),
        })
    }
}
pub(crate) fn encode(edits: &[Edit]) -> Result<Vec<u8>, Error> {
    let mut w = Writer::object(Kind::Edits);
    w.u64(edits.len() as u64);
    edits.iter().try_for_each(|e| e.encode(&mut w))?;
    Ok(w.finish())
}
pub(crate) fn decode(bytes: &[u8]) -> Result<Vec<Edit>, Error> {
    let mut edits = vec![];
    each(bytes, |edit| edits.push(edit))?;
    Ok(edits)
}
/// Refuse what [`decode`] refuses, without keeping the edits.
#[cfg(feature = "dense")]
pub(crate) fn check(bytes: &[u8]) -> Result<(), Error> {
    each(bytes, drop)
}
fn each(bytes: &[u8], mut take: impl FnMut(Edit)) -> Result<(), Error> {
    let mut r = Reader::object(bytes, Kind::Edits)?;
    for _ in 0..r.size()? {
        take(Edit::decode(&mut r)?);
    }
    r.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ordered2::Value;

    #[test]
    fn recorded_edits_round_trip_and_refuse_truncation() {
        let edge = |id, target| EdgeDecl {
            id,
            target,
            port: 0,
            weight: 1.0,
            body: Body::new("USES", 1, &[]).unwrap(),
        };
        let body = Body::new("Op", 7, &[("k", Value::Text("x"))]).unwrap();
        let edits = vec![
            Edit::PutNode(1, body),
            Edit::RemoveNode(2),
            Edit::InsertEdge(1, 0, edge(5, 1)),
            Edit::ReplaceEdge(edge(5, 3)),
            Edit::RemoveEdge(5),
            Edit::SetRow(1, vec![edge(6, 1), edge(7, 1)]),
        ];
        let bytes = encode(&edits).unwrap();
        assert_eq!(decode(&bytes).unwrap(), edits);
        for n in 0..bytes.len() {
            assert!(decode(&bytes[..n]).is_err());
        }
    }
}
