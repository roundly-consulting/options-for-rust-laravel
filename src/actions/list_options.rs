use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::authorization::Authorizer;
use crate::config::OptionsConfig;
use crate::data::OptionPayload;
use crate::error::OptionsError;
use crate::models::StoredOption;
use crate::registry::OptionRegistry;
use crate::storage;

/// Every stored option of a scope as raw `(key, column value)` pairs, in insertion order. With
/// authorization enforced, only registered options the actor may read are included: a stored
/// key no registered option answers for can't be checked, so it is left out (PHP:
/// `OptionsManager::all`).
#[derive(Debug, Clone)]
pub struct ListOptions {
    config: OptionsConfig,
    registry: OptionRegistry,
}

impl ListOptions {
    /// The action under `config`, checking against `registry`.
    pub fn new(config: OptionsConfig, registry: OptionRegistry) -> Self {
        Self { config, registry }
    }

    /// The scope's stored values.
    ///
    /// # Errors
    ///
    /// A database failure, or an owner with a non-integer key.
    pub async fn execute(&self, owner: Option<&ModelRef>) -> Result<Vec<(String, Option<String>)>, OptionsError> {
        let rows = StoredOption::query()
            .filter(storage::for_owner(owner)? & StoredOption::deleted_at.is_null())
            .order_by(StoredOption::id.asc())
            .get()
            .await?;
        let authorizer = Authorizer::new(self.config.clone());
        let mut values = Vec::new();
        for row in rows {
            if authorizer.enforcing() {
                let Some(option) = self.registry.for_key(&row.key) else {
                    continue;
                };
                if !authorizer.allows_read(&option, owner).await {
                    continue;
                }
            }
            values.push((row.key, row.value));
        }
        Ok(values)
    }
}

/// The payload of a row.
pub(crate) fn payload_of(row: StoredOption) -> OptionPayload {
    let owner = row.owner();
    OptionPayload::scoped(row.key, row.value, owner.as_ref())
}
