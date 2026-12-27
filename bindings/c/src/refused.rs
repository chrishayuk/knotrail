//! Every reason to refuse a request, by a name that a host can turn into a
//! type of its own.
use knotrail::{
    compute::{Absent, Refusal, Unresumed},
    ordered2::{Conflict, Failure},
    Error, Id,
};
use serde_json::{json, Value};
use std::{fmt::Display, io::ErrorKind};

/// For a reason that a later version of the engine adds.
const OTHER: &str = "other";

/// A refused request, as the object that the reply holds under `refused`.
#[derive(Debug)]
pub(crate) struct Refused(pub Value);
impl Refused {
    fn new(kind: &str, message: impl Display) -> Self {
        Self(json!({"kind": kind, "message": message.to_string()}))
    }
    /// The request itself makes no sense. Nothing was done.
    pub fn request(message: impl Display) -> Self {
        Self::new("request", message)
    }
    pub fn closed() -> Self {
        Self::new("closed", "nothing open has this handle")
    }
    pub fn busy() -> Self {
        Self::new("busy", "another call is using this")
    }
    /// The caller and this library do not speak the same requests.
    pub fn format(library: u64, caller: u64) -> Self {
        let message = format!("this library speaks format {library}, the caller format {caller}");
        let mut refused = Self::new("format", message);
        refused.0["library"] = library.into();
        refused.0["caller"] = caller.into();
        refused
    }
    pub fn panicked(message: impl Display) -> Self {
        Self::new("panicked", message)
    }
    fn at(mut self, node: Option<Id>, tick: Option<u64>) -> Self {
        self.0["node"] = node.into();
        self.0["tick"] = tick.into();
        self
    }
    /// The edits do not replace a region and nothing else. `what` says which kind
    /// of thing `id` is.
    pub fn misfit(message: impl Display, what: &str, id: Option<Id>) -> Self {
        let mut refused = Self::new("misfit", message);
        refused.0["what"] = what.into();
        refused.0["id"] = id.into();
        refused
    }
    pub fn conflicts(conflicts: &[Conflict]) -> Self {
        let place = |conflict: &Conflict| match conflict {
            Conflict::Node(id) => json!(["node", id]),
            Conflict::Row(id) => json!(["row", id]),
            Conflict::Combined(error) => json!(["combined", error.to_string()]),
            other => json!([OTHER, format!("{other:?}")]),
        };
        let mut refused = Self::new("conflict", "both sides changed the same place");
        refused.0["places"] = conflicts.iter().map(place).collect();
        refused
    }
}
impl From<Error> for Refused {
    fn from(error: Error) -> Self {
        let kind = match error {
            Error::Unsupported => "unsupported",
            Error::Stale => "stale",
            Error::Damaged => "damaged",
            Error::Unread => "unread",
            Error::Invalid => "invalid",
            Error::Missing => "missing",
            Error::Limit => "limit",
            Error::Syntax => "syntax",
            _ => OTHER,
        };
        Self::new(kind, error)
    }
}
impl From<Failure> for Refused {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Graph(error) => error.into(),
            Failure::Io(error) => {
                let kind = match error.kind() {
                    ErrorKind::NotFound => "no_file",
                    ErrorKind::AlreadyExists => "file_exists",
                    ErrorKind::Unsupported => "unsupported",
                    _ => "file",
                };
                Self::new(kind, error)
            }
            Failure::Database(error) => Self::new("database", error),
            other => Self::new(OTHER, other),
        }
    }
}
/// What a call names and is not there. `what` says which of its names.
impl From<Absent> for Refused {
    fn from(absent: Absent) -> Self {
        let (what, node, tick) = match absent {
            Absent::Tick(tick) => ("tick", None, tick),
            Absent::Occurrence { node, tick } => ("occurrence", Some(node), tick),
            Absent::Observation { node, tick } => ("observation", Some(node), tick),
            Absent::Result { node, tick } => ("result", Some(node), tick),
            other => return Self::new(OTHER, other),
        };
        let mut refused = Self::new("absent", absent).at(node, Some(tick));
        refused.0["what"] = what.into();
        refused
    }
}
impl From<Refusal<String>> for Refused {
    fn from(refusal: Refusal<String>) -> Self {
        let (kind, node, tick) = match &refusal {
            Refusal::Graph(error) => return (*error).into(),
            Refusal::Absent(absent) => return (*absent).into(),
            Refusal::Operation { node, tick, error } => {
                let mut refused = Self::new("operation", &refusal).at(Some(*node), Some(*tick));
                refused.0["reason"] = error.as_str().into();
                return refused;
            }
            Refusal::Stranded(node) => ("stranded", Some(*node), None),
            Refusal::Foreign { node, tick } => ("foreign", Some(*node), Some(*tick)),
            Refusal::OtherGraph => ("other_graph", None, None),
            Refusal::Cycle => ("cycle", None, None),
            Refusal::Limit => ("operations", None, None),
            Refusal::Budget(..) => ("budget", None, None),
            Refusal::Stopped => ("stopped", None, None),
            _ => (OTHER, None, None),
        };
        Self::new(kind, refusal).at(node, tick)
    }
}
impl From<Unresumed<String>> for Refused {
    fn from(unresumed: Unresumed<String>) -> Self {
        match unresumed {
            Unresumed::Archive(failure) => failure.into(),
            Unresumed::Refused(refusal) => refusal.into(),
            other => Self::new(OTHER, other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use knotrail::compute::{Measure, Resource};

    #[test]
    fn every_refusal_keeps_its_kind_and_place() {
        let (node, tick) = (7, 3);
        let error = "why".to_string();
        for (refusal, kind, at) in [
            (Refusal::Graph(Error::Missing), "missing", None),
            (Refusal::OtherGraph, "other_graph", None),
            (
                Refusal::Absent(Absent::Tick(3)),
                "absent",
                Some((None, Some(3))),
            ),
            (Refusal::Stranded(7), "stranded", Some((Some(7), None))),
            (
                Refusal::Foreign { node, tick },
                "foreign",
                Some((Some(7), Some(3))),
            ),
            (Refusal::Cycle, "cycle", None),
            (Refusal::Limit, "operations", None),
            (
                Refusal::Budget(Measure::Logical, Resource::Reads),
                "budget",
                None,
            ),
            (Refusal::Stopped, "stopped", None),
            (
                Refusal::Operation { node, tick, error },
                "operation",
                Some((Some(7), Some(3))),
            ),
        ] {
            let Refused(refused) = refusal.into();
            let (node, tick) = at.unwrap_or_default();
            assert_eq!(refused["kind"], kind);
            assert_eq!(
                (&refused["node"], &refused["tick"]),
                (&json!(node), &json!(tick))
            );
        }
        for (absent, what) in [
            (Absent::Occurrence { node, tick }, "occurrence"),
            (Absent::Observation { node, tick }, "observation"),
            (Absent::Result { node, tick }, "result"),
        ] {
            let Refused(refused) = absent.into();
            let place = json!([refused["what"], refused["node"], refused["tick"]]);
            assert_eq!(place, json!([what, 7, 3]));
        }
    }
}
