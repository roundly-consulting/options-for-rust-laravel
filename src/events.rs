//! The events options dispatch, with the PHP twin's names and fields. `OptionSet` and
//! `OptionForgotten` follow `OPTIONS_EVENTS_ENABLED`; `OptionResolved` (every read) also needs
//! `OPTIONS_EVENTS_RESOLVED`.

use laravel::event::Event;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

/// A value was stored (after the transaction commits).
#[derive(Debug, Clone, Event)]
pub struct OptionSet {
    /// The option key.
    pub key: String,
    /// The stored value as a read returns it (JSON).
    pub value: Value,
    /// The owner, or `None` for the global scope.
    pub owner: Option<ModelRef>,
}

/// A stored value was forgotten (after the transaction commits).
#[derive(Debug, Clone, Event)]
pub struct OptionForgotten {
    /// The option key.
    pub key: String,
    /// The owner, or `None` for the global scope.
    pub owner: Option<ModelRef>,
}

/// A value was read.
#[derive(Debug, Clone, Event)]
pub struct OptionResolved {
    /// The option key.
    pub key: String,
    /// The value the read returned (JSON).
    pub value: Value,
    /// The owner, or `None` for the global scope.
    pub owner: Option<ModelRef>,
}
