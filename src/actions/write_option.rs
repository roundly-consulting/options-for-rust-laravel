use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::authorization::Authorizer;
use crate::config::OptionsConfig;
use crate::error::OptionsError;
use crate::observers::OptionObservers;
use crate::setting::OptionEntry;
use crate::storage;
use crate::store::StoredValue;

/// Stores an option's value in a scope: authorized, validated, cast, encrypted when the option
/// is, upserted, cached, then announced once the write commits (PHP: `BaseOption::storeValue`).
#[derive(Debug, Clone)]
pub struct WriteOption {
    config: OptionsConfig,
    observers: OptionObservers,
}

impl WriteOption {
    /// The action under `config`, telling `observers`.
    pub fn new(config: OptionsConfig, observers: OptionObservers) -> Self {
        Self { config, observers }
    }

    /// Stores `value` (JSON; `null` stores a `NULL` column).
    ///
    /// # Errors
    ///
    /// [`OptionsError::UnauthorizedWrite`], [`OptionsError::Invalid`] from the option's
    /// `validate`, [`OptionsError::InvalidValue`] for a value of the wrong type, or a storage
    /// failure.
    pub async fn execute(
        &self,
        option: &OptionEntry,
        value: Value,
        owner: Option<&ModelRef>,
    ) -> Result<(), OptionsError> {
        assert_writable(&self.config, option, &value, owner).await?;
        let stored = StoredValue::stored(storage::serialize(option, &value)?);
        storage::persist(option.key(), owner, stored.raw.clone()).await?;
        storage::written(&self.config, &self.observers, option, owner, stored).await
    }
}

/// The checks every write runs: authorization, then the option's `validate`.
pub(crate) async fn assert_writable(
    config: &OptionsConfig,
    option: &OptionEntry,
    value: &Value,
    owner: Option<&ModelRef>,
) -> Result<(), OptionsError> {
    Authorizer::new(config.clone()).write(option, owner).await?;
    option.validate(value.clone()).await
}
