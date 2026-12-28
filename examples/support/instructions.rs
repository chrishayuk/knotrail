//! Instructions that this process has retired. A busy machine changes them far
//! less than it changes times.

/// None where the system does not tell.
pub fn retired() -> Option<u64> {
    #[cfg(target_os = "macos")]
    // SAFETY: the structure is plain numbers, and the call fills the version of
    // it that is asked for.
    unsafe {
        let mut usage: libc::rusage_info_v4 = std::mem::zeroed();
        let to = (&raw mut usage).cast();
        let failed = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, to);
        (failed == 0).then_some(usage.ri_instructions)
    }
    #[cfg(not(target_os = "macos"))]
    None
}
