//! Thread-local cache for task cell memory.
//!
//! When a task is deallocated, instead of immediately returning memory to the
//! global allocator, we cache it in a thread-local free list. When a new task
//! of the same size is spawned, we try to reuse cached memory first.
//!
//! This avoids the overhead of repeated global allocator calls for the common
//! pattern of spawning many tasks of the same type.

use std::alloc::Layout;
use std::cell::RefCell;
use std::ptr::NonNull;

/// Maximum number of cached cell pointers per size class.
const MAX_CACHED_PER_SIZE: usize = 16384;

/// Maximum number of distinct size classes to track.
const MAX_SIZE_CLASSES: usize = 8;

struct SizeClass {
    layout: Layout,
    ptrs: Vec<NonNull<u8>>,
}

struct CellCache {
    classes: Vec<SizeClass>,
}

impl CellCache {
    fn new() -> Self {
        CellCache {
            classes: Vec::new(),
        }
    }

    fn find_class(&mut self, layout: Layout) -> Option<&mut SizeClass> {
        self.classes
            .iter_mut()
            .find(|c| c.layout.size() == layout.size() && c.layout.align() == layout.align())
    }

    fn alloc(&mut self, layout: Layout) -> Option<NonNull<u8>> {
        self.find_class(layout).and_then(|class| class.ptrs.pop())
    }

    fn dealloc(&mut self, layout: Layout, ptr: NonNull<u8>) -> bool {
        if let Some(class) = self.find_class(layout) {
            if class.ptrs.len() < MAX_CACHED_PER_SIZE {
                class.ptrs.push(ptr);
                return true;
            }
            return false;
        }

        // New size class
        if self.classes.len() < MAX_SIZE_CLASSES {
            self.classes.push(SizeClass {
                layout,
                ptrs: vec![ptr],
            });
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
    static CACHE: RefCell<CellCache> = RefCell::new(CellCache::new());
}

/// Try to allocate from the thread-local cache. Returns `None` if no cached
/// block of the right size/align is available.
pub(super) fn try_alloc(layout: Layout) -> Option<NonNull<u8>> {
    CACHE.with(|cache| {
        if let Ok(mut cache) = cache.try_borrow_mut() {
            cache.alloc(layout)
        } else {
            None
        }
    })
}

/// Try to return a block to the thread-local cache. Returns `false` if the
/// cache is full or unavailable (e.g., during thread shutdown).
pub(super) fn try_dealloc(layout: Layout, ptr: NonNull<u8>) -> bool {
    CACHE.with(|cache| {
        if let Ok(mut cache) = cache.try_borrow_mut() {
            cache.dealloc(layout, ptr)
        } else {
            false
        }
    })
}
