//! Saves sessions beside their graphs, for tests that do not care how a commit is
//! published. Each file is a repository that is made when it is not there.
use knotrail::{
    compute::{
        tables::Failed, Codec, Evolution, Evolve, Operations, Options, Session, Sessions, Unopened,
    },
    ordered2::{Durability, Repository, Store},
};
use std::{cell::RefCell, path::Path, sync::Arc};

pub struct Shelf<C: Codec> {
    repo: RefCell<Repository>,
    pub sessions: Arc<Sessions<C>>,
}
#[allow(dead_code)]
impl<C: Codec + 'static> Shelf<C> {
    pub fn open(file: &Path, codec: C, room: u64) -> Self {
        let mut repo = match file.exists() {
            true => Repository::open(file, Durability::System).unwrap(),
            false => Repository::create(file, Durability::System).unwrap(),
        };
        Self {
            sessions: Arc::new(Sessions::of(&mut repo, codec, room).unwrap()),
            repo: RefCell::new(repo),
        }
    }
    /// Publish what is missing and try again.
    fn publishing(
        &self,
        store: &Store<'_>,
        mut save: impl FnMut(&mut Repository) -> Result<(), Failed>,
    ) -> Result<(), Failed> {
        let mut commits = vec![];
        loop {
            let repo = &mut self.repo.borrow_mut();
            match save(repo) {
                Err(Failed::Unpublished(commit)) if !commits.contains(&commit) => {
                    commits.push(commit);
                    repo.compact(store, &commits, 1 << 20).unwrap();
                }
                saved => return saved,
            }
        }
    }
    pub fn save<O: Operations<Value = C::Value>>(
        &self,
        name: &str,
        store: &Store<'_>,
        session: &mut Session<O>,
    ) -> Result<(), Failed> {
        self.publishing(store, |repo| self.sessions.save(repo, name, session))
    }
    pub fn save_evolution<O: Evolve<Value = C::Value>>(
        &self,
        name: &str,
        store: &Store<'_>,
        evolution: &mut Evolution<O>,
    ) -> Result<(), Failed> {
        self.publishing(store, |repo| {
            self.sessions.save_evolution(repo, name, evolution)
        })
    }
    pub fn resume<O: Operations<Value = C::Value>>(
        &self,
        name: &str,
        ops: O,
        store: &Store<'_>,
        options: Options,
    ) -> Result<Option<Session<O>>, Unopened<O::Error>> {
        let repo = self.repo.borrow();
        self.sessions.open(&repo, name, ops, store, options)
    }
    pub fn resume_evolution<O: Evolve<Value = C::Value>>(
        &self,
        name: &str,
        ops: O,
        store: &mut Store<'_>,
        options: Options,
    ) -> Result<Option<Evolution<O>>, Unopened<O::Error>> {
        let repo = self.repo.borrow();
        self.sessions
            .open_evolution(&repo, name, ops, store, options)
    }
    /// Bytes of everything derived.
    pub fn held(&self) -> u64 {
        self.sessions.held(&self.repo.borrow()).unwrap()
    }
}
