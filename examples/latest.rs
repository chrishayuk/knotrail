//! Which documents are the latest version? That rests on something absent: no
//! document that replaces them. Remember it for many, at the price of a set.
//!
//! cargo run --example latest
use knotrail::watch::{Rule, Ruled};
use std::collections::BTreeMap;

type Document = u32;
/// One document starts or stops replacing another.
struct Replaces {
    old: Document,
}
/// "Nothing replaces this document."
struct Latest;
impl Rule for Latest {
    type Conclusion = Document;
    type Value = ();
    type Topic = Replaces;
    fn candidates(&self, change: &Replaces) -> impl IntoIterator<Item = Document> {
        [change.old]
    }
}
/// The documents, with what is remembered about them.
struct Library {
    /// The older document of each that replaces one.
    replaces: BTreeMap<Document, Document>,
    latest: Ruled<Latest>,
    searches: usize,
}
impl Library {
    /// Searches all documents, unless the answer is remembered.
    fn is_latest(&mut self, document: Document) -> bool {
        if self.latest.holds(&document) {
            return true;
        }
        self.searches += 1;
        let is_latest = self.replaces.values().all(|old| *old != document);
        if is_latest {
            // What it returns is only for taking this back.
            _ = self.latest.set(document, ());
        }
        is_latest
    }
}
fn main() {
    const DOCUMENTS: Document = 1000;
    let mut library = Library {
        replaces: BTreeMap::new(),
        latest: Ruled::new(Latest),
        searches: 0,
    };
    for _ in 0..2 {
        assert!((1..=DOCUMENTS).all(|document| library.is_latest(document)));
    }
    println!("asked twice about each: searches={}", library.searches);

    // A new document replaces number 7. Nothing about number 7 itself changed.
    let new = DOCUMENTS + 1;
    library.replaces.insert(new, 7);
    let lost = library.latest.changed(&Replaces { old: 7 });
    let affected: Vec<_> = lost.conclusions().collect();
    println!("document {new} replaces 7: no longer latest={affected:?}");
    assert_eq!(affected, [&7]);
    assert!(!library.is_latest(7) && library.is_latest(8));

    // The new document is taken back, and so is what it changed.
    library.replaces.remove(&new);
    library.latest.restore(lost);
    let before = library.searches;
    assert!(library.is_latest(7));
    println!("taken back: more searches={}", library.searches - before);
    assert_eq!(library.searches, before);
}
