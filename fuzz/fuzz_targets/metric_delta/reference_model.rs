// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Shared reference model for the fuzz target and its root-package tests.

#[path = "../../../tests/metric_delta_reference_model_tests.rs"]
mod model;

pub(crate) use model::ModelDelta;
pub(crate) use model::ModelState;
