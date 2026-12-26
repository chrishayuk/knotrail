//! Identities that stay the same from one import to the next.
use knotrail::snapshot::{pin, Id};

/// Set in every identity that is not a declared operation number.
const DERIVED: Id = 1 << 63;
/// Uses of an operation keep their slot number in the low half.
const OWNER_SHIFT: u32 = 32;
/// Set in uses of tensors, so that a new operand does not rename them.
const TENSOR_USE: Id = 1 << 31;

/// The occurrence that says where the graph came from.
pub const SOURCE: Id = DERIVED;
/// The occurrence that holds the numerical contract. Absent in a catalogue.
pub const PROGRAM: Id = DERIVED | 1;

mod kind {
    pub const SEGMENT: &str = "segment";
    pub const TENSOR: &str = "tensor";
}
/// Names a thing by what the source calls it. Lengths keep parts apart.
fn derived(kind: &str, parts: &[&str]) -> Id {
    let mut bytes = kind.as_bytes().to_vec();
    for part in parts {
        bytes.extend((part.len() as u64).to_le_bytes());
        bytes.extend(part.as_bytes());
    }
    let [a, b, c, d, e, f, g, h, ..] = pin(&bytes);
    DERIVED | u64::from_le_bytes([a, b, c, d, e, f, g, h])
}
/// Identity of a segment by name.
pub fn segment_id(name: &str) -> Id {
    derived(kind::SEGMENT, &[name])
}
/// Identity of a tensor by the names of its segment and itself. It does not
/// cover the contents. Those are part of the segment.
pub fn tensor_id(segment: &str, name: &str) -> Id {
    derived(kind::TENSOR, &[segment, name])
}
/// Slot numbers start at zero and identities at one.
pub(crate) fn operand_use(owner: u32, slot: u32) -> Id {
    Id::from(owner) << OWNER_SHIFT | (Id::from(slot) + 1)
}
pub(crate) fn tensor_use(owner: u32, slot: u32) -> Id {
    operand_use(owner, slot) | TENSOR_USE
}
/// A greater operation number would mark its uses as derived identities.
pub(crate) const MAX_OPERATION: u32 = (1 << 31) - 1;
/// More uses than this would run into those of tensors.
pub(crate) const MAX_USES: usize = TENSOR_USE as usize - 1;
