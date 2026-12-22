//! Zero-allocation verification test for `opplock-win` hot-path primitives.
//!
//! Lives in its own integration test binary so the global counting allocator measures
//! exclusively this test with zero concurrent test-thread noise.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use opplock_core::PacingMode;
use opplock_win::{HighResPacer, PadSource, QpcClock, poll_slot};

struct CountingAlloc;

static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);

#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

#[test]
fn hot_path_timer_and_xinput_poll_perform_zero_allocations() {
    let clock = QpcClock::new();
    let mut pacer = HighResPacer::new(500, PacingMode::Ultra).expect("create pacer");
    let mut pad = PadSource::XInput { slot: 0 };

    // Warm up one tick.
    let _ = pacer.wait_next();

    ALLOC_COUNT.store(0, Ordering::SeqCst);
    for _ in 0..30 {
        let _now = clock.now_ns();
        let _sample = poll_slot(0);
        let _pad_sample = pad.poll();
        let _tick = pacer.wait_next();
    }
    let allocs = ALLOC_COUNT.load(Ordering::SeqCst);
    assert_eq!(
        allocs, 0,
        "expected 0 heap allocations in QpcClock/XInput/HighResPacer hot loop, got {allocs}"
    );
}
