// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Worker lifecycle and reporting loops for automatic progress reporting.

use std::marker::PhantomData;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::panic::resume_unwind;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use super::AutoReporterInner;
use super::sync::Condvar;
use super::sync::Mutex;
use crate::AutoReporter;
use crate::AutoReporterStatus;
use crate::EmissionError;
use crate::Progress;

/// Spawns the worker for one enabled progress operation.
///
/// # Parameters
///
/// - `progress`: Mutable progress state owned by the operation and reported by
///   the worker.
/// - `scope`: Thread scope that bounds the worker's lifetime to the operation.
pub(crate) fn spawn<'scope, 'env, 'reporter>(
    progress: &'scope mut Progress<'reporter>,
    scope: &'scope thread::Scope<'scope, 'env>,
) -> AutoReporter<'scope, 'reporter>
where
    'reporter: 'scope,
{
    let status = AutoReporterStatus::healthy();
    if !progress.is_enabled() {
        return AutoReporter {
            join: None,
            inner: None,
            status,
            progress_borrow: PhantomData,
        };
    }
    let inner = Arc::new(AutoReporterInner {
        notification_driven: progress.report_interval().is_zero(),
        state: Mutex::new(Default::default()),
        wake: Condvar::new(),
    });
    let worker_inner = Arc::clone(&inner);
    let worker_status = status.clone();
    let join = scope.spawn(
        move || match catch_unwind(AssertUnwindSafe(|| run(progress, &worker_inner))) {
            Ok(result) => {
                if result.is_err() {
                    worker_status.mark_failed();
                    worker_inner.signal_stop();
                }
                result
            }
            Err(payload) => {
                worker_status.mark_failed();
                worker_inner.signal_stop();
                resume_unwind(payload)
            }
        },
    );
    AutoReporter {
        join: Some(join),
        inner: Some(inner),
        status,
        progress_borrow: PhantomData,
    }
}

/// Runs one background reporting loop until stopped or a report fails.
///
/// # Parameters
///
/// - `progress`: Mutable progress state reported by the loop.
/// - `inner`: Shared reporter state used to observe notifications and shutdown.
fn run(progress: &mut Progress<'_>, inner: &AutoReporterInner) -> Result<(), EmissionError> {
    if inner.notification_driven {
        run_notified(progress, inner)
    } else {
        run_heartbeat(progress, inner)
    }
}

/// Runs notification-driven reporting for a zero interval.
///
/// # Parameters
///
/// - `progress`: Mutable progress state reported after a pending notification.
/// - `inner`: Reporter state containing notification and shutdown flags.
fn run_notified(progress: &mut Progress<'_>, inner: &AutoReporterInner) -> Result<(), EmissionError> {
    loop {
        let mut state = inner.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while !state.pending && !state.stopped {
            state = inner
                .wake
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        if state.pending {
            state.pending = false;
            drop(state);
            progress.report()?;
            let state = inner.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.stopped {
                return Ok(());
            }
        } else if state.stopped {
            return Ok(());
        }
    }
}

/// Runs deadline-based heartbeat reporting for a positive interval.
///
/// # Parameters
///
/// - `progress`: Mutable progress state reported when its deadline is due.
/// - `inner`: Reporter state containing the shutdown flag.
fn run_heartbeat(progress: &mut Progress<'_>, inner: &AutoReporterInner) -> Result<(), EmissionError> {
    loop {
        let timeout = progress.time_until_due();
        let Some(deadline) = Instant::now().checked_add(timeout) else {
            let mut state = inner.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            while !state.stopped {
                state = inner
                    .wake
                    .wait(state)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            return Ok(());
        };

        let mut state = inner.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while !state.stopped {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            state = inner
                .wake
                .wait_timeout(state, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        if state.stopped {
            return Ok(());
        }
        drop(state);
        progress.report_if_due()?;
    }
}
