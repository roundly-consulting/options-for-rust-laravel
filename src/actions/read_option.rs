use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::authorization::Authorizer;
use crate::config::OptionsConfig;
use crate::error::OptionsError;
use crate::setting::OptionEntry;
use crate::storage;

/// Reads an option's value in a scope: the stored value cast to the option's type, or its
/// default when nothing is stored (PHP: `BaseOption::loadValue`).
#[derive(Debug, Clone)]
pub struct ReadOption {
    config: OptionsConfig,
}

impl ReadOption {
    /// The action under `config`.
    pub fn new(config: OptionsConfig) -> Self {
        Self { config }
    }

    /// The value, as JSON.
    ///
    /// # Errors
    ///
    /// [`OptionsError::UnauthorizedRead`] when enforced and refused; a storage, cache or
    /// decryption failure.
    pub async fn execute(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<Value, OptionsError> {
        Authorizer::new(self.config.clone()).read(option, owner).await?;
        let stored = storage::stored_value(&self.config, option.key(), owner).await?;
        let value = storage::hydrate(option, &stored)?;
        storage::resolved(&self.config, option, owner, &value).await?;
        Ok(value)
    }
}
