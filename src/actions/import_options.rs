use laravel::db;
use laravel::model::{create, update};

use crate::authorization::Authorizer;
use crate::config::OptionsConfig;
use crate::data::OptionPayload;
use crate::error::OptionsError;
use crate::models::StoredOption;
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
                let existing = StoredOption::query()
                    .filter(storage::for_owner(owner.as_ref())? & StoredOption::key.eq(payload.key.clone()))
                    .first()
                    .await?;
                match existing {
                    Some(mut row) => {
                        update!(row {
                            value: payload.value.clone(),
                            deleted_at: None,
                        })
                        .await?;
                    }
                    None => {
                        create!(StoredOption {
                            owner_type: owner.as_ref().map(|owner| owner.kind.clone()),
                            owner_id: owner.as_ref().map(storage::owner_key).transpose()?,
                            owner_scope: store::scope(owner.as_ref()),
                            key: payload.key.clone(),
                            value: payload.value.clone(),
                            meta: None,
                            deleted_at: None,
                        })
                        .await?;
                    }
                }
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
