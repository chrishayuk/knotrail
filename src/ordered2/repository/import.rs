//! Writing dense packs without a segment in memory first.
use super::{
    dense::begin,
    derived::say,
    heads,
    levels::{add_pack, settle},
    meta::may_write,
    notes, seal,
    segments::{packs, Listing},
    Note, Repository,
};
use crate::{
    ordered2::{
        commit::finish,
        dense::{map_of, DenseWriter},
        load::give,
        store::Sink,
        Declared, Derived, Failure, Segment,
    },
    pin, Error, Pin,
};
use std::io::{self, Write};

/// Gives a pack every object once, as soon as it is made.
pub(super) struct Straight<W> {
    writer: DenseWriter<W>,
    /// The first error. A sink cannot return it.
    failed: Option<io::Error>,
    /// Maps that are named and not written.
    without: &'static [Derived],
}
impl<W: Write> Straight<W> {
    pub fn new(writer: DenseWriter<W>) -> Self {
        Self {
            writer,
            failed: None,
            without: &[],
        }
    }
    /// The writer, if nothing failed.
    pub fn finish(self) -> io::Result<DenseWriter<W>> {
        self.failed.map_or(Ok(self.writer), Err)
    }
}
impl<W: Write> Sink for Straight<W> {
    fn put(&mut self, bytes: Vec<u8>) -> Pin {
        let id = pin(&bytes);
        let is_out = |d: &Derived| map_of(&bytes) == Some(d.map());
        if self.without.iter().any(is_out) {
            return id;
        }
        if self.failed.is_none() && !self.writer.has(&id) {
            self.failed = self.writer.put(id, &bytes).err();
        }
        id
    }
    fn has_failed(&self) -> bool {
        self.failed.is_some()
    }
}
/// The objects of a segment, in the order in which they lie there. That is the order in
/// which they were made, so children come first.
pub(super) fn write_segment(segment: &Segment, out: &mut impl Write) -> Result<Pin, Failure> {
    let mut writer = DenseWriter::new(out)?;
    for (id, body) in segment.objects()? {
        writer.put(id, body)?;
    }
    Ok(writer.finish()?.0)
}
impl Repository {
    /// Start a branch with a complete graph in ascending order, written to a dense pack
    /// while the rows arrive. The commit is the one that [`load`](crate::ordered2::load)
    /// makes of the same source and rows, with the same identity.
    ///
    /// No chunk stays in memory for longer than its block needs. What does stay is 24 bytes
    /// for each use, 8 for each occurrence, and up to 80 for each object of the pack, which
    /// are about a sixteenth of the declarations and uses together.
    ///
    /// **Both indexes are left out,** see [`Derived`]. That goes for every graph of this
    /// repository from then on, until [`Self::build_index`] builds them. A repository that
    /// has them already loses none.
    ///
    /// **From then on only a program with the feature `dense` can read this repository,** as
    /// after [`Self::compact_dense`].
    ///
    /// A name that is taken is refused as [`Error::Stale`], before a row is asked for and
    /// again at the end. If a row is an error or wrong, nothing is published and the file
    /// that was begun is removed. If the process ends meanwhile, that file is left, and
    /// [`Self::unreferenced`] lists it.
    pub fn import_dense(
        &mut self,
        branch: &str,
        source: Pin,
        rows: impl IntoIterator<Item = Result<Declared, Error>>,
        notes: &[Note],
    ) -> Result<Pin, Failure> {
        notes::may_say(notes)?;
        self.is_writable()?;
        {
            // Everything that would refuse it at the end anyway.
            let tx = self.db.unchecked_transaction()?;
            seal::check(&tx)?;
            may_write(&tx, &self.files.file)?;
            packs(&tx, &self.files)?;
            if heads::tip(&tx, branch)?.is_some() {
                return Err(Error::Stale.into());
            }
        }
        let (mut made, mut commit) = (vec![], None);
        let pack = self.files.install(&mut made, |out| {
            let mut sink = Straight::new(DenseWriter::new(out)?);
            sink.without = &Derived::ALL;
            let given = give(&mut sink, source, rows)
                .map(|(roots, changes)| finish(&mut sink, &[], &roots, changes));
            let writer = sink.finish()?;
            commit = Some(given?);
            Ok(writer.finish()?.0)
        })?;
        let commit = commit.expect("a pack that is complete has its commit");
        let files = self.files.clone();
        let done = self.transact(|tx| {
            let exact = Listing::check(tx, 0)?;
            begin(tx)?;
            say(tx, &Derived::ALL)?;
            add_pack(tx, &pack)?;
            notes::add(tx, notes)?;
            heads::start(tx, branch, (commit, 1))?;
            settle(tx, &files, exact, &mut made)
        });
        done.inspect_err(|_| self.discard(&made))?;
        Ok(commit)
    }
}
