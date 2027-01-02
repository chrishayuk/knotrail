//! Instructions of this process so far, which other work on the machine changes little.

#[cfg(target_os = "macos")]
pub fn so_far() -> Option<u64> {
    // SAFETY: the call fills in a plain structure of the version that it is told.
    unsafe {
        let mut usage: libc::rusage_info_v4 = std::mem::zeroed();
        let into = (&raw mut usage).cast::<libc::rusage_info_t>();
        let failed = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, into);
        (failed == 0).then_some(usage.ri_instructions)
    }
}
/// Bytes of memory that the system charges to this process, now and at most so far, and
/// bytes that it wrote to disk.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
pub fn footprint() -> Option<[u64; 3]> {
    // SAFETY: as above.
    unsafe {
        let mut usage: libc::rusage_info_v4 = std::mem::zeroed();
        let into = (&raw mut usage).cast::<libc::rusage_info_t>();
        let failed = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, into);
        let most = usage.ri_lifetime_max_phys_footprint;
        (failed == 0).then_some([usage.ri_phys_footprint, most, usage.ri_diskio_byteswritten])
    }
}
#[cfg(not(target_os = "macos"))]
#[allow(dead_code)]
pub fn footprint() -> Option<[u64; 3]> {
    None
}
/// Nobody counts them here without further rights.
#[cfg(not(target_os = "macos"))]
pub fn so_far() -> Option<u64> {
    None
}
