//! Segment files: a length, a JSON header and tensors without gaps.
use crate::{
    refusal::{agree, known, Refusal},
    schema::{Digest, Header, Representation, Tensor},
};
use sha2::{Digest as _, Sha256};
use std::{
    fs::{self, File, Metadata},
    io::Read,
    path::{Component, Path, PathBuf},
};

/// Metadata larger than this is refused before it is read.
pub const MAX_METADATA: u64 = 16 << 20;
const HEADER_SCHEMA: u32 = 1;
const DIRECTORY: &str = "segments/";
/// Bytes read at once while checking digests.
const CHUNK: usize = 1 << 20;

/// A segment whose header agrees with the index.
pub struct Checked {
    /// Bytes of the whole file.
    pub len: u64,
    /// Offsets count from the start of the file.
    pub tensors: Vec<Tensor>,
}
fn open(path: &Path) -> Result<(File, u64), Refusal> {
    let failed = |e| Refusal::File(path.into(), e);
    let is_file =
        |meta: Metadata| agree(meta.is_file(), format!("{} is not a file", path.display()));
    // Before opening as well, which would wait for the other end of a pipe.
    is_file(fs::metadata(path).map_err(failed)?)?;
    let file = File::open(path).map_err(failed)?;
    let meta = file.metadata().map_err(failed)?;
    is_file(meta.clone())?;
    Ok((file, meta.len()))
}
/// Read a small file whole.
pub fn metadata(path: &Path) -> Result<Vec<u8>, Refusal> {
    let mut bytes = vec![];
    let file = open(path)?.0.take(MAX_METADATA + 1);
    let mut file = file;
    let read = file.read_to_end(&mut bytes);
    read.map_err(|e| Refusal::File(path.into(), e))?;
    match bytes.len() as u64 > MAX_METADATA {
        true => Err(Refusal::TooLarge(path.into())),
        false => Ok(bytes),
    }
}
/// Files are named directly inside a container. A name must not lead out of it.
pub fn inside(root: &Path, name: &str) -> Result<PathBuf, Refusal> {
    // A colon names a drive or another stream of a file on Windows.
    let is_plain = !name.starts_with('.') && !name.contains(['/', '\\', '\0', ':']);
    let mut parts = Path::new(name).components();
    let is_one = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    );
    known(is_plain && is_one, format!("file name {name:?}"))?;
    Ok(root.join(name))
}
pub fn path(root: &Path, stored: &Representation) -> Result<PathBuf, Refusal> {
    let name = stored.segment.strip_prefix(DIRECTORY);
    let unknown = || Refusal::Unsupported(format!("segment location {:?}", stored.segment));
    inside(&root.join(DIRECTORY), name.ok_or_else(unknown)?)
}
/// Read the header and check everything that does not need the payload.
pub fn check(root: &Path, key: &str, stored: &Representation) -> Result<Checked, Refusal> {
    let path = path(root, stored)?;
    let failed = |e| Refusal::File(path.clone(), e);
    let (mut file, len) = open(&path)?;
    let mut size = [0; size_of::<u64>()];
    file.read_exact(&mut size).map_err(failed)?;
    let header_len = u64::from_le_bytes(size);
    if header_len > MAX_METADATA {
        return Err(Refusal::TooLarge(path));
    }
    let start = size.len() as u64 + header_len;
    let is_whole = stored.payload_bytes.checked_add(start) == Some(len);
    agree(is_whole, format!("length of segment {key}"))?;
    let mut header = vec![0; header_len as usize];
    file.read_exact(&mut header).map_err(failed)?;
    let header: Header =
        serde_json::from_slice(&header).map_err(|e| Refusal::Json(path.clone(), e))?;
    known(header.schema == HEADER_SCHEMA, "segment header schema")?;
    agree(
        header.representation == key,
        format!("name of segment {key}"),
    )?;
    let count = header.tensors.len() as u64;
    agree(
        count == stored.tensor_count,
        format!("tensor count of {key}"),
    )?;
    let mut tensors = header.tensors;
    let mut end = 0;
    for tensor in &mut tensors {
        let is_next = tensor.offset == end && tensor.len > 0;
        let next = tensor.offset.checked_add(tensor.len);
        let next = next.filter(|next| is_next && *next <= stored.payload_bytes);
        let gap = || Refusal::Inconsistent(format!("extent of tensor {}", tensor.name));
        end = next.ok_or_else(gap)?;
        let is_solid = tensor.shape.iter().all(|n| *n > 0);
        agree(is_solid, format!("shape of tensor {}", tensor.name))?;
        tensor.offset += start;
    }
    agree(
        end == stored.payload_bytes,
        format!("bytes left over in {key}"),
    )?;
    Ok(Checked { len, tensors })
}
/// Hash all bytes, and separately those after the header.
pub fn verify(root: &Path, stored: &Representation) -> Result<(), Refusal> {
    let path = path(root, stored)?;
    let failed = |e| Refusal::File(path.clone(), e);
    let (mut file, len) = open(&path)?;
    let start = len.checked_sub(stored.payload_bytes);
    let start = start.ok_or_else(|| Refusal::Digest(path.clone()))?;
    let (mut whole, mut payload) = (Sha256::new(), Sha256::new());
    let mut head = file.by_ref().take(start);
    each_chunk(&mut head, |bytes| whole.update(bytes)).map_err(failed)?;
    each_chunk(&mut file, |bytes| {
        whole.update(bytes);
        payload.update(bytes);
    })
    .map_err(failed)?;
    let whole = Digest(whole.finalize().into());
    let payload = Digest(payload.finalize().into());
    match whole == stored.segment_sha256 && payload == stored.payload_sha256 {
        true => Ok(()),
        false => Err(Refusal::Digest(path)),
    }
}
fn each_chunk(from: &mut impl Read, mut each: impl FnMut(&[u8])) -> std::io::Result<()> {
    let mut chunk = vec![0; CHUNK];
    loop {
        match from.read(&mut chunk)? {
            0 => return Ok(()),
            n => each(&chunk[..n]),
        }
    }
}
