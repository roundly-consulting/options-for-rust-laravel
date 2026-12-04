use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::config::OptionsConfig;
use crate::error::OptionsError;
use crate::observers::OptionObservers;
use crate::setting::OptionEntry;
use crate::storage;

use super::WriteOption;
use super::write_option::assert_writable;

/// Writes several options at once, all or nothing: every value is authorized and validated
/// before the first write, and the writes share a transaction (PHP: `OptionsManager::setMany`).
#[derive(Debug, Clone)]
pub struct WriteOptions {
    config: OptionsConfig,
    write: WriteOption,
}

impl WriteOptions {
    /// The action under `config`, telling `observers`.
    pub fn new(config: OptionsConfig, observers: OptionObservers) -> Self {
        Self {
            write: WriteOption::new(config.clone(), observers),
            config,
        }
    }

    /// Writes the values.
    ///
    /// # Errors
    ///
    /// The first check or write that fails; nothing is stored then.
    pub async fn execute(
        &self,
        values: Vec<(OptionEntry, Value)>,
        owner: Option<&ModelRef>,
    ) -> Result<(), OptionsError> {
        for (option, value) in &values {
            assert_writable(&self.config, option, value, owner).await?;
        }
        let result = storage::transaction(async || {
            for (option, value) in &values {
                self.write.execute(option, value.clone(), owner).await?;
            }
            Ok(())
        })
        .await;
        if result.is_err() {
            // The rows rolled back, but the caches may already hold the new values.
            for (option, _) in &values {
                storage::forget_cached(&self.config, option.key(), owner).await?;
            }
        }
        result
    }
}
