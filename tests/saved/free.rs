//! The list of free pages of a file of SQLite, to damage it.
pub const PAGE: usize = 4096;
/// Where the file names the first page of its free list.
const FREE: usize = 32;

pub fn number(bytes: &[u8], at: usize) -> usize {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}
/// Where each entry of the free list stands in the file.
pub fn free(bytes: &[u8]) -> Vec<usize> {
    let (mut trunk, mut all) = (number(bytes, FREE), vec![]);
    while trunk != 0 {
        let at = (trunk - 1) * PAGE;
        all.extend((0..number(bytes, at + 4)).map(|i| at + 8 + 4 * i));
        trunk = number(bytes, at);
    }
    all
}
