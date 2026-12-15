// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Shared wake and lifecycle state for an automatic reporter.

use super::sync::Condvar;
use super::sync::Mutex;
use super::worker_signal_state::WorkerSignalState;

/// Coordinates wakeups and shutdown between the reporter handle and worker.
pub(in crate::auto_reporter) struct AutoReporterInner {
    /// Whether this reporter runs only when progress notifications arrive.
    pub(in crate::auto_reporter) notification_driven: bool,
    /// State observed by notification and worker threads.
    pub(in crate::auto_reporter) state: Mutex<WorkerSignalState>,
    /// Wakes the worker for pending work or shutdown.
    pub(in crate::auto_reporter) wake: Condvar,
}

impl AutoReporterInner {
    /// Publishes one coalesced notification and wakes the worker if needed.
    pub(in crate::auto_reporter) fn notify(&self) {
        let should_wake = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.stopped {
                return;
            }
            let should_wake = !state.pending;
            state.pending = true;
            should_wake
        };
        if should_wake {
            self.wake.notify_one();
        }
    }

    /// Publishes shutdown and wakes the worker.
    pub(in crate::auto_reporter) fn signal_stop(&self) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.stopped = true;
        drop(state);
        self.wake.notify_one();
    }
}
