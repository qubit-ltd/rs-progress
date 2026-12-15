// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Public progress operation and its lifecycle methods.

use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use super::internal::reporter_handle::ReporterHandle;
use super::progress_builder::ProgressBuilder;
use crate::MetricHandle;
use crate::MetricSnapshot;
use crate::OperationAttributes;
use crate::Phase;
use crate::Reporter;
use crate::Stage;
use crate::auto_reporter;
use crate::auto_reporter::AutoReporter;
use crate::error::ConfigurationError;
use crate::error::DeliveryError;
use crate::error::EmissionError;
use crate::error::FinishError;
use crate::error::RecoverableFinishError;
use crate::error::TerminalError;
use crate::internal::OperationState;
use crate::internal::build_event;
use crate::internal::metric_snapshots;
use crate::internal::validate_finish;
use crate::validation::validate_stage;

/// One started progress operation.
///
/// Terminal methods consume this value, preventing reports after a terminal
/// phase and preventing duplicate terminal events in safe Rust.
///
/// # Examples
///
/// ```
/// use qubit_progress::{Metric, NoopReporter, Progress};
///
/// let progress = Progress::builder(&NoopReporter)
///     .metric(Metric::new("tasks", "Tasks").total(1))
///     .start()?;
/// let task = progress.metric("tasks").expect("configured metric must exist");
/// task.start(1)?;
/// task.succeed(1)?;
/// progress.finish()?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// A terminal method consumes the operation, so it cannot be used again:
///
/// ```compile_fail,E0382
/// use qubit_progress::Metric;
/// use qubit_progress::NoopReporter;
/// use qubit_progress::Progress;
///
/// let mut progress = Progress::builder(&NoopReporter)
///     .metric(Metric::new("tasks", "Tasks"))
///     .start().expect("valid configuration");
/// progress.finish().expect("complete operation");
/// progress.report().expect("cannot report after finish");
/// ```
///
/// The same ownership rule prevents a second terminal call:
///
/// ```compile_fail,E0382
/// use qubit_progress::Metric;
/// use qubit_progress::NoopReporter;
/// use qubit_progress::Progress;
///
/// let progress = Progress::builder(&NoopReporter)
///     .metric(Metric::new("tasks", "Tasks"))
///     .start().expect("valid configuration");
/// progress.finish().expect("complete operation");
/// progress.finish().expect("cannot finish twice");
/// ```
///
/// Removing the invalid call leaves a valid operation:
///
/// ```no_run
/// use qubit_progress::Metric;
/// use qubit_progress::NoopReporter;
/// use qubit_progress::Progress;
///
/// let mut progress = Progress::builder(&NoopReporter)
///     .metric(Metric::new("tasks", "Tasks"))
///     .start().expect("valid configuration");
/// progress.finish().expect("complete operation");
/// ```
///
/// A single terminal call is valid as well:
///
/// ```no_run
/// use qubit_progress::Metric;
/// use qubit_progress::NoopReporter;
/// use qubit_progress::Progress;
///
/// let progress = Progress::builder(&NoopReporter)
///     .metric(Metric::new("tasks", "Tasks"))
///     .start().expect("valid configuration");
/// progress.finish().expect("complete operation");
/// ```
///
/// # Type Parameters
///
/// * `'reporter` — lifetime of a borrowed reporter. An owned reporter uses
///   `'static`.
#[must_use]
pub struct Progress<'reporter> {
    /// Reporter selected by the builder.
    pub(super) reporter: ReporterHandle<'reporter>,
    /// Stable enablement sampled once at start.
    pub(super) enabled: bool,
    /// Live metrics carried by each event.
    pub(super) metrics: Vec<MetricHandle>,
    /// Shared lifecycle and in-flight update gate.
    pub(super) operation_state: Arc<OperationState>,
    /// Optional current stage.
    pub(super) stage: Option<Stage>,
    /// Immutable correlation attributes shared by all events.
    pub(super) attributes: Arc<OperationAttributes>,
    /// Minimum due-report spacing.
    pub(super) interval: Duration,
    /// Monotonic operation start time.
    pub(super) started_at: Instant,
    /// Next due elapsed deadline for a positive interval.
    pub(super) next_due_elapsed: Option<Duration>,
    /// Nonzero identifier for enabled operations.
    pub(super) operation_id: Option<u64>,
    /// Sequence reserved for the next event attempt.
    pub(super) next_sequence: u64,
}

impl<'reporter> Progress<'reporter> {
    /// Creates a builder borrowing one reporter.
    ///
    /// # Parameters
    ///
    /// - `reporter`: Reporter borrowed for the operation's lifetime.
    ///
    /// # Returns
    ///
    /// A builder configured to borrow `reporter`.
    #[must_use]
    #[inline]
    pub fn builder(reporter: &'reporter dyn Reporter) -> ProgressBuilder<'reporter> {
        ProgressBuilder {
            reporter: ReporterHandle::Borrowed(reporter),
            interval: Duration::ZERO,
            metrics: Vec::new(),
            stage: None,
            attributes: OperationAttributes::new(),
        }
    }
    /// Creates a builder that owns one shared reporter.
    ///
    /// # Parameters
    ///
    /// - `reporter`: Shared reporter owned by the operation.
    ///
    /// # Returns
    ///
    /// A builder configured to own `reporter`.
    #[must_use]
    #[inline]
    pub fn builder_arc(reporter: Arc<dyn Reporter>) -> ProgressBuilder<'static> {
        ProgressBuilder {
            reporter: ReporterHandle::Owned(reporter),
            interval: Duration::ZERO,
            metrics: Vec::new(),
            stage: None,
            attributes: OperationAttributes::new(),
        }
    }
    /// Returns enablement sampled when this operation started.
    ///
    /// # Returns
    ///
    /// `true` when reporting was enabled at startup.
    #[must_use]
    #[inline]
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }
    /// Returns monotonic elapsed time since `start()`.
    ///
    /// # Returns
    ///
    /// Elapsed time measured from the operation's start instant.
    #[must_use]
    #[inline]
    pub fn elapsed(&self) -> Duration {
        self.started_at.elapsed()
    }
    /// Returns a cloneable live metric selected by its stable ID.
    ///
    /// # Parameters
    ///
    /// - `metric_id`: Stable ID to find among the configured metrics.
    ///
    /// # Returns
    ///
    /// Returns a handle when a metric has the requested ID, or `None` when no
    /// configured metric matches.
    pub fn metric(&self, metric_id: &str) -> Option<MetricHandle> {
        self.metrics.iter().find(|metric| metric.id() == metric_id).cloned()
    }
    /// Immediately emits a Running event from current metric state.
    ///
    /// Each enabled delivery attempt consumes a sequence number before
    /// invoking the reporter. After the reporter returns, whether with success
    /// or an error, the next due deadline is reset relative to completion of
    /// this attempt. A manual report therefore also postpones the next
    /// due-based report. Disabled operations emit no event and leave sequence
    /// and scheduling state unchanged. These guarantees do not describe
    /// reporter panics.
    ///
    /// # Returns
    ///
    /// `Ok(())` after the attempt succeeds or when reporting is disabled.
    ///
    /// # Errors
    ///
    /// Returns `EmissionError::Delivery` containing the attempted event and
    /// reporter error if delivery fails, or `EmissionError::SequenceExhausted`
    /// when no event sequence remains. Disabled operations return successfully
    /// without emitting an event.
    ///
    /// # Panics
    ///
    /// Propagates a panic raised by the configured reporter.
    pub fn report(&mut self) -> Result<(), EmissionError> {
        if !self.enabled {
            return Ok(());
        }
        let metrics = metric_snapshots(&self.metrics);
        let elapsed = self.elapsed();
        let result = self.emit(Phase::Running, metrics, elapsed);
        self.reset_deadline();
        result
    }
    /// Emits a Running event only when the configured interval is due.
    ///
    /// When the interval is not due or reporting is disabled, this method
    /// leaves sequence and scheduling state unchanged. When due, it follows
    /// [`Self::report`] sequence and deadline semantics. The schedule is set
    /// with [`ProgressBuilder::interval`].
    ///
    /// # Returns
    ///
    /// `Ok(())` when no report is due, reporting is disabled, or delivery
    /// succeeds.
    ///
    /// # Errors
    ///
    /// Returns `EmissionError::Delivery` containing the attempted event and
    /// reporter error if a due event cannot be delivered, or
    /// `EmissionError::SequenceExhausted` when no event sequence remains. When
    /// the interval is not due or reporting is disabled, it returns
    /// successfully without emitting.
    ///
    /// # Panics
    ///
    /// Propagates a panic raised by the configured reporter when a report is
    /// due.
    pub fn report_if_due(&mut self) -> Result<(), EmissionError> {
        if !self.enabled || !self.is_due() {
            return Ok(());
        }
        self.report()
    }
    /// Replaces stage metadata attached to subsequent events.
    ///
    /// # Parameters
    ///
    /// - `stage`: Validated stage metadata to attach to later events.
    ///
    /// # Returns
    ///
    /// `Ok(())` after the stage is installed.
    ///
    /// # Errors
    ///
    /// Returns `ConfigurationError` when the stage metadata is invalid; the
    /// current stage remains unchanged in that case.
    pub fn set_stage(&mut self, stage: Stage) -> Result<(), ConfigurationError> {
        validate_stage(&stage)?;
        self.stage = Some(stage);
        Ok(())
    }
    /// Removes stage metadata from subsequent events.
    ///
    /// # Returns
    ///
    /// `()` after clearing the current stage.
    #[inline]
    pub fn clear_stage(&mut self) {
        self.stage = None;
    }
    /// Consumes this operation and emits a successful terminal event without
    /// checking whether metric work is complete.
    ///
    /// # Returns
    ///
    /// Elapsed operation time sampled at the beginning of this terminal
    /// attempt, before freezing metric updates or delivering the terminal
    /// event. The returned duration does not include subsequent waiting for
    /// delivery.
    ///
    /// # Errors
    ///
    /// Returns a `TerminalError` containing an emission failure if terminal
    /// delivery fails, including `EmissionError::SequenceExhausted` when no
    /// event sequence remains.
    ///
    /// # Panics
    ///
    /// Propagates a panic raised by the configured reporter.
    pub fn finish_unchecked(self) -> Result<Duration, TerminalError> {
        self.terminal(Phase::Succeeded)
    }
    /// Consumes this operation and emits a successful terminal event only when
    /// no metric has active work and every known total has been completed.
    ///
    /// # Returns
    ///
    /// Elapsed operation time sampled at the beginning of this terminal
    /// attempt, before freezing metric updates or validating completion.
    /// The returned duration does not include subsequent waiting for
    /// delivery.
    ///
    /// # Errors
    ///
    /// Returns `FinishError::Incomplete` with the unfinished metric details if
    /// validation fails, or `FinishError::Terminal` if event delivery fails,
    /// including `EmissionError::SequenceExhausted` when no event sequence
    /// remains.
    ///
    /// # Panics
    ///
    /// Propagates a panic raised by the configured reporter after completion
    /// validation succeeds.
    #[allow(clippy::result_large_err)]
    pub fn finish(mut self) -> Result<Duration, FinishError> {
        let elapsed = self.elapsed();
        let finish_guard = self.operation_state.begin_finish();
        if let Err(source) = validate_finish(&self.metrics) {
            finish_guard.close();
            return Err(FinishError::Incomplete { elapsed, source });
        }
        finish_guard.close();
        if !self.enabled {
            return Ok(elapsed);
        }
        self.emit(Phase::Succeeded, metric_snapshots(&self.metrics), elapsed)
            .map(|()| elapsed)
            .map_err(|source| FinishError::Terminal(TerminalError::new(elapsed, source)))
    }
    /// Consumes this operation and emits a successful terminal event while
    /// preserving the operation when completion validation fails.
    ///
    /// # Returns
    ///
    /// Elapsed operation time sampled at the beginning of this terminal
    /// attempt, before freezing metric updates or validating completion.
    /// The returned duration does not include subsequent waiting for
    /// delivery.
    ///
    /// # Errors
    ///
    /// Returns `RecoverableFinishError::Incomplete` with this operation when
    /// validation fails, or `RecoverableFinishError::Terminal` if delivery
    /// fails after completion validation, including
    /// `EmissionError::SequenceExhausted` when no event sequence remains.
    ///
    /// # Panics
    ///
    /// Propagates a panic raised by the configured reporter after completion
    /// validation succeeds.
    #[allow(clippy::result_large_err)]
    pub fn finish_recoverable(mut self) -> Result<Duration, RecoverableFinishError<'reporter>> {
        let elapsed = self.elapsed();
        let finish_guard = self.operation_state.begin_finish();
        if let Err(source) = validate_finish(&self.metrics) {
            finish_guard.reopen();
            return Err(RecoverableFinishError::Incomplete { progress: self, source });
        }
        finish_guard.close();
        if !self.enabled {
            return Ok(elapsed);
        }
        self.emit(Phase::Succeeded, metric_snapshots(&self.metrics), elapsed)
            .map(|()| elapsed)
            .map_err(|source| RecoverableFinishError::Terminal(TerminalError::new(elapsed, source)))
    }
    /// Consumes this operation and emits a failed terminal event.
    ///
    /// # Returns
    ///
    /// Elapsed operation time sampled at the beginning of this terminal
    /// attempt, before freezing metric updates or delivering the terminal
    /// event.
    ///
    /// # Errors
    ///
    /// Returns a `TerminalError` containing an emission failure if terminal
    /// delivery fails, including `EmissionError::SequenceExhausted` when no
    /// event sequence remains.
    ///
    /// # Panics
    ///
    /// Propagates a panic raised by the configured reporter.
    pub fn fail(self) -> Result<Duration, TerminalError> {
        self.terminal(Phase::Failed)
    }
    /// Consumes this operation and emits a cancelled terminal event.
    ///
    /// # Returns
    ///
    /// Elapsed operation time sampled at the beginning of this terminal
    /// attempt, before freezing metric updates or delivering the terminal
    /// event.
    ///
    /// # Errors
    ///
    /// Returns a `TerminalError` containing an emission failure if terminal
    /// delivery fails, including `EmissionError::SequenceExhausted` when no
    /// event sequence remains.
    ///
    /// # Panics
    ///
    /// Propagates a panic raised by the configured reporter.
    pub fn cancel(self) -> Result<Duration, TerminalError> {
        self.terminal(Phase::Cancelled)
    }
    /// Spawns a scoped automatic Running reporter that exclusively borrows this
    /// operation.
    ///
    /// # Type Parameters
    ///
    /// - `'scope`: Lifetime shared by the scope and this operation's borrow.
    /// - `'env`: Lifetime of data borrowed by threads spawned in the scope.
    ///
    /// # Parameters
    ///
    /// - `scope`: Thread scope that bounds the spawned reporter's lifetime.
    ///
    /// # Returns
    ///
    /// A handle that joins the scoped reporting worker when dropped.
    ///
    /// Calling this method exclusively borrows the operation for the entire
    /// thread scope. `stop()` joins the worker but does not end that borrow
    /// early. Wait until `std::thread::scope` returns before reporting
    /// manually, changing stages, or consuming the operation. Use an inner
    /// scope if the surrounding work must continue afterward.
    ///
    /// ```compile_fail,E0499
    /// use qubit_progress::Metric;
    /// use qubit_progress::NoopReporter;
    /// use qubit_progress::Progress;
    ///
    /// let mut progress = Progress::builder(&NoopReporter)
    ///     .metric(Metric::new("tasks", "Tasks"))
    ///     .start().expect("valid configuration");
    /// std::thread::scope(|scope| {
    ///     let auto = progress.spawn_auto_reporter(scope);
    ///     progress.report().expect("overlapping mutable borrow");
    ///     auto.stop().expect("worker shutdown");
    /// });
    /// ```
    ///
    /// ```compile_fail,E0499
    /// use qubit_progress::{Metric, NoopReporter, Progress};
    ///
    /// let mut progress = Progress::builder(&NoopReporter)
    ///     .metric(Metric::new("tasks", "Tasks"))
    ///     .start().expect("valid configuration");
    /// std::thread::scope(|scope| {
    ///     let auto = progress.spawn_auto_reporter(scope);
    ///     auto.stop().expect("worker shutdown");
    ///     progress.report().expect("scope still holds the mutable borrow");
    /// });
    /// ```
    ///
    /// ```compile_fail,E0505
    /// use qubit_progress::Metric;
    /// use qubit_progress::NoopReporter;
    /// use qubit_progress::Progress;
    ///
    /// let mut progress = Progress::builder(&NoopReporter)
    ///     .metric(Metric::new("tasks", "Tasks"))
    ///     .start().expect("valid configuration");
    /// std::thread::scope(|scope| {
    ///     let auto = progress.spawn_auto_reporter(scope);
    ///     progress.finish().expect("cannot move while borrowed");
    ///     auto.stop().expect("worker shutdown");
    /// });
    /// ```
    ///
    /// ```no_run
    /// use qubit_progress::Metric;
    /// use qubit_progress::NoopReporter;
    /// use qubit_progress::Progress;
    ///
    /// let mut progress = Progress::builder(&NoopReporter)
    ///     .metric(Metric::new("tasks", "Tasks"))
    ///     .start().expect("valid configuration");
    /// std::thread::scope(|scope| {
    ///     let auto = progress.spawn_auto_reporter(scope);
    ///     auto.stop().expect("worker shutdown");
    /// });
    /// progress.report().expect("scope has ended");
    /// progress.finish().expect("complete operation");
    /// ```
    ///
    /// ```no_run
    /// use qubit_progress::Metric;
    /// use qubit_progress::NoopReporter;
    /// use qubit_progress::Progress;
    ///
    /// let mut progress = Progress::builder(&NoopReporter)
    ///     .metric(Metric::new("tasks", "Tasks"))
    ///     .start().expect("valid configuration");
    /// std::thread::scope(|scope| {
    ///     let auto = progress.spawn_auto_reporter(scope);
    ///     auto.stop().expect("worker shutdown");
    /// });
    /// progress.finish().expect("complete operation");
    /// ```
    ///
    /// # Panics
    ///
    /// Panics if the operating system cannot create the scoped reporting
    /// thread.
    pub fn spawn_auto_reporter<'scope, 'env>(
        &'scope mut self,
        scope: &'scope std::thread::Scope<'scope, 'env>,
    ) -> AutoReporter<'scope, 'reporter>
    where
        'reporter: 'scope,
    {
        auto_reporter::spawn(self, scope)
    }
    /// Delivers one complete event after reserving its delivery sequence.
    ///
    /// # Parameters
    ///
    /// - `phase`: Event phase to deliver.
    /// - `metrics`: Complete metric snapshots captured for the event.
    /// - `elapsed`: Operation time sampled for the event.
    pub(super) fn emit(
        &mut self,
        phase: Phase,
        metrics: Vec<MetricSnapshot>,
        elapsed: Duration,
    ) -> Result<(), EmissionError> {
        let event = build_event(
            self.operation_id,
            &mut self.next_sequence,
            phase,
            self.stage.as_ref(),
            &self.attributes,
            metrics,
            elapsed,
        )?;
        match self.reporter.as_reporter().report(&event) {
            Ok(()) => Ok(()),
            Err(source) => Err(EmissionError::Delivery(DeliveryError::new(event, source))),
        }
    }
    /// Returns the configured interval to the crate-private background loop.
    #[must_use]
    #[inline]
    pub(crate) const fn report_interval(&self) -> Duration {
        self.interval
    }
    /// Returns how long the background loop should wait for the next deadline.
    #[must_use]
    #[inline]
    pub(crate) fn time_until_due(&self) -> Duration {
        self.next_due_elapsed
            .map(|deadline| deadline.saturating_sub(self.elapsed()))
            .unwrap_or(Duration::MAX)
    }
    /// Tests whether a due-based running report can run now.
    #[must_use]
    #[inline]
    fn is_due(&self) -> bool {
        self.interval.is_zero() || self.next_due_elapsed.is_some_and(|deadline| self.elapsed() >= deadline)
    }
    /// Pushes the next positive-interval deadline after a running attempt.
    fn reset_deadline(&mut self) {
        self.next_due_elapsed = self.elapsed().checked_add(self.interval);
    }
    /// Emits one terminal phase while retaining elapsed time on failure.
    ///
    /// # Parameters
    ///
    /// - `phase`: Terminal phase to deliver after closing metric updates.
    #[inline(never)]
    fn terminal(mut self, phase: Phase) -> Result<Duration, TerminalError> {
        let elapsed = self.elapsed();
        let finish_guard = self.operation_state.begin_finish();
        finish_guard.close();
        if !self.enabled {
            return Ok(elapsed);
        }
        self.emit(phase, metric_snapshots(&self.metrics), elapsed)
            .map(|()| elapsed)
            .map_err(|source| TerminalError::new(elapsed, source))
    }
}

impl Drop for Progress<'_> {
    /// Closes live handles when a caller abandons an unfinished operation.
    #[inline(never)]
    fn drop(&mut self) {
        self.operation_state.close();
    }
}
