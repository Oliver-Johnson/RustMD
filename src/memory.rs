//! Giving freed memory back to the system.

/// Hands memory that has been freed back to the system. glibc keeps freed memory for reuse,
/// so after a big one-off job (decoding a large image, or the code colourer's language
/// definitions, ~50 MB for TypeScript) RustMD's memory use would otherwise stay at its peak.
pub fn return_freed() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only releases free memory; it takes no pointers.
    unsafe {
        libc::malloc_trim(0);
    }
}
