use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::authorization::Authorizer;
use crate::config::OptionsConfig;
use crate::data::OptionPayload;
use crate::error::OptionsError;
use crate::models::StoredOption;
use crate::registry::OptionRegistry;
use crate::storage;

use super::list_options::payload_of;

/// Stored options as raw payloads, encrypted values still encrypted. With an owner: that
/// owner's; without: everything, or only the global ones with `global_only`. With
/// authorization enforced, only what the actor may read (PHP: `ExportOptionsAction`).
#[derive(Debug, Clone)]
pub struct ExportOptions {
    config: OptionsConfig,
    registry: OptionRegistry,
}

impl ExportOptions {
    /// The action under `config`, checking against `registry`.
    pub fn new(config: OptionsConfig, registry: OptionRegistry) -> Self {
        Self { config, registry }
    }

    /// The payloads, in insertion order.
    ///
    /// # Errors
    ///
    /// A database failure.
    pub async fn execute(
        &self,
        owner: Option<&ModelRef>,
        global_only: bool,
    ) -> Result<Vec<OptionPayload>, OptionsError> {
        let mut query = StoredOption::query().filter(StoredOption::deleted_at.is_null());
        if owner.is_some() || global_only {
            query = query.filter(storage::for_owner(owner)?);
        }
        let rows = query.order_by(StoredOption::id.asc()).get().await?;
        let payloads = rows.into_iter().map(payload_of).collect();
        Authorizer::new(self.config.clone())
            .readable_payloads(&self.registry, payloads)
            .await
    }
}
