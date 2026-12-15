// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Errors encountered while starting a progress operation.

use std::error::Error;
use std::fmt;

use crate::error::ConfigurationError;
use crate::error::DeliveryError;
use crate::error::EmissionError;

/// Failure before a usable progress operation can be returned.
///
/// # Examples
///
/// ```
/// use qubit_progress::StartError;
///
/// let error = StartError::OperationIdExhausted;
/// assert_eq!(error.to_string(), "progress operation IDs are exhausted");
/// ```
#[must_use]
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum StartError {
    /// Fixed operation metadata is invalid.
    InvalidConfiguration(
        /// The configuration validation failure that prevented the start.
        ConfigurationError,
    ),
    /// The process-local operation ID space is exhausted.
    OperationIdExhausted,
    /// Started was attempted but rejected by the reporter.
    Delivery(
        /// The rejected Started event and its reporter failure.
        DeliveryError,
    ),
}

impl fmt::Display for StartError {
    /// Formats the start failure using its underlying error message.
    ///
    /// The operation ID exhaustion variant uses a fixed message describing
    /// that no more progress operation IDs are available.
    ///
    /// # Parameters
    ///
    /// * `formatter` - Receives the formatted start failure.
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` when the complete message is written, or the
    /// formatter's error if writing fails.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfiguration(error) => error.fmt(formatter),
            Self::OperationIdExhausted => formatter.write_str("progress operation IDs are exhausted"),
            Self::Delivery(error) => error.fmt(formatter),
        }
    }
}

impl Error for StartError {
    /// Returns the nested configuration or delivery failure, if present.
    ///
    /// `InvalidConfiguration` and `Delivery` return their contained error as
    /// the source. `OperationIdExhausted` has no underlying cause and returns
    /// `None`.
    ///
    /// # Returns
    ///
    /// Returns `Some` for configuration and delivery failures, and `None` for
    /// operation ID exhaustion.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidConfiguration(error) => Some(error),
            Self::OperationIdExhausted => None,
            Self::Delivery(error) => Some(error),
        }
    }
}

impl From<ConfigurationError> for StartError {
    /// Converts configuration validation into a start failure.
    ///
    /// # Parameters
    ///
    /// * `error` - The configuration validation failure to retain.
    ///
    /// # Returns
    ///
    /// The corresponding start failure.
    fn from(error: ConfigurationError) -> Self {
        Self::InvalidConfiguration(error)
    }
}

impl From<EmissionError> for StartError {
    /// Converts an emission failure from the start phase only.
    ///
    /// This conversion maps [`EmissionError::SequenceExhausted`] to
    /// [`StartError::OperationIdExhausted`]. It must not be used for running
    /// or terminal emission failures; those paths must retain their emission
    /// error semantics.
    ///
    /// # Parameters
    ///
    /// * `error` - The start-time emission failure to map.
    ///
    /// # Returns
    ///
    /// The corresponding start failure. This conversion is intended only for
    /// start-phase event emission.
    fn from(error: EmissionError) -> Self {
        Self::from_start_emission(error)
    }
}

impl StartError {
    /// Converts an emission failure from the start phase only.
    ///
    /// Maps sequence exhaustion to operation ID exhaustion. Do not use this
    /// helper for running or terminal emission failures.
    ///
    /// # Parameters
    ///
    /// - `error`: Start-phase event emission failure to convert.
    ///
    /// # Returns
    ///
    /// The corresponding start failure.
    pub(crate) fn from_start_emission(error: EmissionError) -> Self {
        match error {
            EmissionError::Delivery(error) => Self::Delivery(error),
            EmissionError::SequenceExhausted => Self::OperationIdExhausted,
        }
    }
}
