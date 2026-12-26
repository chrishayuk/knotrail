//! Changes and what is expected of them.
use knotrail::{
    ordered2::{EdgeDecl, Edit, Graph},
    snapshot::{Error, Id},
};

/// One change.
#[derive(Clone, Debug)]
pub enum Change<V> {
    /// Commit these edits and follow the commit.
    Edit(Vec<Edit>),
    /// Put a value in the place of a result.
    Replace(Id, V),
    /// Take the replacement back.
    Restore(Id),
}
/// How a change is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// For good.
    Keep,
    /// First stopped at one point after another, each time with everything as
    /// before, and then for good.
    Interrupted,
    /// Tried in a probe and taken back.
    Try,
}
/// What the consumer says will happen. The results are compared in any case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expect {
    /// No result changes, and with early stopping at most this many operations
    /// run.
    Same {
        /// The most operations that may run.
        ran: usize,
    },
    /// At least these results change.
    Changes(Vec<Id>),
    /// An operation refuses it, and everything stays as it was.
    Refused,
    /// Nothing is known beforehand.
    Unknown,
}
/// A change with its name in the report.
#[derive(Clone, Debug)]
pub struct Step<V> {
    /// Lines of the report are summed up by this.
    pub group: &'static str,
    /// Names the step in findings.
    pub name: String,
    /// What to do.
    pub change: Change<V>,
    /// How to do it.
    pub way: Way,
    /// What should come of it.
    pub expect: Expect,
}
impl<V> Step<V> {
    /// A step that is kept and of which nothing is expected.
    pub fn new(group: &'static str, name: impl Into<String>, change: Change<V>) -> Self {
        Self {
            group,
            name: name.into(),
            change,
            way: Way::Keep,
            expect: Expect::Unknown,
        }
    }
    /// The same step made in another way.
    pub fn by(self, way: Way) -> Self {
        Self { way, ..self }
    }
    /// The same step with an expectation.
    pub fn expecting(self, expect: Expect) -> Self {
        Self { expect, ..self }
    }
}
/// An edit that exchanges two uses of an operation. They keep their names.
pub fn exchanged(graph: &Graph<'_>, owner: Id, slots: [usize; 2]) -> Result<Edit, Error> {
    let row = graph.row(owner)?;
    let mut uses: Vec<EdgeDecl> = row.uses().iter().map(|u| u.declaration()).collect();
    if slots.iter().any(|slot| *slot >= uses.len()) {
        return Err(Error::Missing);
    }
    uses.swap(slots[0], slots[1]);
    Ok(Edit::SetRow(owner, uses))
}
