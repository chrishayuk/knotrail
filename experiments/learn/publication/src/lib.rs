#![doc = include_str!("../README.md")]
//! Experiment with a single authoritative Core branch over separately pinned
//! executable, learning history and permission revisions. See README.md.
//!
//! Use [Live] for fresh checks. Lower-level calls taking a shared repository
//! require a trusted [Repository::open] or [Repository::create] handle.
//! [Repository::look] is a frozen snapshot and cannot observe revocations.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use knotrail::{
    ordered2::{
        commit, Body, Commit, Edit, Failure, Graph, Record, Repository, Store, Value, Verify,
    },
    Id, Pin,
};
pub use knotrail_learn::evidence::{Definition, Permissions};
use knotrail_learn::history::{Decision, History};

/// The only branch that can confer current authority in this protocol.
pub const PUBLISHED: &str = "publication/live/v1";
// This append-only scratch branch retains staged native projections, including
// unselected ones. Its tip never selects the current permission.
const STAGING: &str = "publication/projections/v1";

/// Operation failure. After any storage failure reopen before deciding whether
/// to retry. Core can report an error after publication has committed.
#[derive(Debug)]
pub enum Error {
    /// A caller supplied an obsolete publication or attempted to rewind authority.
    Stale,
    /// Current standing does not permit the requested use.
    Denied,
    /// A binding or claim did not validate.
    Invalid(&'static str),
    /// A graph operation failed.
    Graph(knotrail::Error),
    /// A repository operation failed.
    Storage(Failure),
    /// A decision history failed validation.
    History(knotrail_learn::Failure),
}
impl From<Failure> for Error {
    fn from(e: Failure) -> Self {
        match e {
            Failure::Graph(knotrail::Error::Stale) => Self::Stale,
            other => Self::Storage(other),
        }
    }
}
impl From<knotrail::Error> for Error {
    fn from(e: knotrail::Error) -> Self {
        Self::Graph(e)
    }
}
impl From<knotrail_learn::Failure> for Error {
    fn from(e: knotrail_learn::Failure) -> Self {
        Self::History(e)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "publication: {self:?}")
    }
}
impl std::error::Error for Error {}
/// A fallible publication operation.
pub type Result<T> = std::result::Result<T, Error>;

/// Exact native revisions and decisions requested by the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Definition as read by the acquisition.
    pub executable: Definition,
    /// Candidate History tip in the same repository.
    pub authority: Pin,
    /// Native Acquire decision for the exact executable.
    pub acquisition: Id,
    /// Latest Qualify decision for this acquisition and versioned scope.
    pub qualification: Id,
    /// Consumer contract name.
    pub scope: String,
    /// Consumer's interpreter and configuration identity.
    pub version: String,
}

/// Descriptive receipt. Never accepted as a capability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Manifest revision.
    pub head: Pin,
    /// Projection revision.
    pub permission: Pin,
    /// Binding as published.
    pub request: Request,
    /// Standing at that historical point. None means invalidated.
    pub standing: Option<Permissions>,
}

/// Canonical contract name to put in the consumer's Qualify decision.
/// The byte lengths prevent separators in either component from aliasing.
pub fn scope(name: &str, version: &str) -> String {
    format!(
        "publication-v1/{}:{name}/{}:{version}",
        name.len(),
        version.len()
    )
}

/// Read the live pointer only. This does not verify or grant any use.
pub fn head(repo: &Repository) -> Result<Option<Pin>> {
    Ok(repo.head(PUBLISHED)?)
}

fn expect(repo: &Repository, expected: Option<Pin>) -> Result<()> {
    if head(repo)? != expected {
        return Err(Error::Stale);
    }
    Ok(())
}

fn verify(history: &History, r: &Request) -> Result<Option<Permissions>> {
    if r.version.trim().is_empty() || r.scope.trim().is_empty() || history.head() != r.authority {
        return Err(Error::Invalid("missing contract or wrong authority"));
    }
    let acq = history
        .get(r.acquisition)
        .ok_or(Error::Invalid("unknown acquisition"))?;
    if acq.input != r.executable.revision
        || !matches!(acq.decision, Decision::Acquire { subject, .. } if subject == r.executable.node)
    {
        return Err(Error::Invalid("acquisition does not bind that executable"));
    }
    let key = scope(&r.scope, &r.version);
    let latest = history
        .entries()
        .filter(|entry| match &entry.decision {
            Decision::Qualify {
                acquisition, scope, ..
            } => *acquisition == r.acquisition && *scope == key,
            _ => false,
        })
        .last()
        .ok_or(Error::Invalid("unqualified contract"))?;
    if latest.id != r.qualification {
        return Err(Error::Stale);
    }
    let standing = history.standing(r.acquisition, &key);
    if acq.invalidated.is_some() && standing.is_some() {
        return Err(Error::Invalid("invalidated acquisition retained authority"));
    }
    Ok(standing)
}

fn projection(
    store: &Store<'_>,
    parent: Option<Pin>,
    r: &Request,
    standing: Option<Permissions>,
) -> Result<Commit> {
    let p = standing.unwrap_or_default();
    let body = Body::new(
        "PermissionV1",
        1,
        &[
            ("authority", Value::Bytes(&r.authority)),
            ("executable", Value::Bytes(&r.executable.revision)),
            ("root", Value::Uint(r.executable.node)),
            ("acquisition", Value::Uint(r.acquisition)),
            ("qualification", Value::Uint(r.qualification)),
            ("scope", Value::Text(&r.scope)),
            ("version", Value::Text(&r.version)),
            ("live", Value::Bool(standing.is_some())),
            ("execute", Value::Bool(p.execute)),
            ("promote", Value::Bool(p.promote)),
        ],
    )?;
    Ok(commit(store, parent.as_slice(), &[Edit::PutNode(1, body)])?)
}
fn manifest(
    store: &Store<'_>,
    parent: Option<Pin>,
    r: &Request,
    permission: Pin,
) -> Result<Commit> {
    let body = Body::new(
        "PublicationV1",
        1,
        &[
            ("authority", Value::Bytes(&r.authority)),
            ("executable", Value::Bytes(&r.executable.revision)),
            ("root", Value::Uint(r.executable.node)),
            ("permission", Value::Bytes(&permission)),
        ],
    )?;
    Ok(commit(store, parent.as_slice(), &[Edit::PutNode(1, body)])?)
}
fn pin(record: Record<'_>, key: &'static str) -> Result<Pin> {
    match record.get(key) {
        Some(Value::Bytes(x)) => x.try_into().map_err(|_| Error::Invalid(key)),
        _ => Err(Error::Invalid(key)),
    }
}
fn parent(g: &Graph<'_>) -> Result<Option<Pin>> {
    match g.parents()?.as_slice() {
        [] => Ok(None),
        [p] => Ok(Some(*p)),
        _ => Err(Error::Invalid("nonlinear metadata")),
    }
}
// Recheck forward movement on cold reads as well as on publication. Merely
// copying old manifest fields onto a new native commit cannot restore a grant.
fn check_lineage(store: &Store<'_>, graph: &Graph<'_>, mut authority: Pin) -> Result<()> {
    let mut prior = parent(graph)?;
    while let Some(pin_id) = prior {
        let previous = Graph::open(store, pin_id)?;
        let target = pin(previous.get(1)?.record, "authority")?;
        loop {
            authority = parent(&Graph::open(store, authority)?)?.ok_or(Error::Stale)?;
            if authority == target {
                break;
            }
        }
        prior = parent(&previous)?;
    }
    Ok(())
}

fn read(store: &Store<'_>, at: Pin) -> Result<(Snapshot, History)> {
    let graph = Graph::open(store, at)?;
    let publication = graph.get(1)?.record;
    let permission = pin(publication, "permission")?;
    let p = Graph::open(store, permission)?;
    let record = p.get(1)?.record;
    let number = |k| match record.get(k) {
        Some(Value::Uint(x)) => Ok(x),
        _ => Err(Error::Invalid("missing ID")),
    };
    let text = |k| match record.get(k) {
        Some(Value::Text(x)) => Ok(x.to_owned()),
        _ => Err(Error::Invalid("missing contract")),
    };
    let request = Request {
        executable: Definition {
            revision: pin(record, "executable")?,
            node: number("root")?,
        },
        authority: pin(record, "authority")?,
        acquisition: number("acquisition")?,
        qualification: number("qualification")?,
        scope: text("scope")?,
        version: text("version")?,
    };
    check_lineage(store, &graph, request.authority)?;
    let history = History::open(store, request.authority)?;
    let standing = verify(&history, &request)?;
    if projection(store, parent(&p)?, &request, standing)?.pin() != permission
        || manifest(store, parent(&graph)?, &request, permission)?.pin() != at
    {
        return Err(Error::Invalid("noncanonical or inconsistent binding"));
    }
    Ok((
        Snapshot {
            head: at,
            permission,
            request,
            standing,
        },
        history,
    ))
}

/// Staged permission only. This handle has no effect until activation.
#[derive(Debug)]
pub struct Prepared {
    copy: Pin,
    expected: Option<Pin>,
    snapshot: Snapshot,
}

impl Prepared {
    /// Identity for checking an uncertain outcome after reopening.
    pub fn candidate(&self) -> &Snapshot {
        &self.snapshot
    }
}

/// Persist only a non-authoritative projection. The application stages the
/// executable and the linear History first, using Core's public API.
pub fn stage(repo: &mut Repository, expected: Option<Pin>, r: &Request) -> Result<Prepared> {
    expect(repo, expected)?;
    let prior = repo.head(STAGING)?;
    let store = repo.load(Verify::Now)?;
    let history = if let Some(at) = expected {
        let (_, mut prior_history) = read(&store, at)?;
        if prior_history.head() == r.authority {
            return Err(Error::Stale);
        }
        prior_history
            .advance(&store, r.authority)
            .map_err(|_| Error::Stale)?;
        prior_history
    } else {
        History::open(&store, r.authority)?
    };
    let standing = verify(&history, r)?;
    let permission = projection(&store, prior, r, standing)?;
    let next = manifest(&store, expected, r, permission.pin())?;
    let prepared = Prepared {
        copy: repo.copy(),
        expected,
        snapshot: Snapshot {
            head: next.pin(),
            permission: permission.pin(),
            request: r.clone(),
            standing,
        },
    };
    repo.publish(STAGING, &permission, &[])?;
    Ok(prepared)
}

/// Compare-and-publish exactly one manifest from the expected live parent.
/// No independent movement of a staging branch can grant authority.
pub fn activate(repo: &mut Repository, prepared: Prepared) -> Result<Snapshot> {
    let Prepared {
        copy,
        expected,
        snapshot,
    } = prepared;
    if repo.copy() != copy {
        return Err(Error::Invalid("different repository"));
    }
    expect(repo, expected)?;
    let store = repo.load(Verify::Now)?;
    Graph::open(&store, snapshot.permission)?;
    let next = manifest(&store, expected, &snapshot.request, snapshot.permission)?;
    if next.pin() != snapshot.head {
        return Err(Error::Invalid("manifest drift"));
    }
    repo.publish(PUBLISHED, &next, &[])?;
    Ok(snapshot)
}

/// Stage a derived permission and atomically select it with a native manifest.
pub fn publish(repo: &mut Repository, expected: Option<Pin>, r: &Request) -> Result<Snapshot> {
    let prepared = stage(repo, expected, r)?;
    activate(repo, prepared)
}

/// Verify a published snapshot on the live branch's ancestry, without
/// authorising execution or subsequent discovery.
pub fn historical(repo: &Repository, at: Pin) -> Result<Snapshot> {
    let mut tip = head(repo)?.ok_or(Error::Stale)?;
    let store = repo.load(Verify::Now)?;
    while tip != at {
        tip = parent(&Graph::open(&store, tip)?)?.ok_or(Error::Stale)?;
    }
    Ok(read(&store, at)?.0)
}

fn checked(
    repo: &Repository,
    expected: Pin,
    request: &Request,
) -> Result<(Snapshot, Store<'static>)> {
    expect(repo, Some(expected))?;
    let store = repo.load(Verify::Now)?;
    let (snapshot, _) = read(&store, expected)?;
    if snapshot.request != *request {
        return Err(Error::Invalid("request differs from published binding"));
    }
    expect(repo, Some(expected))?;
    Ok((snapshot, store))
}

/// Check the live binding. The receipt can describe a denial or revocation.
/// Requires an open, non-snapshot repository. Prefer [Live::current].
pub fn current(repo: &Repository, expected: Pin, request: &Request) -> Result<Snapshot> {
    Ok(checked(repo, expected, request)?.0)
}

/// Disposable verified read session. Holds an immutable Core store in memory.
/// Each use needs the same live, non-snapshot repository copy and unchanged head.
/// Rebind after a publication or a native backup.
pub struct Session {
    copy: Pin,
    snapshot: Snapshot,
    store: Store<'static>,
}

/// Fully verify the requested current publication once. The session can be
/// dropped at any time. For this trusted-handle API, supply an open repository
/// on every call, never a transaction snapshot. Prefer [Live::bind].
pub fn bind(repo: &Repository, expected: Pin, request: &Request) -> Result<Session> {
    let (snapshot, store) = checked(repo, expected, request)?;
    Ok(Session {
        copy: repo.copy(),
        snapshot,
        store,
    })
}

impl Session {
    fn validate(&self, repo: &Repository) -> Result<()> {
        if self.copy != repo.copy() {
            return Err(Error::Invalid("different repository"));
        }
        expect(repo, Some(self.snapshot.head))
    }

    fn use_now<T>(
        &self,
        repo: &Repository,
        promote: bool,
        run: impl FnOnce(&Graph<'_>, Id) -> T,
    ) -> Result<T> {
        self.validate(repo)?;
        let p = self.snapshot.standing.ok_or(Error::Denied)?;
        if !(if promote { p.promote } else { p.execute }) {
            return Err(Error::Denied);
        }
        let subject = self.snapshot.request.executable;
        let graph = Graph::open(&self.store, subject.revision)?;
        let result = run(&graph, subject.node);
        self.validate(repo)?;
        Ok(result)
    }

    /// Run the same checked computation under current execution permission.
    /// The callback must be pure. A concurrent head change discards its output.
    pub fn execute<T>(
        &self,
        repo: &Repository,
        run: impl FnOnce(&Graph<'_>, Id) -> T,
    ) -> Result<T> {
        self.use_now(repo, false, run)
    }

    /// Use only the promotion grant, with the same live checks as execution.
    pub fn promote<T>(
        &self,
        repo: &Repository,
        run: impl FnOnce(&Graph<'_>, Id) -> T,
    ) -> Result<T> {
        self.use_now(repo, true, run)
    }
}

/// Run a pure consumer computation at the checked executable pin. Any change
/// of head during execution discards the result. Avoid external side effects.
/// Requires an open, non-snapshot repository. Prefer [Bound::execute].
pub fn execute<T>(
    repo: &Repository,
    expected: Pin,
    r: &Request,
    run: impl FnOnce(&Graph<'_>, Id) -> T,
) -> Result<T> {
    bind(repo, expected, r)?.execute(repo, run)
}

/// Check promotion independently of execution. Any derived publication still
/// requires a fresh compare-and-publish against the same expected head.
/// Requires an open, non-snapshot repository. Prefer [Bound::promote].
pub fn promote<T>(
    repo: &Repository,
    expected: Pin,
    r: &Request,
    run: impl FnOnce(&Graph<'_>, Id) -> T,
) -> Result<T> {
    bind(repo, expected, r)?.promote(repo, run)
}

/// Reproduce a historical result by explicit request. This bypasses live
/// permissions for analysis only and never advances or restores the live head.
/// Separate this caller from deployment. Any consumer with the raw repository
/// could also read these graph inputs directly.
pub fn reproduce<T>(
    repo: &Repository,
    at: Pin,
    run: impl FnOnce(&Graph<'_>, Id) -> T,
) -> Result<T> {
    let old = historical(repo, at)?;
    let store = repo.load(Verify::Now)?;
    let subject = old.request.executable;
    Ok(run(&Graph::open(&store, subject.revision)?, subject.node))
}

/// Preferred read interface. The owned native connection is always opened
/// directly. Clients cannot substitute a frozen [Repository::look] transaction.
pub struct Live(Repository);

impl Live {
    /// Open a dedicated connection for this deployment.
    pub fn open(path: &std::path::Path) -> Result<Self> {
        Ok(Self(Repository::open(
            path,
            knotrail::ordered2::Durability::System,
        )?))
    }
    /// Discover the currently selected manifest without granting a use.
    pub fn head(&self) -> Result<Option<Pin>> {
        head(&self.0)
    }
    /// Verify a current request. A verified denial is still a denial.
    pub fn current(&self, expected: Pin, request: &Request) -> Result<Snapshot> {
        current(&self.0, expected, request)
    }
    /// Reconstruct the permission and bind it to this connection.
    pub fn bind(&self, expected: Pin, request: &Request) -> Result<Bound<'_>> {
        Ok(Bound {
            repo: &self.0,
            session: bind(&self.0, expected, request)?,
        })
    }
}

/// A disposable verified session tied to its own live connection.
pub struct Bound<'a> {
    repo: &'a Repository,
    session: Session,
}

impl Bound<'_> {
    /// Check the current head before and after the pure execution callback.
    pub fn execute<T>(&self, run: impl FnOnce(&Graph<'_>, Id) -> T) -> Result<T> {
        self.session.execute(self.repo, run)
    }
    /// Independently check permission to offer this definition for discovery.
    pub fn promote<T>(&self, run: impl FnOnce(&Graph<'_>, Id) -> T) -> Result<T> {
        self.session.promote(self.repo, run)
    }
}
