//! Beginning a corrected evolution from the evidence of one that cannot learn again.
//!
//! The first one stays as it is, with all that it was told. See
//! `docs/doubted-learning.md`, points L6 and L6a.
use super::{based, Sessions, Unopened};
use crate::{
    compute::{
        log::{
            first_entry,
            tables::{self, Failed, Limit, Source, Traced},
        },
        Codec, Evolution, Evolve, ExecutionContract, Misplaced, Operations, Options, Session,
        Subject, Supply,
    },
    ordered2::{Repository, Store},
    Error, Hex, Id, Pin,
};
use std::{collections::BTreeSet, error, fmt};

/// Leads the name of the branch that says where a corrected evolution comes from.
const BRANCH: &str = "knotrail/corrected/";

/// A corrected evolution that no save has taken yet.
#[non_exhaustive]
pub struct Corrected<O: Evolve> {
    /// It was told everything but what was left out.
    pub evolution: Evolution<O>,
    /// All that was named, by tick. **Keep it.** The evidence itself stays in the log of the
    /// first one, where [`Log::supplied`](crate::compute::Log::supplied) finds it.
    pub left_out: Vec<Misplaced>,
}
impl<O: Evolve> fmt::Debug for Corrected<O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Corrected")
            .field("evolution", &self.evolution)
            .field("left_out", &self.left_out)
            .finish()
    }
}
/// Where a corrected evolution comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Origin {
    /// The name of the first one, or None if the repository does not have it.
    pub name: Option<String>,
    /// The digest of the first entry of its log.
    pub begin: Pin,
    /// The number and the digest of its last entry then. None if that is lost, and then
    /// only a branch says where this comes from.
    pub last: Option<(u64, Pin)>,
    /// What was left out. **None if that is lost, which does not mean that nothing was.**
    /// The two logs can still be compared.
    pub left_out: Option<Vec<Misplaced>>,
}
/// Why no corrected evolution began. Nothing was written.
#[derive(Debug)]
#[non_exhaustive]
pub enum Uncorrected<E> {
    /// The first one could not be read or followed.
    Unopened(Unopened<E>),
    /// What was named is not what has no place. This lists all of it at once.
    Misnamed {
        /// These have no place and were not named.
        unnamed: Vec<Misplaced>,
        /// These were named, and they have a place or were never supplied.
        needless: Vec<(u64, Id, Supply)>,
    },
}
impl<E: fmt::Display> fmt::Display for Uncorrected<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unopened(unopened) => unopened.fmt(f),
            Self::Misnamed { unnamed, needless } => {
                f.write_str("no corrected evolution began.")?;
                if !unnamed.is_empty() {
                    f.write_str(" This has no place and was not named:")?;
                    unnamed.iter().try_for_each(|one| write!(f, " {one};"))?;
                }
                if !needless.is_empty() {
                    f.write_str(" This was named and has a place, or was never supplied:")?;
                }
                needless.iter().try_for_each(|(tick, node, supply)| {
                    write!(f, " {supply:?} of {node} at tick {tick};")
                })
            }
        }
    }
}
impl<E: fmt::Debug + fmt::Display + 'static> error::Error for Uncorrected<E> {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Unopened(unopened) => unopened.source(),
            Self::Misnamed { .. } => None,
        }
    }
}
impl<E, F: Into<Unopened<E>>> From<F> for Uncorrected<E> {
    fn from(failed: F) -> Self {
        Self::Unopened(failed.into())
    }
}
impl<C: Codec + 'static> Sessions<C> {
    /// Begin another evolution from the evidence of a saved one that is
    /// [doubtful](crate::compute::Trust::Doubtful), without the observations and
    /// replacements that are named here by tick and occurrence. None if there is no session
    /// of that name.
    ///
    /// This is the way out if [learning again](Evolution::learn_again) finds evidence that
    /// is [misplaced](crate::compute::Relearned::misplaced), since nothing can be taken out
    /// of a log. **The first one stays as it is,** with all that it was told, and can be read.
    ///
    /// **Nothing is left out that was not named.** If anything else has no place, or if
    /// something that was named has one, this is refused as [`Uncorrected::Misnamed`], which
    /// lists all of it. A withdrawal goes with its observation.
    ///
    /// All ticks are learned here, on the commit that the first one last started from. No
    /// saved result and no checkpoint is used. Each tick has the budget of the options, and
    /// so has each correction, as if the caller had told them. If one is refused, nothing
    /// remains of this call. Only what was saved of the first one counts.
    ///
    /// If the file does not say any more what was found to be wrong, this is refused as
    /// [`Failed::Refuted`], as [`Sessions::begin_evolution`] is.
    ///
    /// Save it under another name. Under the same one that is refused as [`Error::Stale`].
    /// Its first save also says where it comes from, for [`Sessions::origin`], and makes a
    /// branch `knotrail/corrected/…` at its base. If there is a branch of that name already,
    /// the save is refused as [`Error::Stale`] too, and writes nothing.
    ///
    /// Refused as [`Error::Unsupported`] if the first one is not doubtful.
    pub fn begin_corrected<O>(
        &self,
        repository: &Repository,
        name: &str,
        without: impl IntoIterator<Item = (u64, Id, Supply)>,
        ops: O,
        store: &mut Store<'_>,
        options: Options,
    ) -> Result<Option<Corrected<O>>, Uncorrected<O::Error>>
    where
        O: Evolve<Value = C::Value>,
    {
        self.belongs(repository).map_err(Failed::from)?;
        let found = repository.read(|tx| {
            let log = tables::load(tx, &repository.lineage(), name)?;
            // What is found to be wrong after this puts the new one in doubt. If nobody knows
            // what was before, it would stay in doubt here.
            log.map(|log| Ok((log, tables::refutations_or_why(tx)?)))
                .transpose()
        });
        let found = found.map_err(|failed| self.explain(repository, failed))?;
        let Some((log, refuted)) = found else {
            return Ok(None);
        };
        let given = ExecutionContract::of(&ops, &*self.codec);
        log.agree(Subject::Evolution, &given)?;
        if !log.is_doubtful() {
            return Err(Unopened::Refused(Error::Unsupported.into()).into());
        }
        let made = log.without_misplaced(ops, &*self.codec, store, options);
        let (mut evolution, left_out) = made?;
        let named: BTreeSet<_> = without.into_iter().collect();
        let place = |one: &Misplaced| (one.tick, one.node, one.supply);
        let absent: BTreeSet<_> = left_out.iter().map(place).collect();
        if named != absent {
            let unnamed = left_out.into_iter();
            return Err(Uncorrected::Misnamed {
                unnamed: unnamed.filter(|one| !named.contains(&place(one))).collect(),
                needless: named.difference(&absent).copied().collect(),
            });
        }
        let session = evolution.session_mut();
        session.begins(refuted);
        let looked = based::look_in(repository, session, Limit::UNASKED);
        session.found_of_base(looked);
        let last = log.last();
        session.comes_from(Source {
            begin: log.entries()[0].digest(),
            last: (last.number(), last.digest()),
            left_out: left_out.clone(),
        });
        Ok(Some(Corrected {
            evolution,
            left_out,
        }))
    }
    /// Where a saved evolution comes from, if it began as a
    /// [corrected](Sessions::begin_corrected) one. None if nothing in the file says that it
    /// did. Refused as [`Error::Missing`] if there is no session of that name, and as
    /// [`Error::Damaged`] if what would say so is damaged and no branch says it.
    pub fn origin(&self, repository: &Repository, name: &str) -> Result<Option<Origin>, Failed> {
        self.belongs(repository)?;
        let explain = |failed| self.explain(repository, failed);
        let lineage = repository.lineage();
        let read = repository.read(|tx| tables::origin(tx, &lineage, name));
        let (own, found) = read.map_err(explain)?;
        let (begin, last, left_out) = match found {
            Traced::Source(source) => (source.begin, Some(source.last), Some(source.left_out)),
            Traced::Nothing | Traced::Damaged => {
                let heads = repository.branches()?;
                let named = heads.iter().find_map(|(name, _)| begin_in(name, &own));
                match named {
                    Some(begin) => (begin, None, None),
                    None if found == Traced::Damaged => return Err(Error::Damaged.into()),
                    None => return Ok(None),
                }
            }
        };
        let name = repository.read(|tx| tables::begun_by(tx, &begin));
        Ok(Some(Origin {
            name: name.map_err(explain)?,
            begin,
            last,
            left_out,
        }))
    }
}
/// The branch that the first save of a corrected evolution makes, and the commit that it
/// names. None for any other save.
pub(super) fn branch<O, C>(
    lineage: &Pin,
    name: &str,
    codec: &C,
    session: &Session<O>,
) -> Result<Option<(String, Pin)>, Error>
where
    O: Operations,
    C: Codec<Value = O::Value>,
{
    let notes = &session.state().notes;
    let Some(source) = session.source().filter(|_| notes.end().is_none()) else {
        return Ok(None);
    };
    let own = first_entry(*lineage, name, codec, session)?;
    let name = format!("{BRANCH}{:?}/{:?}", Hex(&source.begin), Hex(&own));
    Ok(Some((name, notes.base().0)))
}
/// The first entry that the name of a branch gives as the origin of the one that begins with
/// another.
fn begin_in(branch: &str, own: &Pin) -> Option<Pin> {
    let (begin, of) = branch.strip_prefix(BRANCH)?.split_once('/')?;
    if of != format!("{:?}", Hex(own)) || begin.len() != 64 || !begin.is_ascii() {
        return None;
    }
    let mut pin = Pin::default();
    for (byte, at) in pin.iter_mut().zip((0..).step_by(2)) {
        *byte = u8::from_str_radix(&begin[at..at + 2], 16).ok()?;
    }
    Some(pin)
}
