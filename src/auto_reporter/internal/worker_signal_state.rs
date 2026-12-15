// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Coalesced notification and shutdown flags.

/// Coalesced notification and shutdown flags protected by one mutex.
#[derive(Default)]
pub(in crate::auto_reporter) struct WorkerSignalState {
    /// Whether the worker should exit after handling pending work.
    pub(in crate::auto_reporter) stopped: bool,
    /// Whether at least one notification awaits a report.
    pub(in crate::auto_reporter) pending: bool,
}
