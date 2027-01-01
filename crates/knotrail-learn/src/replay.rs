//! Bind a consumer's recorded revision to a native Knotrail graph.
use crate::{check, Failure, Result};
use knotrail::ordered2::{Graph, Store};

/// Open the exact commit named by a canonical lower-case hex identity.
///
/// The consumer supplies a verified store and controls its lifetime. A branch
/// tip, a state digest and an external experiment identity cannot substitute
/// for a commit. This never updates a branch or converts an old store.
pub fn reopen<'a>(store: &'a Store<'a>, revision: &str) -> Result<Graph<'a>> {
    check(
        revision.len() == 64
            && revision
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "invalid revision",
    )?;
    let mut pin = [0; 32];
    for (i, byte) in pin.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&revision[2 * i..2 * i + 2], 16)
            .map_err(|_| Failure::Invalid("invalid revision".into()))?;
    }
    Graph::open(store, pin)
        .map_err(|e| Failure::Invalid(format!("cannot reopen {revision} ({e:?})")))
}
