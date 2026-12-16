//! Giving freed memory back to the system.

/// Hands memory that has been freed back to the system. After a big one-off job (decoding a
/// large image, or the code colourer's language definitions, ~50 MB for TypeScript) RustMD's
/// memory use would otherwise stay at its peak, because the allocator keeps freed memory for
/// reuse. Called after each image is decoded and when the colourer is unloaded.
pub fn return_freed() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only releases free memory; it takes no pointers.
    unsafe {
        libc::malloc_trim(0);
    }
    // Takes about 0.3 ms after an image and 5 ms after unloading the colourer, and then holds
    // 9 MB less after a page of code, 30 MB less after a page of 120 pictures.
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
        // SAFETY: Rust's allocator on Windows uses the process heap. HeapCompact joins its free
        // blocks and gives back the pages of the large ones; it doesn't touch memory in use.
        unsafe {
            HeapCompact(GetProcessHeap(), 0);
        }
    }
}
