//! Disposable bounded-cache identifier index for the research importer only.
//! The output is a standard Core segment. All scratch rows vanish at close.
use super::{
    edge::Outgoing,
    record::Record,
    schema::{edge_key, use_key, Map, Roots},
    store::Sink,
    tree::{Key, MapBuilder},
};
use crate::{Error, Id};
use rusqlite::Connection;
pub(crate) struct Spill {
    nodes: MapBuilder,
    forward: MapBuilder,
    db: Connection,
}
fn number(x: Id) -> i64 {
    (x ^ (1 << 63)) as i64
}
fn id(x: i64) -> Id {
    (x as Id) ^ (1 << 63)
}
fn db<T>(r: rusqlite::Result<T>) -> Result<T, Error> {
    r.map_err(|_| Error::Invalid)
}
impl Spill {
    pub fn new() -> Result<Self, Error> {
        let c = db(Connection::open(""))?;
        db(c.execute_batch(
            "PRAGMA cache_size=-2048; PRAGMA temp_store=FILE; PRAGMA mmap_size=0;
 CREATE TABLE nodes(id INTEGER PRIMARY KEY);
 CREATE TABLE uses(edge INTEGER PRIMARY KEY, owner INTEGER NOT NULL, target INTEGER NOT NULL);
 CREATE INDEX reverse ON uses(target,owner,edge);
 BEGIN;",
        ))?;
        Ok(Self {
            nodes: MapBuilder::new(Map::Nodes.shape()),
            forward: MapBuilder::new(Map::Forward.shape()),
            db: c,
        })
    }
    pub fn node(&mut self, sink: &mut impl Sink, key: Key, value: &[u8]) -> Result<(), Error> {
        Record::decode(value)?;
        db(db(self.db.prepare_cached("INSERT INTO nodes VALUES(?)"))?.execute([number(key[0])]))?;
        self.nodes.push(sink, key, value)
    }
    pub fn edge(&mut self, sink: &mut impl Sink, key: Key, value: &[u8]) -> Result<(), Error> {
        let u = Outgoing::decode(key, value)?;
        db(
            db(self.db.prepare_cached("INSERT INTO uses VALUES(?,?,?)"))?.execute([
                number(u.id),
                number(u.owner),
                number(u.target),
            ]),
        )?;
        self.forward.push(sink, key, value)
    }
    pub fn finish(self, sink: &mut impl Sink) -> Result<Roots, Error> {
        // The importer permits one row immediately following its own declaration.
        let missing:bool=db(self.db.query_row("SELECT EXISTS(SELECT 1 FROM uses u LEFT JOIN nodes n ON n.id=u.target WHERE n.id IS NULL)",[],|r|r.get(0)))?;
        if missing {
            return Err(Error::Invalid);
        }
        let mut rev = MapBuilder::new(Map::Reverse.shape());
        let mut edges = MapBuilder::new(Map::Edges.shape());
        for reverse in [true, false] {
            let mut st = db(self.db.prepare(if reverse {
                "SELECT target,owner,edge FROM uses INDEXED BY reverse ORDER BY target,owner,edge"
            } else {
                "SELECT target,owner,edge FROM uses ORDER BY edge"
            }))?;
            let mut rows = db(st.query([]))?;
            while let Some(r) = db(rows.next())? {
                let owner = id(db(r.get(1))?);
                let edge = id(db(r.get(2))?);
                if reverse {
                    rev.push(sink, use_key(id(db(r.get(0))?), owner, edge), &[])?
                } else {
                    edges.push(sink, edge_key(edge), &owner.to_le_bytes())?
                }
            }
        }
        let pages: i64 = db(self.db.query_row("PRAGMA page_count", [], |r| r.get(0)))?;
        let size: i64 = db(self.db.query_row("PRAGMA page_size", [], |r| r.get(0)))?;
        eprintln!("scratch_bytes {}", pages * size);
        let reverse = rev.finish(sink)?;
        let edges = edges.finish(sink)?;
        let nodes = self.nodes.finish(sink)?;
        let forward = self.forward.finish(sink)?;
        Roots::try_from_fn(|map| {
            Ok(match map {
                Map::Nodes => nodes,
                Map::Forward => forward,
                Map::Reverse => reverse,
                Map::Edges => edges,
            })
        })
    }
}
