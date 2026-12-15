// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Atomic counter operations used by the operation gate.

use qubit_atomic::Atomic;

/// Atomic counter operations required by
/// [`crate::internal::operation_gate::OperationGate`].
pub trait AtomicUsizeLike {
    /// Creates a counter initialized to `value`.
    ///
    /// The returned counter must be retained for later operations.
    ///
    /// # Parameters
    ///
    /// - `value` is the initial counter value.
    #[must_use]
    fn new(value: usize) -> Self;

    /// Returns the current counter value using sequentially consistent
    /// ordering.
    ///
    /// The loaded value must be observed by the caller.
    #[must_use]
    fn load(&self) -> usize;

    /// Adds `value` to the counter using sequentially consistent ordering.
    ///
    /// The operation updates shared state, so its return value is not needed.
    ///
    /// # Parameters
    ///
    /// - `self` is the counter to update.
    /// - `value` is the amount to add.
    fn fetch_add(&self, value: usize);

    /// Subtracts `value` from the counter using sequentially consistent
    /// ordering.
    ///
    /// The operation updates shared state, so its return value is not needed.
    ///
    /// # Parameters
    ///
    /// - `self` is the counter to update.
    /// - `value` is the amount to subtract.
    fn fetch_sub(&self, value: usize);
}

impl AtomicUsizeLike for Atomic<usize> {
    /// Creates a standard atomic counter.
    ///
    /// # Parameters
    ///
    /// - `value` is the initial counter value.
    #[inline]
    fn new(value: usize) -> Self {
        Atomic::new(value)
    }

    /// Loads the counter with sequentially consistent ordering.
    #[inline]
    fn load(&self) -> usize {
        self.load_seq_cst()
    }

    /// Adds with sequentially consistent ordering.
    ///
    /// # Parameters
    ///
    /// - `self` is the counter to update.
    /// - `value` is the amount to add.
    #[inline]
    fn fetch_add(&self, value: usize) {
        let _ = self.seq_cst().fetch_add(value);
    }

    /// Subtracts with sequentially consistent ordering.
    ///
    /// # Parameters
    ///
    /// - `self` is the counter to update.
    /// - `value` is the amount to subtract.
    #[inline]
    fn fetch_sub(&self, value: usize) {
        let _ = self.seq_cst().fetch_sub(value);
    }
}
