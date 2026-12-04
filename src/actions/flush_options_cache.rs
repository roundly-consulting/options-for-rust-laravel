use crate::config::OptionsConfig;
use crate::error::OptionsError;
use crate::store::{Memo, OptionStore};

/// Empties the in-request memo and the persistent option cache (a new cache generation).
#[derive(Debug, Clone)]
pub struct FlushOptionsCache {
    config: OptionsConfig,
}

impl FlushOptionsCache {
    /// The action under `config`.
    pub fn new(config: OptionsConfig) -> Self {
        Self { config }
    }

    /// Flushes both layers.
    ///
    /// # Errors
    ///
    /// A cache store failure.
    pub async fn execute(&self) -> Result<(), OptionsError> {
        OptionStore::new(self.config.clone()).flush().await?;
        Memo::current().await.flush();
        Ok(())
    }
}
