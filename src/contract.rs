use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::data::OptionPayload;
use crate::error::OptionsError;
use crate::groups::{GroupEntry, PendingGroup};
use crate::handles::{OptionHandle, PendingOptions};
use crate::observers::{Observer, OptionObservers};
use crate::registry::OptionRegistry;
use crate::setting::OptionEntry;

/// Everything the package offers an application: the PHP twin's `Options` facade. Values cross
/// it as JSON in the option's type; the typed handles ([`Setting::of`](crate::Setting::of),
/// [`HasOptions`](crate::HasOptions)) convert for you.
///
/// Every value operation, from any handle, ends in one of these methods, so a test's
/// [`OptionsFake`](crate::OptionsFake) sees them all.
#[async_trait]
pub trait OptionsApi: Send + Sync {
    /// The option's value in `owner`'s scope (global for `None`): the stored value cast to its
    /// type, or its default.
    async fn get(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<Value, OptionsError>;

    /// Stores `value` for the option in the scope.
    async fn set(&self, option: &OptionEntry, value: Value, owner: Option<&ModelRef>) -> Result<(), OptionsError>;

    /// Stores `value` unless a value is stored by now (the write behind `remember`).
    async fn set_if_absent(
        &self,
        option: &OptionEntry,
        value: Value,
        owner: Option<&ModelRef>,
    ) -> Result<(), OptionsError>;

    /// Whether a value is stored for the option in the scope.
    async fn has(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<bool, OptionsError>;

    /// Forgets the stored value, so reads return the default again.
    async fn forget(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<(), OptionsError>;

    /// Writes several options at once, all or nothing.
    async fn set_many(&self, values: Vec<(OptionEntry, Value)>, owner: Option<&ModelRef>) -> Result<(), OptionsError>;

    /// Every stored option of the scope as raw `(key, column value)` pairs.
    async fn all(&self, owner: Option<&ModelRef>) -> Result<Vec<(String, Option<String>)>, OptionsError>;

    /// Stored options as raw payloads: the owner's, or everything (only the global ones with
    /// `global_only`) without one.
    async fn export(&self, owner: Option<&ModelRef>, global_only: bool) -> Result<Vec<OptionPayload>, OptionsError>;

    /// Upserts exported payloads; returns how many.
    async fn import(&self, payloads: Vec<OptionPayload>) -> Result<usize, OptionsError>;

    /// Flushes the in-request and persistent option caches.
    async fn flush_cache(&self) -> Result<(), OptionsError>;

    /// The registered options, groups and owner models.
    fn registry(&self) -> &OptionRegistry;

    /// The registered observers.
    fn observers(&self) -> &OptionObservers;
}

impl dyn OptionsApi {
    /// Registers `entry` under `alias` at runtime (PHP: `Options::register`).
    pub fn register(&self, alias: impl Into<String>, entry: OptionEntry) {
        self.registry().register(alias, entry);
    }

    /// Every alias with its option, in registration order.
    pub fn registered(&self) -> Vec<(String, OptionEntry)> {
        self.registry().registered()
    }

    /// The option an alias or option key names.
    ///
    /// # Errors
    ///
    /// [`OptionsError::InvalidOption`] when none does.
    pub fn resolve(&self, option: &str) -> Result<OptionEntry, OptionsError> {
        self.registry().resolve(option)
    }

    /// A handle on the options of `owner`'s scope (global for `None`).
    pub fn for_owner(&self, owner: Option<ModelRef>) -> PendingOptions {
        PendingOptions::new(owner)
    }

    /// A handle on one global option, by alias or key.
    ///
    /// # Errors
    ///
    /// [`OptionsError::InvalidOption`] when nothing is registered under it.
    pub fn option(&self, option: &str) -> Result<OptionHandle, OptionsError> {
        Ok(OptionHandle::new(self.resolve(option)?, None))
    }

    /// A handle on a setting group, by registered alias.
    ///
    /// # Errors
    ///
    /// [`OptionsError::InvalidGroup`] when no group is registered under it.
    pub fn group_named(&self, group: &str) -> Result<PendingGroup, OptionsError> {
        Ok(PendingGroup::new(self.registry().resolve_group(group)?))
    }

    /// A handle on a setting group.
    pub fn group(&self, group: GroupEntry) -> PendingGroup {
        PendingGroup::new(group)
    }

    /// Several options' values at once, in the order given.
    ///
    /// # Errors
    ///
    /// The first read that fails.
    pub async fn many(
        &self,
        options: &[OptionEntry],
        owner: Option<&ModelRef>,
    ) -> Result<Vec<(String, Value)>, OptionsError> {
        let mut values = Vec::with_capacity(options.len());
        for option in options {
            values.push((option.key().to_owned(), self.get(option, owner).await?));
        }
        Ok(values)
    }

    /// The stored value, or `value` stored and returned when none is (PHP: `remember`). When
    /// another caller stores first, every caller returns that one stored value.
    ///
    /// # Errors
    ///
    /// What the read or write fails with.
    pub async fn remember(
        &self,
        option: &OptionEntry,
        value: Value,
        owner: Option<&ModelRef>,
    ) -> Result<Value, OptionsError> {
        if !self.has(option, owner).await? {
            self.set_if_absent(option, value, owner).await?;
        }
        self.get(option, owner).await
    }

    /// Alias of [`forget`](OptionsApi::forget).
    ///
    /// # Errors
    ///
    /// What the forget fails with.
    pub async fn reset(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<(), OptionsError> {
        self.forget(option, owner).await
    }

    /// [`export`](OptionsApi::export) as the PHP twin's JSON array of
    /// `{key, value, owner_type, owner_id}` rows.
    ///
    /// # Errors
    ///
    /// What the export fails with.
    pub async fn export_json(&self, owner: Option<&ModelRef>, global_only: bool) -> Result<String, OptionsError> {
        Ok(OptionPayload::list_to_json(&self.export(owner, global_only).await?))
    }

    /// Imports a JSON export.
    ///
    /// # Errors
    ///
    /// [`OptionsError::InvalidPayload`] for a malformed export, or what the import fails with.
    pub async fn import_json(&self, json: &str) -> Result<usize, OptionsError> {
        self.import(OptionPayload::list_from_json(json)?).await
    }

    /// Adds an observer for the option, run whenever it is set or forgotten.
    pub fn observe(&self, option: &OptionEntry, observer: Observer) {
        self.observers().observe(option.key(), observer);
    }

    /// Removes the option's observers.
    pub fn forget_observers(&self, option: &OptionEntry) {
        self.observers().forget(option.key());
    }

    /// Removes every observer.
    pub fn flush_observers(&self) {
        self.observers().flush();
    }
}
