// @author kongweiguang
#![deny(unsafe_code)]

//! Typed context values and deterministic enablement predicates.

use core::fmt;
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

/// A scalar value supported by the deterministic context store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextValue {
    /// A true or false state.
    Bool(bool),
    /// A signed integer state.
    Integer(i64),
    /// An owned UTF-8 state value.
    Text(Arc<str>),
}

/// Converts a context value to and from one statically typed key type.
pub trait ContextValueType: Clone + Send + Sync + 'static {
    /// Converts the typed value into its store representation.
    fn into_context_value(self) -> ContextValue;

    /// Reads this type from a stored value, returning `None` on a type mismatch.
    fn from_context_value(value: &ContextValue) -> Option<Self>;
}

impl ContextValueType for bool {
    /// Converts a boolean to the context store representation.
    fn into_context_value(self) -> ContextValue {
        ContextValue::Bool(self)
    }

    /// Reads a boolean context value.
    fn from_context_value(value: &ContextValue) -> Option<Self> {
        match value {
            ContextValue::Bool(value) => Some(*value),
            _ => None,
        }
    }
}

impl ContextValueType for i64 {
    /// Converts an integer to the context store representation.
    fn into_context_value(self) -> ContextValue {
        ContextValue::Integer(self)
    }

    /// Reads an integer context value.
    fn from_context_value(value: &ContextValue) -> Option<Self> {
        match value {
            ContextValue::Integer(value) => Some(*value),
            _ => None,
        }
    }
}

impl ContextValueType for String {
    /// Converts a string to the context store representation.
    fn into_context_value(self) -> ContextValue {
        ContextValue::Text(Arc::from(self))
    }

    /// Reads an owned string context value.
    fn from_context_value(value: &ContextValue) -> Option<Self> {
        match value {
            ContextValue::Text(value) => Some(value.to_string()),
            _ => None,
        }
    }
}

/// A typed key whose name is the stable identity within a context store.
pub struct ContextKey<T> {
    name: String,
    marker: PhantomData<fn() -> T>,
}

impl<T> Clone for ContextKey<T> {
    /// Clones the key name while preserving its static value type.
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            marker: PhantomData,
        }
    }
}

impl<T> fmt::Debug for ContextKey<T> {
    /// Formats the key name without requiring the value type to implement `Debug`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("ContextKey")
            .field(&self.name)
            .finish()
    }
}

impl<T> ContextKey<T> {
    /// Creates a typed key; callers should use one stable spelling per context fact.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            marker: PhantomData,
        }
    }

    /// Returns the stable key spelling.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// A deterministic predicate over context values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextPredicate {
    /// The named key equals the expected typed value.
    Equals(String, ContextValue),
    /// The named key has any value.
    Present(String),
    /// Inverts one nested predicate.
    Not(Box<Self>),
    /// Requires every child predicate to match in listed order.
    All(Vec<Self>),
    /// Requires at least one child predicate to match in listed order.
    Any(Vec<Self>),
}

/// A typed context key store with stable key ordering and evaluation semantics.
#[derive(Clone, Debug, Default)]
pub struct ContextKeyService {
    values: BTreeMap<String, ContextValue>,
}

impl ContextKeyService {
    /// Stores a typed value, replacing any prior value under the same key name.
    pub fn set<T: ContextValueType>(&mut self, key: &ContextKey<T>, value: T) {
        self.values
            .insert(key.name.clone(), value.into_context_value());
    }

    /// Returns a typed value when the key exists and its stored type matches.
    #[must_use]
    pub fn get<T: ContextValueType>(&self, key: &ContextKey<T>) -> Option<T> {
        self.values.get(&key.name).and_then(T::from_context_value)
    }

    /// Removes a key and reports whether a value was present.
    pub fn remove<T>(&mut self, key: &ContextKey<T>) -> bool {
        self.values.remove(&key.name).is_some()
    }

    /// Evaluates a predicate in stable tree order without callbacks or ambient state.
    #[must_use]
    pub fn evaluate(&self, predicate: &ContextPredicate) -> bool {
        match predicate {
            ContextPredicate::Equals(key, expected) => self.values.get(key) == Some(expected),
            ContextPredicate::Present(key) => self.values.contains_key(key),
            ContextPredicate::Not(child) => !self.evaluate(child),
            ContextPredicate::All(children) => children.iter().all(|child| self.evaluate(child)),
            ContextPredicate::Any(children) => children.iter().any(|child| self.evaluate(child)),
        }
    }
}

/// Builds a predicate from a typed key and expected value.
#[must_use]
pub fn equals<T: ContextValueType>(key: &ContextKey<T>, value: T) -> ContextPredicate {
    ContextPredicate::Equals(key.name.clone(), value.into_context_value())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms typed reads and deterministic composed predicate results.
    #[test]
    fn typed_values_and_predicates_are_deterministic() {
        let editable = ContextKey::<bool>::new("editor.editable");
        let line = ContextKey::<i64>::new("editor.line");
        let mut store = ContextKeyService::default();
        store.set(&editable, true);
        store.set(&line, 12);
        let predicate = ContextPredicate::All(vec![
            equals(&editable, true),
            ContextPredicate::Not(Box::new(equals(&line, 0))),
        ]);
        assert_eq!(store.get(&editable), Some(true));
        assert!(store.evaluate(&predicate));
        assert_eq!(store.evaluate(&predicate), store.evaluate(&predicate));
    }
}
