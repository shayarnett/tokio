//! Thread-local cache for task cell memory.
//!
//! When a task is deallocated, instead of immediately returning memory to the
//! global allocator, we cache it in a thread-local free list. When a new task
//! of the same size is spawned, we try to reuse cached memory first.
//!
//! This avoids the overhead of repeated global allocator calls for the common
//! pattern of spawning many tasks of the same type.

use std::alloc::Layout;
use std::cell::UnsafeCell;
use std::ptr::NonNull;

/// Maximum number of cached cell pointers per size class.
/// Trades ~2MB per size class per thread for near-zero allocation spawning.
/// For production use, consider tuning this based on expected task concurrency.
const MAX_CACHED_PER_SIZE: usize = 16384;

/// Maximum number of distinct size classes to track.
const MAX_SIZE_CLASSES: usize = 8;

struct SizeClass {
    layout: Layout,
    ptrs: Vec<NonNull<u8>>,
}

struct CellCache {
    /// Fast path: most recently used size class index. Avoids linear search
    /// when spawning the same type of task repeatedly (common case).
    mru_index: usize,
    mru_size: usize,
    mru_align: usize,
    classes: Vec<SizeClass>,
}

impl CellCache {
    const fn new() -> Self {
        CellCache {
            mru_index: 0,
            mru_size: 0,
            mru_align: 0,
            classes: Vec::new(),
        }
    }

    #[inline(always)]
    fn alloc(&mut self, layout: Layout) -> Option<NonNull<u8>> {
        let size = layout.size();
        let align = layout.align();

        // Fast path: check MRU size class first
        if size == self.mru_size && align == self.mru_align {
            return self.classes[self.mru_index].ptrs.pop();
        }

        // Slow path: linear search
        for (i, class) in self.classes.iter_mut().enumerate() {
            if class.layout.size() == size && class.layout.align() == align {
                self.mru_index = i;
                self.mru_size = size;
                self.mru_align = align;
                return class.ptrs.pop();
            }
        }
        None
    }

    #[inline(always)]
    fn dealloc(&mut self, layout: Layout, ptr: NonNull<u8>) -> bool {
        let size = layout.size();
        let align = layout.align();

        // Fast path: check MRU size class first
        if size == self.mru_size && align == self.mru_align {
            let class = &mut self.classes[self.mru_index];
            if class.ptrs.len() < MAX_CACHED_PER_SIZE {
                class.ptrs.push(ptr);
                return true;
            }
            return false;
        }

        // Slow path: search for matching class
        for (i, class) in self.classes.iter_mut().enumerate() {
            if class.layout.size() == size && class.layout.align() == align {
                self.mru_index = i;
                self.mru_size = size;
                self.mru_align = align;
                if class.ptrs.len() < MAX_CACHED_PER_SIZE {
                    class.ptrs.push(ptr);
                    return true;
                }
                return false;
            }
        }

        // New size class
        if self.classes.len() < MAX_SIZE_CLASSES {
            let i = self.classes.len();
            self.classes.push(SizeClass {
                layout,
                ptrs: vec![ptr],
            });
            self.mru_index = i;
            self.mru_size = size;
            self.mru_align = align;
            return true;
        }

        false
    }
}

impl Drop for CellCache {
    fn drop(&mut self) {
        for class in &mut self.classes {
            for ptr in class.ptrs.drain(..) {
                unsafe {
                    std::alloc::dealloc(ptr.as_ptr(), class.layout);
                }
            }
        }
    }
}

thread_local! {
    static CACHE: UnsafeCell<CellCache> = const { UnsafeCell::new(CellCache::new()) };
}

/// Try to allocate from the thread-local cache. Returns `None` if no cached
/// block of the right size/align is available.
#[inline]
pub(super) fn try_alloc(layout: Layout) -> Option<NonNull<u8>> {
    CACHE.with(|cache| {
        // Safety: Thread-local access is single-threaded. The cache methods
        // don't call back into try_alloc/try_dealloc, so no reentrancy.
        let cache = unsafe { &mut *cache.get() };
        cache.alloc(layout)
    })
}

/// Try to return a block to the thread-local cache. Returns `false` if the
/// cache is full or unavailable (e.g., during thread shutdown).
#[inline]
pub(super) fn try_dealloc(layout: Layout, ptr: NonNull<u8>) -> bool {
    CACHE.with(|cache| {
        // Safety: Same as above — single-threaded, no reentrancy.
        let cache = unsafe { &mut *cache.get() };
        cache.dealloc(layout, ptr)
    })
}
