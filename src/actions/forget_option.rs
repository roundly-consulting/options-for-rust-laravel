use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::authorization::Authorizer;
use crate::config::OptionsConfig;
use crate::error::OptionsError;
use crate::observers::OptionObservers;
use crate::setting::OptionEntry;
use crate::storage;

/// Forgets the stored value in a scope, so reads return the default again: the row is trashed
/// (`deleted_at`) and the next write revives it (PHP: `BaseOption::deleteValue`).
#[derive(Debug, Clone)]
pub struct ForgetOption {
    config: OptionsConfig,
    observers: OptionObservers,
}

impl ForgetOption {
    /// The action under `config`, telling `observers`.
    pub fn new(config: OptionsConfig, observers: OptionObservers) -> Self {
        Self { config, observers }
    }

    /// Forgets the value.
    ///
    /// # Errors
    ///
    /// [`OptionsError::UnauthorizedWrite`] when enforced and refused, or a storage failure.
    pub async fn execute(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<(), OptionsError> {
        Authorizer::new(self.config.clone()).write(option, owner).await?;
        storage::trash(option.key(), owner).await?;
        storage::forgotten(&self.config, &self.observers, option, owner).await
    }
}
