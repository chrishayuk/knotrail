//! Labels, roles and property names of an imported graph.

/// Node labels.
pub mod label {
    /// Where the graph came from.
    pub const SOURCE: &str = "Source";
    /// One immutable stretch of bytes outside the graph.
    pub const SEGMENT: &str = "Segment";
    /// A typed range of a segment.
    pub const TENSOR: &str = "Tensor";
    /// The declared computation and its numerical contract.
    pub const PROGRAM: &str = "Program";
    /// One declared operation.
    pub const OPERATION: &str = "Operation";
}
/// Edge roles. Each owner depends on its targets.
pub mod role {
    /// Operation to an operand, in declared order, repeats included.
    pub const DEPENDS_ON: &str = "DEPENDS_ON";
    /// Operation to a tensor.
    pub const USES: &str = "USES";
    /// Tensor to the segment that holds it.
    pub const STORED_IN: &str = "STORED_IN";
    /// Program to its final operation.
    pub const OUTPUT: &str = "OUTPUT";
    /// Source to each segment and to the program.
    pub const DECLARES: &str = "DECLARES";
}
/// Properties this crate writes. Others come from the format.
pub mod property {
    /// Name of a segment or tensor in the source.
    pub const NAME: &str = "name";
    /// Segment location relative to the source.
    pub const PATH: &str = "path";
    /// Digest and length of a whole segment.
    pub const BYTES: &str = "bytes";
    /// Element type of a tensor, as the format names it.
    pub const ELEMENT: &str = "element";
    /// Tensor extents as little-endian 64-bit words. See [`crate::uints`].
    pub const SHAPE: &str = "shape";
    /// First byte of a tensor, counted from the start of its segment.
    pub const OFFSET: &str = "offset";
    /// Bytes of a tensor.
    pub const LENGTH: &str = "length";
    /// Name of the external format.
    pub const FORMAT: &str = "format";
    /// How numbers must be computed.
    pub const CONTRACT: &str = "contract";
    /// On a use of a tensor, the attribute that named it.
    pub const ATTRIBUTE: &str = "attribute";
}
