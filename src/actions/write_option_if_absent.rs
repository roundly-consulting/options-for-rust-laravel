use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::config::OptionsConfig;
use crate::error::OptionsError;
use crate::observers::OptionObservers;
use crate::setting::OptionEntry;
use crate::storage;
use crate::store::{self, Memo, StoredValue};

use super::write_option::assert_writable;

/// Stores a value only if none is stored by now: the write behind `remember`. When another
/// caller stored one first, its value is what this request reads next, never this one (PHP:
/// `BaseOption::storeValueIfAbsent`).
#[derive(Debug, Clone)]
pub struct WriteOptionIfAbsent {
    config: OptionsConfig,
    observers: OptionObservers,
}

impl WriteOptionIfAbsent {
    /// The action under `config`, telling `observers`.
    pub fn new(config: OptionsConfig, observers: OptionObservers) -> Self {
        Self { config, observers }
    }

    /// Stores `value` unless the scope already holds a value.
    ///
    /// # Errors
    ///
    /// As [`WriteOption`](super::WriteOption).
    pub async fn execute(
        &self,
        option: &OptionEntry,
        value: Value,
        owner: Option<&ModelRef>,
    ) -> Result<(), OptionsError> {
        assert_writable(&self.config, option, &value, owner).await?;
        let stored = StoredValue::stored(storage::serialize(option, &value)?);
        if let Some(winner) = storage::insert_if_absent(option.key(), owner, stored.raw.clone()).await? {
            Memo::current()
                .await
                .put(&store::fingerprint(option.key(), owner), storage::stored_of(&winner));
            return Ok(());
        }
        storage::written(&self.config, &self.observers, option, owner, stored).await
    }
}
