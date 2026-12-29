//! What is known of the graph that somebody was given, once results were found to be wrong.
//!
//! An evolution may have learned that graph from such a result. Whoever runs on it is told and
//! refused nothing. See `docs/doubted-learning.md`, points B1 to B4.
use super::log::tables::NOTHING;
use crate::{Hex, Pin};
use std::fmt;

/// Whether the graph that a session or an evolution was given can come from a wrong result.
/// **This only reports.** Nothing is repaired, given up or refused because of it. Whether an
/// evolution learned wrongly itself is what [`Trust`](super::Trust) says.
///
/// There will be no fifth answer, so that nobody has to take one for another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BaseTrust {
    /// Nothing was found to be wrong, or nothing that it is known to rest on. **That is no
    /// proof that it is right.** Nobody finds a graph that was built anew by hand from
    /// values in doubt, or one that a correction replaced and that no log names.
    NoKnownIssue,
    /// An evolution learned it, or a graph that it builds on, and has not learned that again
    /// since a result was found to be wrong. It is a possibility and not a finding.
    Affected(Box<Suspect>),
    /// An evolution learned it, or a graph that it builds on, and learned another one in its
    /// place once a result was found to be wrong.
    Wrong(Box<Suspect>),
    /// Nobody can say. **This is no `NoKnownIssue`.**
    NotKnown(Unsure),
}
/// A graph that may come from a wrong result. If there are several, this is one that was
/// replaced, or else the one with the fewest commits between it and the base.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Suspect {
    /// The commit that the session was given.
    pub base: Pin,
    /// The one that was learned: the base itself or one in its history.
    pub learned: Pin,
    /// The saved evolution that learned it.
    pub session: String,
    /// Every session whose log says that a result was wrong. Which of these results the
    /// graph comes from, if any, is not known.
    pub refuted: Vec<Refuted>,
}
/// A session in which results were found to be wrong. Its [log](super::Log) has the
/// [receipts](super::Receipt).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Refuted {
    /// The name of the session.
    pub session: String,
    /// How many receipts say so.
    pub receipts: u64,
}
/// Why nothing can be said of a base.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unsure {
    /// Nobody has looked since the session was given it, or since it heard of another wrong
    /// result. Ask `Sessions::base_trust`. Nobody looks in a probe.
    #[default]
    NotAsked,
    /// Whether any result was found to be wrong cannot be told, because something is damaged.
    Refutations,
    /// There is more to look at than the limit allows.
    Limit,
    /// A part of a history or of a log is missing, damaged, or could not be read just then.
    Unread,
    /// Nothing is damaged. An evolution learned graphs on the same base and gave them up
    /// before a save, by another correction, so the file has never had all of them. The graph
    /// that the session was given can be one of these, for example from another copy.
    GivenUp,
}
/// What somebody found who looked at a base.
#[derive(Debug, Default)]
pub(super) struct Looked {
    /// The refutations that this is about. None if they are not known.
    pub refuted: Option<Pin>,
    pub trust: BaseTrust,
}
impl Looked {
    pub fn nothing_refuted() -> Self {
        Self {
            refuted: Some(NOTHING),
            trust: BaseTrust::NoKnownIssue,
        }
    }
}
impl Default for BaseTrust {
    fn default() -> Self {
        Self::NotKnown(Unsure::NotAsked)
    }
}
impl fmt::Display for BaseTrust {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (what, suspect) = match self {
            Self::NoKnownIssue => return f.write_str("no known issue"),
            Self::NotKnown(unsure) => return write!(f, "not known: {unsure}"),
            Self::Affected(suspect) => ("potentially affected", suspect),
            Self::Wrong(suspect) => ("confirmed to be wrong", suspect),
        };
        let Suspect {
            base,
            learned,
            session,
            refuted,
        } = &**suspect;
        let (base, learned) = (Hex(base), Hex(learned));
        write!(f, "{what}: the graph {base:?} rests on {learned:?}, ")?;
        write!(
            f,
            "which {session:?} learned. Results were found to be wrong"
        )?;
        for (at, one) in refuted.iter().enumerate() {
            write!(f, "{} {:?}", if at == 0 { " in" } else { "," }, one.session)?;
        }
        Ok(())
    }
}
impl fmt::Display for Unsure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAsked => "nobody has looked",
            Self::Refutations => "it cannot be told whether a result was found to be wrong",
            Self::Limit => "there is more to look at than the limit allows",
            Self::Unread => "a part of a history or of a log is missing or cannot be read",
            Self::GivenUp => {
                "it can be a graph that an evolution learned and corrected again before a save"
            }
        })
    }
}
