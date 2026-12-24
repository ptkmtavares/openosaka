//! The setting of the C allocator the game makes before it has threads.

/// Caps glibc's malloc arenas at two. A thread that allocates otherwise may take an arena of its own, and what it frees
/// stays resident for it: with the world's clips decoded on several threads, the cap keeps 5 to 7 MiB out of the
/// resident set. Steps and frames allocate little, so threads rarely wait on each other. Other C libraries are left as
/// they are.
///
/// # Safety
///
/// The process must have no other thread: glibc documents `mallopt` as unsafe to call beside allocations.
pub unsafe fn limit_allocator_arenas() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        use std::ffi::c_int;

        /// `M_ARENA_MAX` of glibc's `<malloc.h>`.
        const M_ARENA_MAX: c_int = -8;
        /// One arena is smaller still, but makes the threads that decode clips at startup wait on each other.
        const ARENAS: c_int = 2;

        unsafe extern "C" {
            fn mallopt(param: c_int, value: c_int) -> c_int;
        }
        // SAFETY: the caller has no other thread, and `mallopt` only changes an allocator setting.
        unsafe { mallopt(M_ARENA_MAX, ARENAS) };
    }
}
