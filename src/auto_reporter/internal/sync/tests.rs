// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Loom models for automatic reporter signals.

#![cfg(loom)]

use loom::sync::Arc;
use loom::sync::atomic::AtomicUsize;
use loom::sync::atomic::Ordering;
use loom::thread;

use super::super::auto_reporter_inner::AutoReporterInner;
use super::super::worker_signal_state::WorkerSignalState;
use super::Condvar;
use super::Mutex;

#[test]
fn test_loom_auto_reporter_notify_stop_run_notified() {
    let mut builder = loom::model::Builder::new();
    builder.max_threads = 4;
    builder.max_branches = 10_000;
    builder.max_permutations = Some(100_000);
    builder.preemption_bound = Some(3);
    builder.check(|| {
        let inner = Arc::new(AutoReporterInner {
            notification_driven: true,
            state: Mutex::new(WorkerSignalState::default()),
            wake: Condvar::new(),
        });
        let reports = Arc::new(AtomicUsize::new(0));

        let worker = thread::spawn({
            let inner = Arc::clone(&inner);
            let reports = Arc::clone(&reports);
            move || loop {
                let mut state = inner.state.lock().unwrap();
                while !state.pending && !state.stopped {
                    state = inner.wake.wait(state).unwrap();
                }
                if state.pending {
                    state.pending = false;
                    drop(state);
                    reports.fetch_add(1, Ordering::SeqCst);
                    let state = inner.state.lock().unwrap();
                    if state.stopped {
                        return;
                    }
                } else if state.stopped {
                    return;
                }
            }
        });
        let notifier = thread::spawn({
            let inner = Arc::clone(&inner);
            move || {
                inner.notify();
                inner.notify();
            }
        });
        let stopper = thread::spawn({
            let inner = Arc::clone(&inner);
            move || inner.signal_stop()
        });

        notifier.join().unwrap();
        stopper.join().unwrap();
        worker.join().unwrap();

        let state = inner.state.lock().unwrap();
        assert!(state.stopped);
        assert!(reports.load(Ordering::SeqCst) <= 2);
    });
}
