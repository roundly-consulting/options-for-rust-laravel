use laravel::db;

use crate::authorization::Authorizer;
use crate::config::OptionsConfig;
use crate::data::OptionPayload;
use crate::error::OptionsError;
use crate::registry::OptionRegistry;
use crate::storage;
use crate::store::{self, Memo, OptionStore, StoredValue};

/// Upserts exported options by scope and key, reviving forgotten rows, in one transaction.
/// With authorization enforced, every row must be writable by the actor, or nothing is
/// imported (PHP: `ImportOptionsAction`).
#[derive(Debug, Clone)]
pub struct ImportOptions {
    config: OptionsConfig,
    registry: OptionRegistry,
}

impl ImportOptions {
    /// The action under `config`, checking against `registry`.
    pub fn new(config: OptionsConfig, registry: OptionRegistry) -> Self {
        Self { config, registry }
    }

    /// Imports the payloads; returns how many.
    ///
    /// # Errors
    ///
    /// [`OptionsError::UnauthorizedWrite`], [`OptionsError::InvalidOwner`] for an owner key
    /// that isn't an integer, or a database failure (nothing is imported then).
    pub async fn execute(&self, payloads: Vec<OptionPayload>) -> Result<usize, OptionsError> {
        Authorizer::new(self.config.clone())
            .authorize_import(&self.registry, &payloads)
            .await?;
        for payload in &payloads {
            if let Some(owner) = payload.owner() {
                storage::owner_key(&owner)?;
            }
        }
        let cache = OptionStore::new(self.config.clone());
        let memo = Memo::current().await;
        let result = storage::transaction(async || {
            for payload in &payloads {
                let owner = payload.owner();
                // An upsert that survives a concurrent first write of the same key (PHP:
                // `updateOrCreate`, which goes through `createOrFirst`).
                storage::persist(&payload.key, owner.as_ref(), payload.value.clone()).await?;
                // Like a write: this request reads the imported value at once; the shared
                // entry is dropped now and refilled once the import commits.
                let fingerprint = store::fingerprint(&payload.key, owner.as_ref());
                let stored = StoredValue::stored(payload.value.clone());
                memo.put(&fingerprint, stored.clone());
                cache.forget(&fingerprint).await?;
                let cache = cache.clone();
                db::after_commit(move || async move { cache.put(&fingerprint, &stored).await }).await?;
            }
            Ok(payloads.len())
        })
        .await;
        if result.is_err() {
            // Rolled back: what this request memoised for the import never happened.
            memo.flush();
        }
        result
    }
}
