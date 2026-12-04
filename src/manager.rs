use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::actions::{
    CheckOption, ExportOptions, FlushOptionsCache, ForgetOption, ImportOptions, ListOptions, ReadOption, WriteOption,
    WriteOptionIfAbsent, WriteOptions,
};
use crate::data::OptionPayload;
use crate::error::OptionsError;
use crate::observers::OptionObservers;
use crate::registry::OptionRegistry;
use crate::setting::OptionEntry;
use crate::{OptionsApi, OptionsConfig};

/// The package's API: thin methods that run an action each, under the running application's
/// settings. Bound as `dyn OptionsApi` and as itself by
/// [`OptionsServiceProvider`](crate::OptionsServiceProvider).
#[derive(Debug, Clone, Default)]
pub struct OptionsManager {
    registry: OptionRegistry,
    observers: OptionObservers,
}

impl OptionsManager {
    /// A manager over `registry` and `observers`.
    pub fn new(registry: OptionRegistry, observers: OptionObservers) -> Self {
        Self { registry, observers }
    }

    fn config() -> OptionsConfig {
        OptionsConfig::current()
    }
}

#[async_trait]
impl OptionsApi for OptionsManager {
    async fn get(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<Value, OptionsError> {
        ReadOption::new(Self::config()).execute(option, owner).await
    }

    async fn set(&self, option: &OptionEntry, value: Value, owner: Option<&ModelRef>) -> Result<(), OptionsError> {
        WriteOption::new(Self::config(), self.observers.clone())
            .execute(option, value, owner)
            .await
    }

    async fn set_if_absent(
        &self,
        option: &OptionEntry,
        value: Value,
        owner: Option<&ModelRef>,
    ) -> Result<(), OptionsError> {
        WriteOptionIfAbsent::new(Self::config(), self.observers.clone())
            .execute(option, value, owner)
            .await
    }

    async fn has(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<bool, OptionsError> {
        CheckOption::new(Self::config()).execute(option, owner).await
    }

    async fn forget(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<(), OptionsError> {
        ForgetOption::new(Self::config(), self.observers.clone())
            .execute(option, owner)
            .await
    }

    async fn set_many(&self, values: Vec<(OptionEntry, Value)>, owner: Option<&ModelRef>) -> Result<(), OptionsError> {
        WriteOptions::new(Self::config(), self.observers.clone())
            .execute(values, owner)
            .await
    }

    async fn all(&self, owner: Option<&ModelRef>) -> Result<Vec<(String, Option<String>)>, OptionsError> {
        ListOptions::new(Self::config(), self.registry.clone())
            .execute(owner)
            .await
    }

    async fn export(&self, owner: Option<&ModelRef>, global_only: bool) -> Result<Vec<OptionPayload>, OptionsError> {
        ExportOptions::new(Self::config(), self.registry.clone())
            .execute(owner, global_only)
            .await
    }

    async fn import(&self, payloads: Vec<OptionPayload>) -> Result<usize, OptionsError> {
        ImportOptions::new(Self::config(), self.registry.clone())
            .execute(payloads)
            .await
    }

    async fn flush_cache(&self) -> Result<(), OptionsError> {
        FlushOptionsCache::new(Self::config()).execute().await
    }

    fn registry(&self) -> &OptionRegistry {
        &self.registry
    }

    fn observers(&self) -> &OptionObservers {
        &self.observers
    }
}
