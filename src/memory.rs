//! Gives memory back. macOS keeps large blocks that were freed for a later use, and for Yono, which needs them only
//! while someone speaks, that came to three times what it uses.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr::null_mut;

/// Blocks from this size on come straight from the kernel, and go straight back.
const LARGE: usize = 256 * 1024;
/// What the kernel aligns blocks to: pages, on every Apple chip and Intel.
const PAGE: usize = 4096;

const READ_WRITE: i32 = 1 | 2;
const PRIVATE_ANONYMOUS: i32 = 0x0002 | 0x1000;

unsafe extern "C" {
    fn mmap(at: *mut u8, length: usize, access: i32, flags: i32, file: i32, offset: i64) -> *mut u8;
    fn munmap(at: *mut u8, length: usize) -> i32;
}

pub struct Frugal;

fn large(layout: Layout) -> bool {
    layout.size() >= LARGE && layout.align() <= PAGE
}

// SAFETY: where a block comes from depends only on its layout, which `dealloc` and `realloc` get again unchanged. A
// mapping is zeroed, aligned to a page, and nobody else's until it is unmapped.
unsafe impl GlobalAlloc for Frugal {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !large(layout) {
            return unsafe { System.alloc(layout) };
        }
        let block = unsafe { mmap(null_mut(), layout.size(), READ_WRITE, PRIVATE_ANONYMOUS, -1, 0) };
        // MAP_FAILED
        if block.addr() == usize::MAX { null_mut() } else { block }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if large(layout) { unsafe { self.alloc(layout) } } else { unsafe { System.alloc_zeroed(layout) } }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        if large(layout) {
            unsafe { munmap(block, layout.size()) };
        } else {
            unsafe { System.dealloc(block, layout) };
        }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller promises that `size` is valid for this alignment.
        let new = unsafe { Layout::from_size_align_unchecked(size, layout.align()) };
        if !large(layout) && !large(new) {
            return unsafe { System.realloc(block, layout, size) };
        }
        let moved = unsafe { self.alloc(new) };
        if !moved.is_null() {
            unsafe {
                block.copy_to_nonoverlapping(moved, layout.size().min(size));
                self.dealloc(block, layout);
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn blocks_keep_their_contents_while_they_grow_and_shrink() {
        let mut v: Vec<u32> = Vec::new();
        for i in 0..400_000 {
            v.push(i);
        }
        v.truncate(1000);
        v.shrink_to_fit();
        assert!(v.iter().copied().eq(0..1000));
        assert!(vec![0u8; 3_000_000].iter().all(|b| *b == 0));
    }
}
