//! Whether the graph that this was given can come from a wrong result.
use super::Session;
use crate::{
    compute::{
        bases::{BaseTrust, Looked},
        log::tables::NOTHING,
        Operations,
    },
    ordered2::{header::Header, Store},
    Pin,
};

impl<O: Operations> Session<O> {
    /// Whether the graph that this session or evolution was given can come from a result that
    /// was found to be wrong. **This only reports,** and nothing is refused because of it.
    ///
    /// It is what was found when somebody looked last: when this was opened from a repository,
    /// at a [rebase](crate::compute::Evolution::rebase) or a [revision](Session::revise)
    /// since, or when learning again was completed. [`BaseTrust::NoKnownIssue`] is only said
    /// if no other result was found to be wrong since then. A session that was begun here and
    /// not opened cannot find that out, also after a save, so it says that nobody has looked.
    /// [`Sessions::base_trust`](crate::compute::Sessions::base_trust) looks now.
    pub fn base_trust(&self) -> BaseTrust {
        let base = &self.doubt.base;
        let is_outdated = || match &self.saved {
            Some(saved) => saved.refuted() != base.refuted,
            // Whoever cannot ask does not know of what others found since.
            None => true,
        };
        let is_fine = base.trust == BaseTrust::NoKnownIssue;
        match self.state.is_probe() || is_fine && is_outdated() {
            true => BaseTrust::default(),
            false => base.trust.clone(),
        }
    }
    /// The commits that it was given: the one that an evolution began with, or every one that
    /// a session without learning runs on.
    pub(in crate::compute) fn bases(&self) -> Vec<Pin> {
        if self.is_driven {
            return vec![self.based_on()];
        }
        let runs = self.state.revisions.runs(0).into_iter();
        let mut bases: Vec<Pin> = runs.map(|(_, pin)| pin).collect();
        bases.sort_unstable();
        bases.dedup();
        bases
    }
    /// It was given another base, or opened. While it knows of no refutation this costs
    /// nothing, and [`Self::base_trust`] asks whether there is one by now. No failure here
    /// refuses anything.
    pub(in crate::compute) fn look_at_base(&mut self, store: &Store<'_>) {
        if self.state.is_probe() {
            return;
        }
        if self.saved.is_some() && self.state.sound == Some(NOTHING) && !self.doubt.is_told() {
            self.doubt.base = Looked::nothing_refuted();
            return;
        }
        let looked = self.saved.as_ref().map(|saved| {
            let parents = |pin: &Pin| Ok(Header::load(store, pin)?.parents);
            saved.look_at(&self.bases(), &parents)
        });
        self.doubt.base = looked.unwrap_or_default();
    }
    pub(in crate::compute) fn found_of_base(&mut self, looked: Looked) {
        self.doubt.base = looked;
    }
}
