//! A small disk of our own, which is gone afterwards.
use super::Scratch;
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

pub struct Disk {
    place: Scratch,
}
impl Disk {
    pub fn new() -> Self {
        Self::of("HFS+")
    }
    /// With this kind of file system.
    pub fn of(kind: &str) -> Self {
        let place = Scratch::new("disk");
        fs::create_dir(place.0.join("disk")).unwrap();
        let image = place.0.join("image.dmg");
        hdiutil(
            &["create", "-size", "6m", "-fs", kind, "-volname", "knotrail"],
            &image,
        );
        let disk = Self { place };
        let at = disk.path();
        let at = at.to_str().unwrap();
        hdiutil(&["attach", "-nobrowse", "-mountpoint", at], &image);
        disk
    }
    pub fn path(&self) -> PathBuf {
        self.place.0.join("disk")
    }
    /// Fill it up to so many bytes, until the filler is removed.
    pub fn fill(&self, room: u64) -> PathBuf {
        let filler = self.path().join("filler");
        let mut out = fs::File::create(&filler).unwrap();
        let full = io::copy(&mut io::repeat(7), &mut out).unwrap_err();
        assert_eq!(full.kind(), io::ErrorKind::StorageFull);
        let len = out.metadata().unwrap().len();
        out.set_len(len - room).unwrap();
        filler
    }
}
impl Drop for Disk {
    fn drop(&mut self) {
        hdiutil(&["detach", "-force"], &self.path());
    }
}
fn hdiutil(arguments: &[&str], path: &Path) {
    // The system can be busy with the disk for a moment.
    for _ in 0..5 {
        let mut command = Command::new("hdiutil");
        let out = command.args(arguments).arg(path).output().unwrap();
        if out.status.success() {
            return;
        }
        eprintln!("{out:?}");
        thread::sleep(Duration::from_secs(1));
    }
    // Inside of a drop a second panic would hide the first.
    assert!(thread::panicking(), "{arguments:?}");
}
