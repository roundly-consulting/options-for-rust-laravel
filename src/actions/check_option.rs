use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::authorization::Authorizer;
use crate::config::OptionsConfig;
use crate::error::OptionsError;
use crate::setting::OptionEntry;
use crate::storage;

/// Whether a value is stored for the option in a scope (a stored `null` counts), read from the
/// database (PHP: `BaseOption::isStored`).
#[derive(Debug, Clone)]
pub struct CheckOption {
    config: OptionsConfig,
}

impl CheckOption {
    /// The action under `config`.
    pub fn new(config: OptionsConfig) -> Self {
        Self { config }
    }

    /// Whether a live row exists.
    ///
    /// # Errors
    ///
    /// [`OptionsError::UnauthorizedRead`] when enforced and refused, or a database failure.
    pub async fn execute(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<bool, OptionsError> {
        Authorizer::new(self.config.clone()).read(option, owner).await?;
        storage::exists(option.key(), owner).await
    }
}
