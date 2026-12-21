//! The context keys an extension sets: named facts that `when` expressions test.
//!
//! An extension names a key without its own id; the application stores it under
//! `<extension-id>.<name>`. An extension therefore cannot write another extension's key
//! or any `host.*` key, because it never spells the prefix.

use std::collections::BTreeMap;

use crate::when::Value;

/// Most keys one extension keeps.
const MAX_KEYS: usize = 64;
const MAX_NAME: usize = 64;
const MAX_TEXT: usize = 256;

#[derive(Default)]
pub struct Keys {
    keys: BTreeMap<String, Value>,
    dirty: bool,
}

impl Keys {
    /// Set or replace `name`. A refused value leaves the earlier one as it was.
    pub fn set(&mut self, name: &str, value: Value) -> Result<(), String> {
        check_name(name)?;
        match &value {
            Value::Number(number) if !number.is_finite() => {
                return Err("a context key number is finite".into());
            }
            Value::Text(text) if text.len() > MAX_TEXT || text.contains('\0') => {
                return Err(format!("a context key text is at most {MAX_TEXT} bytes"));
            }
            _ => {}
        }
        if !self.keys.contains_key(name) && self.keys.len() >= MAX_KEYS {
            return Err("too many context keys".into());
        }
        if self.keys.get(name) != Some(&value) {
            self.keys.insert(name.to_owned(), value);
            self.dirty = true;
        }
        Ok(())
    }

    pub fn clear(&mut self, name: &str) -> Result<(), String> {
        check_name(name)?;
        if self.keys.remove(name).is_some() {
            self.dirty = true;
        }
        Ok(())
    }

    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// Every key now, once after a change.
    pub fn take(&mut self) -> Option<Vec<(String, Value)>> {
        std::mem::take(&mut self.dirty).then(|| {
            self.keys
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect()
        })
    }
}

/// A name is words of ASCII letters, digits, `_` and `-` joined by dots. It cannot start
/// a word with a digit or dash, so it cannot be mistaken for a number or an operator.
fn check_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= MAX_NAME
        && name.split('.').all(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        });
    if valid {
        Ok(())
    } else {
        Err("a context key name is dot-separated words of letters, digits, `_` and `-`".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_replaced_by_name_and_only_a_change_is_taken() {
        let mut keys = Keys::default();
        assert!(keys.take().is_none());
        keys.set("busy", Value::Bool(true)).unwrap();
        keys.set("busy", Value::Bool(false)).unwrap();
        assert_eq!(
            keys.take().unwrap(),
            [("busy".to_owned(), Value::Bool(false))]
        );
        keys.set("busy", Value::Bool(false)).unwrap();
        assert!(!keys.dirty(), "the same value is no change");
        keys.clear("busy").unwrap();
        assert!(keys.take().unwrap().is_empty());
    }

    #[test]
    fn a_name_that_could_reach_another_namespace_or_confuse_the_parser_is_refused() {
        let mut keys = Keys::default();
        for bad in ["", ".a", "a.", "a..b", "1a", "-a", "a b", "a/b", "host:x"] {
            assert!(keys.set(bad, Value::Bool(true)).is_err(), "{bad:?}");
        }
        assert!(keys.set(&"a".repeat(65), Value::Bool(true)).is_err());
        assert!(keys.set("session.state", Value::Bool(true)).is_ok());
    }

    #[test]
    fn values_and_the_key_count_are_bounded_and_a_refusal_keeps_the_earlier_value() {
        let mut keys = Keys::default();
        keys.set("mode", Value::Text("a".into())).unwrap();
        keys.take();
        assert!(keys.set("mode", Value::Text("x".repeat(257))).is_err());
        assert!(keys.set("mode", Value::Number(f64::NAN)).is_err());
        assert!(!keys.dirty());
        for index in 1..MAX_KEYS {
            keys.set(&format!("k{index}"), Value::Bool(true)).unwrap();
        }
        assert!(keys.set("one-more", Value::Bool(true)).is_err());
        assert!(
            keys.set("k1", Value::Bool(false)).is_ok(),
            "replacing is free"
        );
    }
}
