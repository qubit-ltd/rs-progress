// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Tests for scoped automatic progress reporting.

use std::error::Error;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::panic::panic_any;
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::Sender;
use std::sync::mpsc::SyncSender;
use std::sync::mpsc::channel;
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::Duration;
use std::time::Instant;

use qubit_atomic::Atomic;
use qubit_progress::AutoReporterError;
use qubit_progress::AutoReporterStatus;
use qubit_progress::EmissionError;
use qubit_progress::Event;
use qubit_progress::Metric;
use qubit_progress::Phase;
use qubit_progress::Progress;
use qubit_progress::Reporter;
use qubit_progress::ReporterError;

/// Reporter that exposes emitted phases to the waiting integration test.
struct SignalingReporter {
    /// Sender for event phases without observation backpressure.
    sender: Sender<Phase>,
}

impl SignalingReporter {
    /// Creates a reporter and the matching phase receiver.
    fn new() -> (Self, Receiver<Phase>) {
        let (sender, receiver) = channel();
        (Self { sender }, receiver)
    }
}

impl Reporter for SignalingReporter {
    /// Records one phase without waiting for the test to drain events.
    fn report(&self, event: &Event) -> Result<(), ReporterError> {
        self.sender
            .send(event.phase())
            .map_err(|error| ReporterError::message(&error.to_string()))
    }
}

/// Verifies recording phases does not require the receiver to drain them.
#[test]
fn test_signaling_reporter_does_not_block_without_receiver_drain() {
    let (reporter, phases) = SignalingReporter::new();
    let (done_tx, done_rx) = channel();
    let worker = thread::spawn(move || {
        let result = (|| -> Result<(), Box<dyn Error + Send + Sync>> {
            let mut progress = Progress::builder(&reporter)
                .metric(Metric::new("tasks", "Tasks"))
                .start()?;
            for _ in 0..16 {
                progress.report()?;
            }
            progress.cancel()?;
            Ok(())
        })();
        let succeeded = result.is_ok();
        let _ = done_tx.send(succeeded);
        succeeded
    });

    let completed = done_rx.recv_timeout(Duration::from_secs(5));
    let observed: Vec<_> = phases.try_iter().collect();
    drop(phases);
    let succeeded = worker.join().expect("observer worker must join");

    assert_eq!(completed, Ok(true), "event recording must not require draining");
    assert!(succeeded, "all reports must succeed");
    assert_eq!(observed.len(), 18);
    assert_eq!(observed.first(), Some(&Phase::Started));
    assert_eq!(observed.last(), Some(&Phase::Cancelled));
}

/// Blocks the first background Running callback until the test releases it.
struct BlockingRunningReporter {
    /// Signals that the first Running callback has entered.
    entered: SyncSender<()>,
    /// Releases the first Running callback.
    release: Mutex<Receiver<()>>,
    /// Exposes each reported phase to the test.
    phases: SyncSender<Phase>,
    /// Tracks whether the callback has already blocked once.
    running_reports: Atomic<usize>,
}

impl Reporter for BlockingRunningReporter {
    /// Blocks the first Running callback, then records all phases.
    fn report(&self, event: &Event) -> Result<(), ReporterError> {
        if event.phase() == Phase::Running && self.running_reports.relaxed().fetch_inc() == 0 {
            self.entered
                .send(())
                .map_err(|error| ReporterError::message(&error.to_string()))?;
            self.release
                .lock()
                .expect("release receiver mutex must not be poisoned")
                .recv()
                .map_err(|error| ReporterError::message(&error.to_string()))?;
        }
        self.phases
            .send(event.phase())
            .map_err(|error| ReporterError::message(&error.to_string()))
    }
}

/// Verifies that a zero-interval auto reporter emits only after notification.
#[test]
fn test_auto_reporter_reports_zero_interval_after_notification() {
    let (reporter, phases) = SignalingReporter::new();
    let mut progress = Progress::builder(&reporter)
        .interval(Duration::ZERO)
        .metric(Metric::new("tasks", "Tasks").total(1))
        .start()
        .expect("progress run must start");
    let tasks = progress.metric("tasks").expect("configured metric must exist");
    assert_eq!(
        phases
            .recv_timeout(Duration::from_secs(1))
            .expect("Started event must arrive"),
        Phase::Started,
    );

    thread::scope(|scope| {
        let auto = progress.spawn_auto_reporter(scope);
        tasks.start(1).expect("work must start");
        tasks.succeed(1).expect("work must succeed");
        auto.notifier().notify();
        assert_eq!(
            phases
                .recv_timeout(Duration::from_secs(1))
                .expect("notified running event must arrive"),
            Phase::Running,
        );
        auto.stop().expect("auto reporter must stop cleanly");
    });

    progress
        .finish()
        .expect("terminal event must report after auto reporter stops");
    assert_eq!(
        phases
            .recv_timeout(Duration::from_secs(1))
            .expect("terminal event must arrive"),
        Phase::Succeeded,
    );
}

/// Verifies a positive interval emits heartbeats without notifications.
#[test]
fn test_auto_reporter_reports_positive_interval_heartbeat() {
    let (reporter, phases) = SignalingReporter::new();
    let mut progress = Progress::builder(&reporter)
        .interval(Duration::from_millis(5))
        .metric(Metric::new("tasks", "Tasks"))
        .start()
        .expect("progress run must start");
    assert_eq!(
        phases
            .recv_timeout(Duration::from_secs(1))
            .expect("Started event must arrive"),
        Phase::Started,
    );

    thread::scope(|scope| {
        let auto = progress.spawn_auto_reporter(scope);
        assert_eq!(
            phases
                .recv_timeout(Duration::from_secs(1))
                .expect("heartbeat event must arrive"),
            Phase::Running,
        );
        assert!(!auto.status().is_failed());
        auto.stop().expect("heartbeat reporter must stop cleanly");
    });
    progress.finish().expect("terminal event must report");
}

/// Verifies positive-interval notifications do not bypass the interval.
#[test]
fn test_auto_reporter_ignores_notifications_before_maximum_interval() {
    let (reporter, phases) = SignalingReporter::new();
    let mut progress = Progress::builder(&reporter)
        .interval(Duration::MAX)
        .metric(Metric::new("tasks", "Tasks"))
        .start()
        .expect("progress run must start");
    assert_eq!(
        phases
            .recv_timeout(Duration::from_secs(1))
            .expect("Started event must arrive"),
        Phase::Started,
    );

    thread::scope(|scope| {
        let auto = progress.spawn_auto_reporter(scope);
        let notifier = auto.notifier();
        for _ in 0..8 {
            notifier.notify();
        }
        auto.stop().expect("reporter must stop cleanly");
    });
    assert_eq!(phases.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
    progress.finish().expect("terminal event must report");
}

/// Verifies a maximum interval remains idle until shutdown wakes the worker.
#[test]
fn test_auto_reporter_maximum_interval_waits_until_stopped() {
    let (reporter, phases) = SignalingReporter::new();
    let mut progress = Progress::builder(&reporter)
        .interval(Duration::MAX)
        .metric(Metric::new("tasks", "Tasks"))
        .start()
        .expect("progress run must start");
    assert_eq!(phases.recv_timeout(Duration::from_secs(1)), Ok(Phase::Started));

    thread::scope(|scope| {
        let auto = progress.spawn_auto_reporter(scope);
        thread::sleep(Duration::from_millis(20));
        assert_eq!(phases.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
        auto.stop().expect("idle reporter must stop cleanly");
    });
    progress.finish().expect("terminal event must report");
    assert_eq!(phases.recv_timeout(Duration::from_secs(1)), Ok(Phase::Succeeded));
}

/// Verifies notifications during a Running callback coalesce to one pending
/// report.
#[test]
fn test_auto_reporter_coalesces_notifications_while_reporting() {
    let (entered_tx, entered_rx) = sync_channel(1);
    let (release_tx, release_rx) = sync_channel(1);
    let (phases_tx, phases_rx) = sync_channel(8);
    let reporter = BlockingRunningReporter {
        entered: entered_tx,
        release: Mutex::new(release_rx),
        phases: phases_tx,
        running_reports: Atomic::<usize>::new(0),
    };
    let mut progress = Progress::builder(&reporter)
        .interval(Duration::ZERO)
        .metric(Metric::new("tasks", "Tasks"))
        .start()
        .expect("Started event must succeed");
    assert_eq!(
        phases_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("Started event must arrive"),
        Phase::Started,
    );

    thread::scope(|scope| {
        let auto = progress.spawn_auto_reporter(scope);
        let notifier = auto.notifier();
        notifier.notify();
        let entered = entered_rx.recv_timeout(Duration::from_secs(1));
        if entered.is_err() {
            let _ = release_tx.send(());
            panic!("first Running callback must enter");
        }
        for _ in 0..8 {
            notifier.notify();
        }
        let released = release_tx.send(());
        if released.is_err() {
            panic!("blocked Running callback must still be waiting");
        }
        let first = phases_rx.recv_timeout(Duration::from_secs(1));
        if first != Ok(Phase::Running) {
            let _ = auto.stop();
            panic!("first Running report must arrive");
        }
        let second = phases_rx.recv_timeout(Duration::from_secs(1));
        if second != Ok(Phase::Running) {
            let _ = auto.stop();
            panic!("one coalesced Running report must arrive");
        }
        auto.stop().expect("auto reporter must stop cleanly");
    });
    assert_eq!(phases_rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
    progress.cancel().expect("terminal event must report");
}

/// Reporter that rejects the first background Running report.
struct RunningFailingReporter {
    /// Number of report attempts observed by this reporter.
    reports: Atomic<usize>,
}

impl RunningFailingReporter {
    /// Creates a reporter that accepts Started and rejects Running.
    fn new() -> Self {
        Self {
            reports: Atomic::<usize>::new(0),
        }
    }
}

impl Reporter for RunningFailingReporter {
    /// Rejects every report after the first lifecycle event.
    fn report(&self, _event: &Event) -> Result<(), ReporterError> {
        if self.reports.relaxed().fetch_inc() == 0 {
            Ok(())
        } else {
            Err(ReporterError::message("running delivery failed"))
        }
    }
}

/// Waits until a background reporter publishes its terminal failure status.
fn wait_for_auto_reporter_failure(status: &AutoReporterStatus) {
    let deadline = Instant::now() + Duration::from_secs(1);
    while !status.is_failed() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    assert!(status.is_failed(), "background reporter must report its failure");
}

/// Reporter that panics on its first running event.
struct RunningPanickingReporter {
    /// Number of report attempts observed by this reporter.
    reports: Atomic<usize>,
}

impl RunningPanickingReporter {
    /// Creates a reporter that accepts Started and panics on Running.
    fn new() -> Self {
        Self {
            reports: Atomic::<usize>::new(0),
        }
    }
}

impl Reporter for RunningPanickingReporter {
    /// Panics after the initial lifecycle event to exercise worker propagation.
    fn report(&self, _event: &Event) -> Result<(), ReporterError> {
        if self.reports.relaxed().fetch_inc() == 0 {
            Ok(())
        } else {
            panic!("running reporter panicked");
        }
    }
}

/// Reporter that declines event delivery before an operation starts.
struct DisabledReporter;

impl Reporter for DisabledReporter {
    /// Prevents the bound operation from emitting events.
    fn is_enabled(&self) -> bool {
        false
    }

    /// Is never called because the operation remains disabled.
    fn report(&self, _event: &Event) -> Result<(), ReporterError> {
        panic!("disabled progress must not deliver events")
    }
}

/// Verifies a disabled operation creates an inert automatic reporter.
#[test]
fn test_auto_reporter_is_inert_for_disabled_progress() {
    let reporter = DisabledReporter;
    let mut progress = Progress::builder(&reporter)
        .metric(Metric::new("tasks", "Tasks"))
        .start()
        .expect("disabled progress must start");

    thread::scope(|scope| {
        let auto = progress.spawn_auto_reporter(scope);
        auto.notifier().notify();
        auto.stop().expect("inert reporter must stop cleanly");
    });
}

/// Verifies automatic reporter failures are exposed through status and stop.
#[test]
fn test_auto_reporter_exposes_background_delivery_failure() {
    let reporter = RunningFailingReporter::new();
    let mut progress = Progress::builder(&reporter)
        .interval(Duration::ZERO)
        .metric(Metric::new("tasks", "Tasks"))
        .start()
        .expect("Started event must succeed");

    thread::scope(|scope| {
        let auto = progress.spawn_auto_reporter(scope);
        let notifier = auto.notifier();
        notifier.notify();
        wait_for_auto_reporter_failure(&auto.status());
        notifier.notify();
        let error = auto.stop().expect_err("background delivery failure must be returned");
        assert!(Error::source(&error).is_some());
        assert!(error.to_string().contains("running delivery failed"));
        assert!(matches!(error, AutoReporterError::Emission(EmissionError::Delivery(_))));
    });
}

#[test]
fn test_auto_reporter_error_wraps_emission_failures() {
    let error = AutoReporterError::from(EmissionError::SequenceExhausted);
    assert_eq!(error.to_string(), "progress event sequence is exhausted");
    assert!(Error::source(&error).is_some());
}

/// Verifies dropping a failed automatic reporter records its failed status.
#[test]
fn test_auto_reporter_drop_joins_a_failed_worker() {
    let reporter = RunningFailingReporter::new();
    let mut progress = Progress::builder(&reporter)
        .interval(Duration::ZERO)
        .metric(Metric::new("tasks", "Tasks"))
        .start()
        .expect("Started event must succeed");

    thread::scope(|scope| {
        let auto = progress.spawn_auto_reporter(scope);
        auto.notifier().notify();
        wait_for_auto_reporter_failure(&auto.status());
    });
}

/// Verifies that stopping an automatic reporter returns a structured worker
/// panic.
#[test]
fn test_auto_reporter_stop_returns_worker_panic() {
    let reporter = RunningPanickingReporter::new();
    let mut progress = Progress::builder(&reporter)
        .interval(Duration::ZERO)
        .metric(Metric::new("tasks", "Tasks"))
        .start()
        .expect("Started event must succeed");

    thread::scope(|scope| {
        let auto = progress.spawn_auto_reporter(scope);
        auto.notifier().notify();
        wait_for_auto_reporter_failure(&auto.status());
        let error = auto.stop().expect_err("worker panic must be returned");
        let AutoReporterError::Panicked(panic) = error else {
            panic!("expected a structured worker panic");
        };
        assert_eq!(panic.message(), Some("running reporter panicked"));
        assert!(panic.to_string().contains("running reporter panicked"));
        assert!(format!("{panic:?}").contains("WorkerPanic"));
        let payload = panic.into_payload();
        assert_eq!(
            payload.downcast_ref::<&'static str>().copied(),
            Some("running reporter panicked")
        );
    });
}

/// Reporter that panics with a non-string payload.
struct NonStringPanickingReporter {
    /// Number of report attempts observed by this reporter.
    reports: Atomic<usize>,
}

impl NonStringPanickingReporter {
    /// Creates a reporter that panics on its first running event.
    fn new() -> Self {
        Self {
            reports: Atomic::<usize>::new(0),
        }
    }
}

impl Reporter for NonStringPanickingReporter {
    /// Panics with a payload that cannot be rendered as a standard message.
    fn report(&self, _event: &Event) -> Result<(), ReporterError> {
        if self.reports.relaxed().fetch_inc() == 0 {
            Ok(())
        } else {
            panic_any(7_u8);
        }
    }
}

#[test]
fn test_worker_panic_formats_unknown_payload_and_resumes_unwind() {
    let reporter = NonStringPanickingReporter::new();
    let mut progress = Progress::builder(&reporter)
        .interval(Duration::ZERO)
        .metric(Metric::new("tasks", "Tasks"))
        .start()
        .expect("Started event must succeed");

    thread::scope(|scope| {
        let auto = progress.spawn_auto_reporter(scope);
        auto.notifier().notify();
        wait_for_auto_reporter_failure(&auto.status());
        let error = auto.stop().expect_err("worker panic must be returned");
        assert!(Error::source(&error).is_none());
        assert_eq!(error.to_string(), "background reporter worker panicked");
        let AutoReporterError::Panicked(panic) = error else {
            panic!("expected a structured worker panic");
        };
        assert_eq!(panic.message(), None);
        assert!(format!("{panic:?}").contains("message: None"));
        let result = catch_unwind(AssertUnwindSafe(|| panic.resume_unwind()));
        let payload = result.expect_err("resume_unwind must panic");
        assert_eq!(payload.downcast_ref::<u8>(), Some(&7_u8));
    });
}

/// Verifies that dropping an automatic reporter never propagates a worker
/// panic.
#[test]
fn test_auto_reporter_drop_swallows_worker_panic_after_joining() {
    let reporter = RunningPanickingReporter::new();
    let mut progress = Progress::builder(&reporter)
        .interval(Duration::ZERO)
        .metric(Metric::new("tasks", "Tasks"))
        .start()
        .expect("Started event must succeed");

    thread::scope(|scope| {
        let auto = progress.spawn_auto_reporter(scope);
        let status = auto.status();
        auto.notifier().notify();
        wait_for_auto_reporter_failure(&status);
        let result = catch_unwind(AssertUnwindSafe(|| drop(auto)));
        assert!(result.is_ok(), "Drop must not propagate worker panic");
    });
}
