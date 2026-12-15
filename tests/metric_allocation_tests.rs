// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Allocation behavior for hot metric transitions.

use std::alloc::GlobalAlloc;
use std::alloc::Layout;
use std::alloc::System;
use qubit_atomic::Atomic;

use qubit_progress::Metric;
use qubit_progress::NoopReporter;
use qubit_progress::Progress;

/// Counts allocations made by this integration-test binary.
struct CountingAllocator;

static ALLOCATIONS: Atomic<usize> = Atomic::<usize>::const_new(0);

#[global_allocator]
static GLOBAL_ALLOCATOR: CountingAllocator = CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    /// Increments the test counter before delegating to the system allocator.
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.relaxed().fetch_inc();
        unsafe { System.alloc(layout) }
    }

    /// Delegates deallocation to the system allocator without changing the
    /// count.
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

/// Successful transitions must not allocate an error string on the hot path.
#[test]
fn test_successful_metric_transition_does_not_allocate() {
    let reporter = NoopReporter;
    let progress = Progress::builder(&reporter)
        .metric(Metric::new("tasks", "Tasks").total(2))
        .start()
        .expect("progress must start");
    let tasks = progress.metric("tasks").expect("metric must exist");
    tasks.start(1).expect("work must start");

    ALLOCATIONS.store_relaxed(0);
    tasks.complete(1).expect("work must complete");

    assert_eq!(
        ALLOCATIONS.load_relaxed(),
        0,
        "successful transitions must not allocate"
    );
}
