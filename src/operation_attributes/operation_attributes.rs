// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
use std::collections::BTreeMap;
use std::sync::Arc;

/// String key-value attributes shared by every event in one operation.
///
/// # Examples
///
/// ```
/// use qubit_progress::OperationAttributes;
///
/// let mut attributes = OperationAttributes::new();
/// attributes.insert("trace_id", "trace-123");
/// assert_eq!(attributes.get("trace_id"), Some("trace-123"));
/// ```
///
/// `insert()` defers empty or whitespace-only key validation until
/// `start()` or `start_async()`. With the `serde` feature enabled,
/// [`serde::Deserialize`] validates keys immediately and rejects blank keys.
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OperationAttributes {
    /// Stable ordered attribute entries.
    entries: BTreeMap<Arc<str>, Arc<str>>,
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for OperationAttributes {
    /// Deserializes attributes and rejects keys that contain only whitespace.
    ///
    /// # Type Parameters
    ///
    /// - `'de`: Lifetime of the data borrowed from the deserializer.
    ///
    /// # Parameters
    ///
    /// - `deserializer`: Source of the serialized attribute map.
    ///
    /// # Returns
    ///
    /// The attributes when all keys satisfy the crate's validation rules.
    ///
    /// # Errors
    ///
    /// Returns the deserializer's error for malformed data or a blank key.
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let entries = <BTreeMap<Arc<str>, Arc<str>> as serde::Deserialize>::deserialize(deserializer)?;
        let attributes = Self { entries };
        crate::validation::validate_attributes(&attributes).map_err(serde::de::Error::custom)?;
        Ok(attributes)
    }
}

impl OperationAttributes {
    /// Creates an empty attribute set.
    ///
    /// # Returns
    ///
    /// An attribute set with no entries.
    #[must_use]
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns one attribute value by key.
    ///
    /// # Parameters
    ///
    /// - `key`: The attribute key to look up.
    ///
    /// # Returns
    ///
    /// `Some(value)` when the key exists, or `None` when it does not.
    #[inline]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(AsRef::as_ref)
    }

    /// Returns all attributes in stable key order.
    ///
    /// # Returns
    ///
    /// A lazy iterator over key-value pairs in ascending key order.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> + '_ {
        self.entries.iter().map(|(key, value)| (key.as_ref(), value.as_ref()))
    }

    /// Returns whether no attributes are configured.
    ///
    /// # Returns
    ///
    /// `true` when the set is empty, otherwise `false`.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Inserts or replaces one attribute value.
    ///
    /// # Parameters
    ///
    /// - `key`: The key whose value should be inserted or replaced.
    /// - `value`: The value to associate with `key`.
    pub fn insert(&mut self, key: &str, value: &str) {
        drop(self.entries.insert(Arc::from(key), Arc::from(value)));
    }
}
