//! Asking the repository about the graph that a session was given.
use super::{lock, tables, Failed, Sessions};
use crate::{
    compute::{
        bases::{BaseTrust, Looked, Unsure},
        log::tables::{Limit, Parents, NOTHING},
        Codec, Operations, Session,
    },
    ordered2::{header::Header, Repository, Verify},
    Pin,
};
use rusqlite::Connection;

const UNREAD: Looked = Looked {
    refuted: None,
    trust: BaseTrust::NotKnown(Unsure::Unread),
};

fn look(tx: &Connection, bases: &[Pin], parents: Parents<'_>, limit: Limit) -> Looked {
    match tables::look_at(tx, bases.iter().copied(), parents, limit) {
        Some(look) => Looked {
            refuted: look.now,
            trust: look.says(bases),
        },
        None => Looked::nothing_refuted(),
    }
}
impl<C: Codec + 'static> Sessions<C> {
    /// Look now whether the graph that a session was given can come from a result that was
    /// found to be wrong. For an evolution give [`Evolution::session`]. **This only reports.**
    /// It writes nothing, and what [`Session::base_trust`] says stays as it was.
    ///
    /// It follows at most this many commits of the history, and as many that were replaced,
    /// and reads at most 25 times as many entries. **If that is not enough, the
    /// answer is [`BaseTrust::NotKnown`] and never that there is no known issue.** Opening
    /// allows 10,000. While no result was found to be wrong, this reads almost nothing.
    ///
    /// [`Evolution::session`]: crate::compute::Evolution::session
    pub fn base_trust<O: Operations>(
        &self,
        repository: &Repository,
        session: &Session<O>,
        commits: usize,
    ) -> Result<BaseTrust, Failed> {
        self.belongs(repository)?;
        Ok(look_in(repository, session, Limit::of(commits)).trust)
    }
    /// See [`Recall::look_at`](crate::compute::memo::Recall::look_at).
    pub(super) fn look_beside(&self, bases: &[Pin], parents: Parents<'_>) -> Looked {
        let Some(reader) = &self.reader else {
            return Looked::default();
        };
        let found = lock(reader).report(|tx| look(tx, bases, parents, Limit::UNASKED));
        match found {
            Ok(Some(looked)) => looked,
            Ok(None) => Looked::nothing_refuted(),
            Err(_) => UNREAD,
        }
    }
}
/// Look for a session in its repository, whether it can do so itself or not.
pub(super) fn look_in<O: Operations>(
    repository: &Repository,
    session: &Session<O>,
    limit: Limit,
) -> Looked {
    let bases = session.bases();
    let ask = || -> Result<Looked, Failed> {
        // The history is only loaded if there is something to look for.
        if repository.read(|tx| tables::refutations(tx))? == Some(NOTHING) {
            return Ok(Looked::nothing_refuted());
        }
        let store = repository.load(Verify::OnRead)?;
        let parents = |pin: &Pin| Ok(Header::load(&store, pin)?.parents);
        repository.read(|tx| Ok(look(tx, &bases, &parents, limit)))
    };
    ask().unwrap_or(UNREAD)
}
