//! From a declared computation to one that has been shown to work.
use crate::imported::{Imported, Part};
use knotrail::{
    compute::{Evaluation, Operations, Options, Refusal, Session},
    ordered2::{Graph, Occurrence, Outgoing},
    snapshot::{pin, Error, Id, Pin},
};
use std::fmt;

/// Operations that say in advance what they can run.
///
/// [`Operations::version`] must cover the numerical method. The engine sees
/// tensors and segments as occurrences like any other, so [`Operations::run`] is
/// also called for those that an operation needs. [`Part::of`] tells them apart.
pub trait Provider: Operations {
    /// Whether results follow this numerical contract exactly.
    fn follows(&self, contract: &str) -> bool;
    /// Whether this operation can run, judged by its declaration and ordered
    /// uses. Refuse unknown kinds and unknown attributes.
    fn supports(&self, node: &Occurrence<'_>, uses: &[Outgoing<'_>]) -> Result<(), String>;
}
/// Why a graph cannot run on a provider.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unfit {
    /// The graph could not be read.
    Graph(Error),
    /// It is a catalogue. It declares no computation.
    Catalogue,
    /// The provider computes numbers in another way than this.
    Contract(String),
    /// Every operation that the provider does not support, and why.
    Operations(Vec<(Id, String)>),
}
impl From<Error> for Unfit {
    fn from(e: Error) -> Self {
        Self::Graph(e)
    }
}
impl fmt::Display for Unfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Graph(e) => write!(f, "the graph cannot be read: {e:?}"),
            Self::Catalogue => write!(f, "the graph declares no computation"),
            Self::Contract(contract) => write!(f, "nothing here follows {contract}"),
            Self::Operations(all) => {
                write!(f, "{} operations are not supported", all.len())?;
                let first = all.first();
                first.map_or(Ok(()), |(id, why)| write!(f, ", first {id}: {why}"))
            }
        }
    }
}
impl std::error::Error for Unfit {}

/// A graph and a provider that can run all of it. This says nothing yet about
/// whether the results are right, or whether the segments are intact.
#[derive(Clone, Debug)]
pub struct Executable<P> {
    provider: P,
    state: Pin,
    output: Id,
}
impl<P: Provider + Clone> Executable<P> {
    /// Check the contract and every operation. Nothing runs.
    pub fn new(graph: &Graph<'_>, provider: P) -> Result<Self, Unfit> {
        let program = Imported::open(graph)?.program.ok_or(Unfit::Catalogue)?;
        if !provider.follows(program.contract) {
            return Err(Unfit::Contract(program.contract.into()));
        }
        let mut refused = vec![];
        for node in graph.nodes()? {
            let row = graph.row(node.id)?;
            let supported = match Part::of(&node) {
                Some(Part::Operation) => provider.supports(&node, row.uses()),
                Some(_) => Ok(()),
                None => Err(format!("unknown declaration {}", node.record.label)),
            };
            refused.extend(supported.err().map(|why| (node.id, why)));
        }
        match refused.is_empty() {
            true => Ok(Self {
                provider,
                state: graph.state(),
                output: program.output,
            }),
            false => Err(Unfit::Operations(refused)),
        }
    }
    /// The operation whose result is wanted.
    pub fn output(&self) -> Id {
        self.output
    }
    /// Follow the graph with Knotrail's own engine: its caches, budgets, stops
    /// and incremental reruns. Nothing runs until it is demanded, so the
    /// provider never sees the source or the program. After moving to an edited graph, check that one
    /// with [`Executable::new`] too.
    pub fn start(
        &self,
        graph: &Graph<'_>,
        options: Options,
    ) -> Result<Session<P>, Refusal<P::Error>> {
        if graph.state() != self.state {
            return Err(Error::Stale.into());
        }
        let mut session = Session::new(self.provider.clone(), graph, options)?;
        session.change_options(|o| o.evaluation = Evaluation::OnDemand);
        Ok(session)
    }
    /// Run a history from nothing and compare results that were established
    /// some other way. Every expected identity must match exactly.
    pub fn qualify(
        &self,
        graph: &Graph<'_>,
        options: Options,
        history: Vec<Tick<P::Value>>,
    ) -> Result<Qualified, Mismatch<P::Error>> {
        let mut session = self.start(graph, options)?;
        let mut evidence = self.state.to_vec();
        let version = self.provider.version();
        evidence.extend(version);
        let mut checked = 0;
        for (tick, Tick { observed, expected }) in (0..).zip(history) {
            evidence.extend((observed.len() as u64).to_le_bytes());
            for (node, value) in &observed {
                evidence.extend(node.to_le_bytes());
                evidence.extend(self.provider.identity(value));
            }
            session.observe(graph, observed)?;
            session.demand(graph, tick, expected.iter().map(|(node, _)| *node))?;
            evidence.extend((expected.len() as u64).to_le_bytes());
            for (node, expected) in expected {
                let value = session.value(tick, node);
                let found = value.map(|value| self.provider.identity(value));
                if found != Some(expected) {
                    return Err(Mismatch::Differs { tick, node, found });
                }
                evidence.extend(node.to_le_bytes());
                evidence.extend(expected);
                checked += 1;
            }
        }
        match checked {
            0 => Err(Mismatch::NothingExpected),
            _ => Ok(Qualified {
                state: self.state,
                provider: version,
                evidence: pin(&evidence),
                checked,
            }),
        }
    }
}
/// One step of a history to qualify on.
#[derive(Clone, Debug)]
pub struct Tick<V> {
    /// Values supplied to operations.
    pub observed: Vec<(Id, V)>,
    /// Identities of results, as [`Operations::identity`] gives them, from a
    /// source that does not use the provider under test.
    pub expected: Vec<(Id, Pin)>,
}
/// Evidence for one graph, one provider and one history. It does not extend to
/// other inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Qualified {
    /// Identity of the graph's content.
    pub state: Pin,
    /// Version of the provider.
    pub provider: Pin,
    /// Digest of the graph, the provider, everything observed and expected.
    pub evidence: Pin,
    /// Number of results compared.
    pub checked: usize,
}
/// Why a graph did not qualify.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mismatch<E> {
    /// The run ended early.
    Refused(Refusal<E>),
    /// A result differs, or there is none.
    Differs {
        /// When.
        tick: u64,
        /// Where.
        node: Id,
        /// What was computed instead.
        found: Option<Pin>,
    },
    /// The history expects no result, so it cannot show anything.
    NothingExpected,
}
impl<E> From<Refusal<E>> for Mismatch<E> {
    fn from(refusal: Refusal<E>) -> Self {
        Self::Refused(refusal)
    }
}
