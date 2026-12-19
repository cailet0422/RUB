//! The system allocator can retain pages after Servo has finished destroying
//! a document. Batch requests after tab closes, discards and large transient
//! allocations. Never trim on the paint or network hot paths.
use std::cell::Cell;
use std::time::{Duration, Instant};

thread_local! {
    static PENDING: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub(crate) fn initialize() {
    // glibc creates arenas for contending threads, up to eight per CPU on
    // 64-bit Linux. A tab-heavy workload leaves many nearly empty arenas.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
        let arenas = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(4, 8)) as i32;
        // SAFETY: called once, before the app creates its worker pools.
        unsafe { libc::mallopt(libc::M_ARENA_MAX, arenas); }
    }
    // A large transient HTTP body can raise glibc's adaptive mmap threshold
    // for the life of the browser. Use independent mappings for large buffers
    // so closing a media stream or evicting a cache entry returns its pages.
    // Respect explicit allocator configuration from the user or distribution.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if std::env::var_os("MALLOC_MMAP_THRESHOLD_").is_none() &&
        std::env::var_os("MALLOC_TRIM_THRESHOLD_").is_none() &&
        !std::env::var("GLIBC_TUNABLES").is_ok_and(|s| s.contains("glibc.malloc.")) {
        // SAFETY: glibc accepts this size in bytes, set before worker creation.
        unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, 512 * 1024); }
    }
}

pub(crate) fn request() { PENDING.set(Some(Instant::now())); }

pub(crate) fn tick() {
    let Some(dropped) = PENDING.get() else { return };
    if dropped.elapsed() < Duration::from_millis(700) { return }
    PENDING.set(None);
    // SAFETY: glibc manages the heap lock. No live allocation is released.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe { libc::malloc_trim(0); }
    #[cfg(windows)]
    {
        use windows::Win32::System::Memory::{GetProcessHeap, HeapOptimizeResources, HeapSetInformation};
        use windows::Win32::System::SystemServices::{
            HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
        };
        let info = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
            Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, Flags: 0,
        };
        // SAFETY: the process heap remains valid throughout this call.
        // This returns unused heap blocks, leaving the working set intact.
        unsafe {
            if let Ok(heap) = GetProcessHeap() {
                let _ = HeapSetInformation(Some(heap), HeapOptimizeResources,
                    Some(std::ptr::from_ref(&info).cast()), std::mem::size_of_val(&info));
            }
        }
    }
}
