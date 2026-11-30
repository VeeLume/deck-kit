//! Typed action settings.
//!
//! [`Settings`] is the bag of values a user configured for one button (Stream Deck
//! settings, Macro Deck parameters). `#[derive(ActionSettings)]` turns a struct into its
//! typed view, so an action reads `settings.parse::<MySettings>()` instead of picking
//! values out of a JSON map by hand.
//!
//! This module only reads values. How the configuration form is declared is a platform
//! matter: a property inspector on Stream Deck, `#[derive(ActionParams)]` on Macro Deck.

use serde_json::{Map, Value};

/// `#[derive(ActionSettings)]`.
pub use deck_macros::ActionSettings;

/// The values a user configured for one button, keyed by camelCase name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings(pub Map<String, Value>);

impl Settings {
    pub fn new(map: Map<String, Value>) -> Self {
        Self(map)
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }
    pub fn str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }
    /// A string value that is present and not empty.
    pub fn non_empty(&self, key: &str) -> Option<&str> {
        self.str(key).filter(|s| !s.is_empty())
    }
    /// Read `key` as `T`, accepting the loose encodings property inspectors produce
    /// (numbers and booleans sent as strings).
    pub fn value<T: SettingValue>(&self, key: &str) -> Option<T> {
        self.get(key).and_then(T::from_value)
    }
    /// Parse the whole map into a typed struct (see `#[derive(ActionSettings)]`).
    pub fn parse<T: ActionSettings>(&self) -> T {
        T::from_settings(self)
    }
}

impl From<&Map<String, Value>> for Settings {
    fn from(map: &Map<String, Value>) -> Self {
        Self(map.clone())
    }
}

impl From<Map<String, Value>> for Settings {
    fn from(map: Map<String, Value>) -> Self {
        Self(map)
    }
}

/// A type one setting can be read as.
pub trait SettingValue: Sized {
    fn from_value(v: &Value) -> Option<Self>;
}

impl SettingValue for String {
    fn from_value(v: &Value) -> Option<Self> {
        v.as_str().map(str::to_string)
    }
}

impl SettingValue for bool {
    fn from_value(v: &Value) -> Option<Self> {
        match v {
            Value::Bool(b) => Some(*b),
            Value::String(s) => s.parse().ok(),
            _ => None,
        }
    }
}

impl SettingValue for std::path::PathBuf {
    fn from_value(v: &Value) -> Option<Self> {
        v.as_str().filter(|s| !s.is_empty()).map(Into::into)
    }
}

macro_rules! number_setting {
    ($($t:ty => $as:ident),*) => {$(
        impl SettingValue for $t {
            fn from_value(v: &Value) -> Option<Self> {
                match v {
                    Value::Number(n) => n
                        .$as()
                        .and_then(|x| <$t>::try_from(x).ok())
                        // An integer field fed `3.0` by a slider.
                        .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as $t)),
                    Value::String(s) => s.trim().parse().ok(),
                    _ => None,
                }
            }
        }
    )*};
}
number_setting!(u8 => as_u64, u16 => as_u64, u32 => as_u64, u64 => as_u64,
                i32 => as_i64, i64 => as_i64);

impl SettingValue for f64 {
    fn from_value(v: &Value) -> Option<Self> {
        match v {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
}

impl<T: SettingValue> SettingValue for Option<T> {
    fn from_value(v: &Value) -> Option<Self> {
        Some(T::from_value(v))
    }
}

/// A typed view of [`Settings`], normally generated with `#[derive(ActionSettings)]`.
pub trait ActionSettings: Sized {
    /// Read every field; a missing or malformed value takes its default.
    fn from_settings(settings: &Settings) -> Self;
}
