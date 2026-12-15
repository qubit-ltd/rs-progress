// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
use qubit_atomic::Atomic;

use crate::error::StartError;

/// Allocates a nonzero operation ID from the supplied counter.
///
/// # Parameters
///
/// - `counter`: Atomic counter shared by callers that allocate from the same ID
///   sequence.
///
/// # Returns
///
/// The next nonzero ID from `counter`.
///
/// # Errors
///
/// Returns [`StartError::OperationIdExhausted`] when the counter is zero,
/// indicating that the ID space has been exhausted.
pub(crate) fn allocate_operation_id_from(counter: &Atomic<u64>) -> Result<u64, StartError> {
    counter
        .relaxed()
        .try_fetch_update(|current| (current != 0).then(|| current.checked_add(1).unwrap_or(0)))
        .map_err(|_| StartError::OperationIdExhausted)
}
