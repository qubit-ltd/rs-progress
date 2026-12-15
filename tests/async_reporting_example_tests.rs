// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;
use std::task::Context;
use std::task::Poll;
use std::task::Waker;

use qubit_progress::AsyncProgress;
use qubit_progress::AsyncReporter;
use qubit_progress::Event;
use qubit_progress::Metric;
use qubit_progress::Phase;
use qubit_progress::ReportFuture;

#[derive(Default)]
struct RecordingReporter(Mutex<Vec<Event>>);

impl AsyncReporter for RecordingReporter {
    fn report<'a>(&'a self, event: &'a Event) -> ReportFuture<'a> {
        Box::pin(async move {
            self.0.lock().expect("event lock must work").push(event.clone());
            Ok(())
        })
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

#[test]
fn test_async_reporting_example_emits_complete_success_lifecycle() {
    let reporter = RecordingReporter::default();
    block_on(async {
        let mut progress = AsyncProgress::builder(&reporter)
            .metric(Metric::new("items", "Items").total(1))
            .start_async()
            .await
            .expect("progress must start");
        progress
            .metric("items")
            .expect("configured metric must exist")
            .start(1)
            .expect("item must start");
        progress
            .metric("items")
            .expect("configured metric must exist")
            .succeed(1)
            .expect("item must succeed");
        progress.report_async().await.expect("running event must be delivered");
        progress.finish_async().await.expect("terminal event must be delivered");
    });

    let events = reporter.0.lock().expect("event lock must work");
    assert_eq!(
        events.iter().map(Event::phase).collect::<Vec<_>>(),
        [Phase::Started, Phase::Running, Phase::Succeeded]
    );
    assert_eq!(events[2].metrics()[0].succeeded(), 1);
}
