//! Making a checkpoint, and going on from one.
use super::Session;
use crate::{
    compute::{
        log::{Checkpoint, Content, Note, Receipt, Standing, Stored, StoredAs, Unadmitted},
        operation,
        reach::everything,
        timeline::{Held, Identity, Kept, Placed},
        Codec, ExecutionContract, Operations, Place, Refusal,
    },
    ordered2::{Graph, Maps},
    Error, Id,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

impl<O: Operations> Session<O> {
    /// Make a checkpoint of where this stands, and note it in the log. Save the
    /// log and keep the checkpoint with it.
    ///
    /// It holds the commits since the last checkpoint that counts and that this
    /// session knows to be there, or [all of them](Session::whole_checkpoint) if there is none, every result of the
    /// last tick, and those further back that a use with a delay can read from the
    /// next tick on. Results of these that are in doubt are computed first, as part of this call and its budget.
    /// Nothing else runs, and no entry of the log is read.
    ///
    /// With an [index](crate::compute::Options::index) this asks about every occurrence that reads an
    /// earlier tick, once.
    ///
    /// It names the [methods](Operations::methods) that its results were made under.
    /// Nobody goes on from it under others, and one that was made under others is none
    /// to build on.
    ///
    /// Nobody goes on from it before a [receipt](Session::admit) says that it was
    /// verified.
    ///
    /// Refused as [`Error::Stale`] unless a save of all that the session was told
    /// was handed over, and as [`Error::Unsupported`] in a probe, before the first
    /// tick or while [provenance is skipped](Session::skip_provenance).
    pub fn checkpoint<C>(
        &mut self,
        graph: &Graph<'_>,
        codec: &C,
    ) -> Result<Checkpoint, Refusal<O::Error>>
    where
        C: Codec<Value = O::Value>,
    {
        let before = self.state.notes.standings().last().copied();
        self.checkpoint_behind(graph, codec, before)
    }
    /// The same with the commits of all ticks, so that it needs no other
    /// checkpoint. Make one if an earlier one was lost while this session runs.
    pub fn whole_checkpoint<C>(
        &mut self,
        graph: &Graph<'_>,
        codec: &C,
    ) -> Result<Checkpoint, Refusal<O::Error>>
    where
        C: Codec<Value = O::Value>,
    {
        self.checkpoint_behind(graph, codec, None)
    }
    fn checkpoint_behind<C>(
        &mut self,
        graph: &Graph<'_>,
        codec: &C,
        before: Option<Standing>,
    ) -> Result<Checkpoint, Refusal<O::Error>>
    where
        C: Codec<Value = O::Value>,
    {
        self.start_call();
        self.follow(graph)?;
        let ticks = self.ticks();
        if self.state.is_probe() || ticks == 0 || !self.traces_provenance() {
            return Err(Error::Unsupported.into());
        }
        let notes = &self.state.notes;
        let end = notes.end().filter(|_| notes.unsaved().is_empty());
        let (_, entries, last) = end.ok_or(Error::Stale)?;
        let start = before.map_or(0, |before| before.ticks);
        let content = self.content(graph, codec, start)?;
        let on = (entries - 1, last);
        let checkpoint = Checkpoint::new(on, before.map(|before| before.checkpoint), content);
        let note = Note::Checkpoint {
            checkpoint: Box::new(checkpoint.digest()),
            ticks,
            builds_on: before.map(|before| before.entry),
        };
        let (tip, limit) = (self.revision(), self.options.budget.logical);
        self.state.notes.add(note, tip, limit);
        Ok(checkpoint)
    }
    /// Take what came of verifying a checkpoint into the log. If it found a
    /// difference, the checkpoint is never used. Every result is given up here, also
    /// those of later ticks, and computed again when something needs it. The save of
    /// the entry drops the results in the repository too, for every session.
    ///
    /// The session can have gone on since. If a tick before the checkpoint has
    /// changed meanwhile, this is refused. Returns false, and leaves no entry, if
    /// it says nothing that is not in the log already.
    ///
    /// Others go on from the checkpoint once the entry is saved. If that never
    /// happens, offer the receipt again.
    pub fn admit(&mut self, receipt: &Receipt) -> Result<bool, Unadmitted> {
        if self.state.is_probe() {
            return Err(Unadmitted::Unknown);
        }
        let note = Note::Verified(Box::new(receipt.clone()));
        let (tip, limit) = (self.revision(), self.options.budget.logical);
        if !self.state.notes.admit(receipt)? {
            return Ok(false);
        }
        self.state.notes.add(note, tip, limit);
        if receipt.finding.is_some() {
            self.give_up();
            self.question();
            // They hold in the repository until that is saved.
            self.state.is_lent = false;
        }
        Ok(true)
    }
    /// Every checkpoint of this session, the oldest first.
    pub fn checkpoints(&self) -> &[Standing] {
        &self.state.notes.standings().all
    }
    /// The commits from a tick on and what later ticks can read, computed where it
    /// is in doubt.
    pub(in crate::compute) fn content<C>(
        &mut self,
        graph: &Graph<'_>,
        codec: &C,
        start: u64,
    ) -> Result<Content, Refusal<O::Error>>
    where
        C: Codec<Value = O::Value>,
    {
        self.state.learn_every_reader(graph)?;
        let reach = self.reach(graph)?;
        let in_doubt = reach
            .iter()
            .filter(|place| self.state.stale.contains(**place));
        let in_doubt: BTreeSet<Place> = in_doubt.copied().collect();
        self.evaluate(graph, in_doubt)?;
        let mut results = BTreeMap::new();
        for place in reach {
            let placed = self.state.results.placed(place).ok_or(Error::Missing)?;
            let held = match &placed.kept.held {
                Held::Value { identity, value } => StoredAs::Value {
                    identity: identity.of(&self.ops, value),
                    value: codec.encode(value),
                },
                Held::Pending(waits) => StoredAs::Pending(waits.to_vec()),
            };
            let saved = Stored {
                cause: placed.kept.cause,
                provenance: placed.provenance,
                held,
            };
            results.insert(place, saved);
        }
        let ticks = self.ticks();
        Ok(Content {
            contract: ExecutionContract::of(&self.ops, codec),
            methods: operation::named(&self.ops),
            ticks,
            commits: self.state.revisions.runs(start),
            results,
        })
    }
    /// The last tick, because the next one is compared with it, and what uses with
    /// a delay can read of those before it from then on.
    fn reach(&self, graph: &Graph<'_>) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
        let ticks = self.ticks();
        // Nobody makes one before the first tick. A log that somebody made up can say so.
        let last = ticks.checked_sub(1).ok_or(Error::Missing)?;
        let graphs = self.graphs(graph);
        let mut reach = everything(&self.meter, graphs.at(last)?.graph(), last)?;
        let mut wanted: BTreeMap<u64, BTreeSet<Id>> = BTreeMap::new();
        for id in &self.state.delays.readers {
            let row = graph.row(*id)?;
            self.meter.read(row.uses().len())?;
            for edge in row.uses() {
                for tick in ticks.saturating_sub(self.ops.delay(edge))..last {
                    wanted.entry(tick).or_default().insert(edge.target);
                }
            }
        }
        for (tick, nodes) in wanted {
            let at = graphs.at(tick)?;
            for id in nodes {
                // What was not there yet needs no result to say so.
                if at.has_node(id)? {
                    reach.insert((tick, id));
                }
            }
        }
        Ok(reach)
    }
    /// What is lost before this tick stays lost when this settles.
    pub(in crate::compute) fn goes_on_from(&mut self, ticks: u64) {
        self.went_on_from = ticks;
    }
    /// Take results over as they are, where nothing is known, and say where. None if the codec
    /// cannot read one of them, or reads another value than it was. The latest checkpoint
    /// comes last.
    pub(in crate::compute) fn hold<C>(&mut self, codec: &C, content: &Content) -> Option<Vec<Place>>
    where
        C: Codec<Value = O::Value>,
    {
        self.goes_on_from(content.ticks);
        let mut taken = vec![];
        for (place, saved) in &content.results {
            if !self.state.stale.contains(*place) {
                continue;
            }
            let held = match &saved.held {
                StoredAs::Pending(waits) => Held::Pending(waits.clone().into()),
                StoredAs::Value { identity, value } => {
                    let value = codec.decode(value);
                    let value = value.filter(|value| self.ops.identity(value) == *identity);
                    let value = value?;
                    Held::Value {
                        identity: Identity::known(*identity),
                        value: Arc::new(value),
                    }
                }
            };
            let kept = Kept {
                cause: saved.cause,
                held,
                seen: None,
            };
            let provenance = saved.provenance;
            self.state.unmark(*place);
            self.keep(*place, Some(Placed { kept, provenance }));
            taken.push(*place);
        }
        Some(taken)
    }
}
