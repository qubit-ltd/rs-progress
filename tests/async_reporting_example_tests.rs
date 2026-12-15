// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
use std::sync::Mutex;

use qubit_progress::Event;
use qubit_progress::Metric;
use qubit_progress::Phase;
use qubit_progress::Progress;
use qubit_progress::ReporterError;

#[test]
fn test_async_reporting_example_public_lifecycle_contract() {
    let phases = Mutex::new(Vec::new());
    let reporter = |event: &Event| -> Result<(), ReporterError> {
        phases.lock().expect("phase lock must work").push(event.phase());
        Ok(())
    };
    let progress = Progress::builder(&reporter)
        .metric(Metric::new("tasks", "Tasks"))
        .start()
        .expect("progress must start");
    progress.finish().expect("progress must finish successfully");

    assert_eq!(
        *phases.lock().expect("phase lock must work"),
        vec![Phase::Started, Phase::Succeeded]
    );
}
