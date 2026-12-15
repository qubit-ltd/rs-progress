// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Synchronization primitives selected for production or Loom models.

#![allow(unexpected_cfgs)]

#[cfg(not(all(loom, test)))]
pub(super) use std::sync::Condvar;
#[cfg(not(all(loom, test)))]
pub(super) use std::sync::Mutex;

#[cfg(all(loom, test))]
pub(super) use loom::sync::Condvar;
#[cfg(all(loom, test))]
pub(super) use loom::sync::Mutex;

#[cfg(test)]
mod tests;
