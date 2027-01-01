//! Writing dense packs without a segment in memory first.
use super::{
    dense::begin,
    derived::{left_out, say},
    heads,
    levels::{add_pack, settle},
    meta::may_write,
    notes, seal,
    segments::{packs, Listing},
    Note, Pack, Repository,
};
use crate::{
    ordered2::{
        assemble::Assembler,
        commit::finish,
        dense::DenseWriter,
        load::{feed, import, pieces, Piece},
        spill::Spill,
        store::{Digests, Sink},
        Declared, Derived, Failure, Segment,
    },
    pin, Error, Pin,
};
use std::io::{self, Write};

/// What [`Repository::sort_within`] is at the beginning.
pub(super) const SORTS_WITHIN: usize = 64 << 20;

/// Gives a pack every object once, as soon as it is made.
pub(super) struct Straight<W> {
    writer: DenseWriter<W>,
    /// The first error. A sink cannot return it.
    failed: Option<io::Error>,
}
impl<W: Write> Straight<W> {
    pub fn new(writer: DenseWriter<W>) -> Self {
        Self {
            writer,
            failed: None,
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
    write_objects(segment.objects()?, out)
}
/// The same for some of them.
pub(super) fn write_objects<'a>(
    objects: impl Iterator<Item = (Pin, &'a [u8])>,
    out: &mut impl Write,
) -> Result<Pin, Failure> {
    let mut writer = DenseWriter::new(out)?;
    for (id, body) in objects {
        writer.put(id, body)?;
    }
    Ok(writer.finish()?.0)
}
impl Repository {
    /// Limit the memory in which [`Self::import_dense`] and [`Self::build_index`] sort the
    /// uses of a whole graph, in bytes. It is 64 MiB at first, and 256 KiB at least.
    ///
    /// A graph with more uses, at 24 bytes each, is sorted in a file beside the database that
    /// has no name and goes with the process. It takes 40 bytes for each use and 8 for each
    /// occurrence. The result is the same with every limit.
    ///
    /// **This is not a limit on all that they take.** The merge holds 256 KiB for each part
    /// that was sorted by itself, and the directory of the new pack stays in memory. So a very
    /// small limit makes many parts and can take more memory than a larger one. Below a few
    /// MiB it does.
    pub fn sort_within(&mut self, bytes: usize) {
        self.sorts_within = bytes;
    }
    /// Start a branch with a complete graph in ascending order, written to a dense pack
    /// while the rows arrive. The commit is the one that [`load`](crate::ordered2::load)
    /// makes of the same source and rows, with the same identity.
    ///
    /// No chunk stays in memory for longer than its block needs, and the uses are sorted
    /// within [a limit](Self::sort_within). What does stay is a row while it is written, which
    /// [`Self::import_dense_pieces`] avoids, and about 40 bytes for each object of the pack.
    /// There are about a sixteenth as many of those as declarations and uses together. So the
    /// memory still grows with the graph, slowly.
    ///
    /// **Both indexes are left out,** see [`Derived`]. That goes for every graph of this
    /// repository from then on, until [`Self::build_index`] builds them. A repository that
    /// has them already loses none. [`Self::import_dense_pieces`] can write them at once.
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
        self.import_dense_pieces(branch, source, pieces(rows), &[], notes)
    }
    /// As [`Self::import_dense`], with every occurrence and every use given by itself: an
    /// occurrence, then its uses in order, then the next occurrence. So a row with millions of
    /// uses is never in memory as a whole. The commit is the same, and so is the pack of the
    /// graph.
    ///
    /// `with` names the indexes to write as well, each to a pack of its own, as
    /// [`Self::build_index`] would do afterwards with another walk through the graph. One
    /// that this repository leaves out already stays out, since older graphs lack it.
    ///
    /// A use that comes before any occurrence is [`Error::Invalid`].
    pub fn import_dense_pieces(
        &mut self,
        branch: &str,
        source: Pin,
        pieces: impl IntoIterator<Item = Result<Piece, Error>>,
        with: &[Derived],
        notes: &[Note],
    ) -> Result<Pin, Failure> {
        notes::may_say(notes)?;
        self.is_writable()?;
        let with: Vec<Derived> = {
            // Everything that would refuse it at the end anyway.
            let tx = self.db.unchecked_transaction()?;
            seal::check(&tx)?;
            may_write(&tx, &self.files.file)?;
            packs(&tx, &self.files)?;
            if heads::tip(&tx, branch)?.is_some() {
                return Err(Error::Stale.into());
            }
            let out = left_out(&tx)?;
            let is_wanted = |d: &Derived| with.contains(d) && !out.contains(d);
            Derived::ALL.into_iter().filter(is_wanted).collect()
        };
        let mut made = vec![];
        let done = self.write_graph(&mut made, source, pieces, &with);
        let done = done.and_then(|(packs, commit)| {
            let files = self.files.clone();
            self.transact(|tx| {
                let exact = Listing::check(tx, 0)?;
                begin(tx)?;
                let before = left_out(tx)?;
                let is_out = |d: &Derived| before.contains(d) || !with.contains(d);
                let out: Vec<_> = Derived::ALL.into_iter().filter(is_out).collect();
                say(tx, &out)?;
                for pack in &packs {
                    add_pack(tx, pack)?;
                }
                notes::add(tx, notes)?;
                heads::start(tx, branch, (commit, 1))?;
                settle(tx, &files, exact, &mut made)
            })?;
            Ok(commit)
        });
        done.inspect_err(|_| {
            if !made.is_empty() {
                self.discard(&made);
            }
        })
    }
    /// Write a graph, and each of these indexes, to packs that nothing names yet. Returns
    /// them with the commit.
    fn write_graph(
        &self,
        made: &mut Vec<Pack>,
        source: Pin,
        pieces: impl IntoIterator<Item = Result<Piece, Error>>,
        with: &[Derived],
    ) -> Result<(Vec<Pack>, Pin), Failure> {
        let (mut commit, mut indexes) = (None, vec![]);
        let mut apart = vec![];
        let mut spill = Spill::new(self.sorts_within, || self.files.nameless());
        let graph = self.files.install(made, |out| {
            let mut sink = Straight::new(DenseWriter::new(out)?);
            // What went wrong with the pack of an index. Building a graph cannot return it.
            let mut failed = None;
            let mut graph = Assembler::within(&mut spill);
            let fed = feed(&mut graph, &mut sink, pieces);
            let roots = fed.and_then(|()| {
                graph.finish_apart(&mut sink, |derived, uses| {
                    if !with.contains(&derived) {
                        // Only its root is needed.
                        return uses.build(derived, &mut Digests);
                    }
                    let mut root = Err(Error::Incomplete);
                    let pack = self.files.install(&mut apart, |out| {
                        let mut sink = Straight::new(DenseWriter::new(out)?);
                        root = uses.build(derived, &mut sink);
                        let writer = sink.finish()?;
                        root?;
                        Ok(writer.finish()?.0)
                    });
                    match pack {
                        Ok(pack) => indexes.push(pack),
                        Err(Failure::Graph(e)) => return Err(e),
                        Err(e) => {
                            failed = Some(e);
                            return Err(Error::Incomplete);
                        }
                    }
                    root
                })
            });
            let given = roots.map(|roots| finish(&mut sink, &[], &roots, import(source)));
            let writer = sink.finish()?;
            failed.map_or(Ok(()), Err)?;
            spill.finish()?;
            commit = Some(given?);
            Ok(writer.finish()?.0)
        });
        // Those of the indexes have their names already, whatever came after them.
        made.extend(apart);
        let mut packs = vec![graph?];
        packs.extend(indexes);
        Ok((
            packs,
            commit.expect("a pack that is complete has its commit"),
        ))
    }
}
