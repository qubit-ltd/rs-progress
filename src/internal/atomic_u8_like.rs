// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Atomic byte operations used by the operation gate.

use qubit_atomic::Atomic;

/// Atomic byte operations required by
/// [`crate::internal::operation_gate::OperationGate`].
pub trait AtomicU8Like {
    /// Creates an atomic value with the supplied initial state.
    ///
    /// The returned value must be retained for subsequent atomic operations.
    ///
    /// # Parameters
    ///
    /// * `value` - The initial byte state.
    ///
    /// # Returns
    ///
    /// The newly initialized atomic value.
    #[must_use]
    fn new(value: u8) -> Self;

    /// Loads the value with sequentially consistent ordering.
    ///
    /// The caller must observe the loaded state to use this operation's result.
    ///
    /// # Returns
    ///
    /// The byte value observed by the load.
    #[must_use]
    fn load(&self) -> u8;

    /// Replaces `current` with `new` using sequentially consistent ordering.
    ///
    /// # Parameters
    ///
    /// * `current` - The expected byte value.
    /// * `new` - The byte value to store when the current value matches.
    ///
    /// # Returns
    ///
    /// Returns `Ok(current)` when the stored value matched `current` and was
    /// replaced with `new`. Returns `Err(actual)` when the stored value did not
    /// match `current`; `actual` is the value observed by the failed operation.
    fn compare_exchange(&self, current: u8, new: u8) -> Result<u8, u8>;

    /// Stores the value with sequentially consistent ordering.
    ///
    /// # Parameters
    ///
    /// * `value` - The byte value to store.
    fn store(&self, value: u8);
}

impl AtomicU8Like for Atomic<u8> {
    /// Creates a standard atomic byte.
    ///
    /// # Parameters
    ///
    /// * `value` - The initial byte state.
    #[inline]
    fn new(value: u8) -> Self {
        Atomic::new(value)
    }

    /// Loads the byte with sequentially consistent ordering.
    #[inline]
    fn load(&self) -> u8 {
        self.load_seq_cst()
    }

    /// Compares and exchanges with sequentially consistent ordering.
    ///
    /// # Parameters
    ///
    /// * `current` - The expected byte value.
    /// * `new` - The byte value to store when the current value matches.
    #[inline]
    fn compare_exchange(&self, current: u8, new: u8) -> Result<u8, u8> {
        self.seq_cst().compare_exchange(current, new)
    }

    /// Stores the byte with sequentially consistent ordering.
    ///
    /// # Parameters
    ///
    /// * `value` - The byte value to store.
    #[inline]
    fn store(&self, value: u8) {
        self.store_seq_cst(value);
    }
}
