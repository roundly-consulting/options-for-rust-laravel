//! Fluent handles on options: typed ([`OptionContext`]) and erased ([`OptionHandle`]), one
//! scope's options ([`PendingOptions`]), and the host-model trait ([`HasOptions`]). Every call
//! resolves [`options()`](crate::options) first, so a test's fake sees it.

use std::marker::PhantomData;

use laravel::model::Model;
use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};
use serde_json::Value;

use crate::data::OptionPayload;
use crate::error::OptionsError;
use crate::groups::{GroupEntry, PendingGroup};
use crate::setting::{OptionEntry, Setting};
use crate::value::{self, OptionValue};

/// The resolved API, its resolution error as an [`OptionsError`].
pub(crate) async fn api() -> Result<laravel::container::Inject<dyn crate::OptionsApi>, OptionsError> {
    Ok(crate::options().await?)
}

/// One typed option in one scope: `Theme::of(&team)`, `Theme::global()`.
#[derive(Debug, Clone)]
pub struct OptionContext<O> {
    owner: Option<ModelRef>,
    option: PhantomData<fn() -> O>,
}

impl<O: Setting> OptionContext<O> {
    /// The option in `owner`'s scope (global for `None`).
    pub fn new(owner: Option<ModelRef>) -> Self {
        Self {
            owner,
            option: PhantomData,
        }
    }

    /// The scope's owner.
    pub fn owner(&self) -> Option<&ModelRef> {
        self.owner.as_ref()
    }

    /// The value: the stored one, else the default; `None` for a stored `null` or no default.
    ///
    /// # Errors
    ///
    /// When the read fails or isn't authorized.
    pub async fn get(&self) -> Result<Option<O::Value>, OptionsError> {
        let json = api().await?.get(&O::entry(), self.owner.as_ref()).await?;
        value::from_json(&json)
    }

    /// Alias of [`get`](Self::get).
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get).
    pub async fn value(&self) -> Result<Option<O::Value>, OptionsError> {
        self.get().await
    }

    /// Stores a value.
    ///
    /// # Errors
    ///
    /// When the write fails, isn't authorized or doesn't validate.
    pub async fn set(&self, value: impl Into<O::Value>) -> Result<(), OptionsError> {
        let value: O::Value = value.into();
        api()
            .await?
            .set(&O::entry(), value::to_written_json(&value)?, self.owner.as_ref())
            .await
    }

    /// Stores `null`.
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub async fn set_null(&self) -> Result<(), OptionsError> {
        api().await?.set(&O::entry(), Value::Null, self.owner.as_ref()).await
    }

    /// Whether a value is stored in this scope.
    ///
    /// # Errors
    ///
    /// When the check fails or isn't authorized.
    pub async fn has(&self) -> Result<bool, OptionsError> {
        api().await?.has(&O::entry(), self.owner.as_ref()).await
    }

    /// Forgets the stored value.
    ///
    /// # Errors
    ///
    /// When the forget fails or isn't authorized.
    pub async fn forget(&self) -> Result<(), OptionsError> {
        api().await?.forget(&O::entry(), self.owner.as_ref()).await
    }

    /// Alias of [`forget`](Self::forget).
    ///
    /// # Errors
    ///
    /// As [`forget`](Self::forget).
    pub async fn reset(&self) -> Result<(), OptionsError> {
        self.forget().await
    }

    /// The stored value, or the callback's value stored and returned when none is.
    ///
    /// # Errors
    ///
    /// When the read or write fails.
    pub async fn remember<F, Fut>(&self, callback: F) -> Result<Option<O::Value>, OptionsError>
    where
        F: FnOnce() -> Fut + Send,
        Fut: Future<Output = O::Value> + Send,
    {
        let api = api().await?;
        let entry = O::entry();
        if !api.has(&entry, self.owner.as_ref()).await? {
            let value = callback().await;
            api.set_if_absent(&entry, value::to_written_json(&value)?, self.owner.as_ref())
                .await?;
        }
        value::from_json(&api.get(&entry, self.owner.as_ref()).await?)
    }

    /// The default value.
    pub fn default_value(&self) -> Option<O::Value> {
        O::default_value()
    }

    /// The key as words.
    pub fn readable(&self) -> String {
        O::readable()
    }

    /// The stored key.
    pub fn key(&self) -> &'static str {
        O::KEY
    }
}

/// One erased option in one scope, values as JSON: what string-keyed lookups return.
#[derive(Debug, Clone)]
pub struct OptionHandle {
    option: OptionEntry,
    owner: Option<ModelRef>,
}

impl OptionHandle {
    /// The option in `owner`'s scope.
    pub fn new(option: OptionEntry, owner: Option<ModelRef>) -> Self {
        Self { option, owner }
    }

    /// The option.
    pub fn entry(&self) -> OptionEntry {
        self.option
    }

    /// The value, as JSON.
    ///
    /// # Errors
    ///
    /// When the read fails or isn't authorized.
    pub async fn get(&self) -> Result<Value, OptionsError> {
        api().await?.get(&self.option, self.owner.as_ref()).await
    }

    /// Stores a JSON value.
    ///
    /// # Errors
    ///
    /// When the write fails, isn't authorized or doesn't validate.
    pub async fn set(&self, value: Value) -> Result<(), OptionsError> {
        api().await?.set(&self.option, value, self.owner.as_ref()).await
    }

    /// Whether a value is stored in this scope.
    ///
    /// # Errors
    ///
    /// When the check fails or isn't authorized.
    pub async fn has(&self) -> Result<bool, OptionsError> {
        api().await?.has(&self.option, self.owner.as_ref()).await
    }

    /// Forgets the stored value.
    ///
    /// # Errors
    ///
    /// When the forget fails or isn't authorized.
    pub async fn forget(&self) -> Result<(), OptionsError> {
        api().await?.forget(&self.option, self.owner.as_ref()).await
    }

    /// Alias of [`forget`](Self::forget).
    ///
    /// # Errors
    ///
    /// As [`forget`](Self::forget).
    pub async fn reset(&self) -> Result<(), OptionsError> {
        self.forget().await
    }

    /// The stored value, or `value` stored and returned when none is.
    ///
    /// # Errors
    ///
    /// When the read or write fails.
    pub async fn remember(&self, value: Value) -> Result<Value, OptionsError> {
        api().await?.remember(&self.option, value, self.owner.as_ref()).await
    }

    /// The default value, as JSON.
    pub fn default_value(&self) -> Value {
        self.option.default_value()
    }

    /// The key as words.
    pub fn readable(&self) -> String {
        self.option.readable()
    }

    /// The stored key.
    pub fn key(&self) -> &'static str {
        self.option.key()
    }
}

/// The options of one scope, by alias or key: `options().await?.for_owner(Some(team))`.
#[derive(Debug, Clone)]
pub struct PendingOptions {
    owner: Option<ModelRef>,
}

impl PendingOptions {
    /// The options of `owner`'s scope.
    pub fn new(owner: Option<ModelRef>) -> Self {
        Self { owner }
    }

    /// A typed option in this scope.
    pub fn setting<O: Setting>(&self) -> OptionContext<O> {
        OptionContext::new(self.owner.clone())
    }

    /// An option in this scope, by registered alias or key.
    ///
    /// # Errors
    ///
    /// [`OptionsError::InvalidOption`] when nothing is registered under it.
    pub async fn option(&self, option: &str) -> Result<OptionHandle, OptionsError> {
        Ok(OptionHandle::new(api().await?.resolve(option)?, self.owner.clone()))
    }

    /// An option's value, by alias or key.
    ///
    /// # Errors
    ///
    /// When the option isn't registered, or the read fails.
    pub async fn get(&self, option: &str) -> Result<Value, OptionsError> {
        self.option(option).await?.get().await
    }

    /// Stores an option's value, by alias or key.
    ///
    /// # Errors
    ///
    /// When the option isn't registered, or the write fails.
    pub async fn set(&self, option: &str, value: Value) -> Result<(), OptionsError> {
        self.option(option).await?.set(value).await
    }

    /// Whether an option is stored, by alias or key.
    ///
    /// # Errors
    ///
    /// When the option isn't registered, or the check fails.
    pub async fn has(&self, option: &str) -> Result<bool, OptionsError> {
        self.option(option).await?.has().await
    }

    /// Forgets an option, by alias or key.
    ///
    /// # Errors
    ///
    /// When the option isn't registered, or the forget fails.
    pub async fn forget(&self, option: &str) -> Result<(), OptionsError> {
        self.option(option).await?.forget().await
    }

    /// Alias of [`forget`](Self::forget), by alias or key.
    ///
    /// # Errors
    ///
    /// As [`forget`](Self::forget).
    pub async fn reset(&self, option: &str) -> Result<(), OptionsError> {
        self.forget(option).await
    }

    /// An option's stored value, or `value` stored and returned when none is, by alias or key.
    ///
    /// # Errors
    ///
    /// When the option isn't registered, or the read or write fails.
    pub async fn remember(&self, option: &str, value: Value) -> Result<Value, OptionsError> {
        self.option(option).await?.remember(value).await
    }

    /// Several values at once, keyed by the identifiers given.
    ///
    /// # Errors
    ///
    /// When an option isn't registered, or a read fails.
    pub async fn many(&self, options: &[&str]) -> Result<Vec<(String, Value)>, OptionsError> {
        let mut values = Vec::with_capacity(options.len());
        for option in options {
            values.push(((*option).to_owned(), self.get(option).await?));
        }
        Ok(values)
    }

    /// Writes several values at once, all or nothing, by alias or key.
    ///
    /// # Errors
    ///
    /// When an option isn't registered (before any write), or what the write fails with.
    pub async fn set_many<K: AsRef<str>>(
        &self,
        values: impl IntoIterator<Item = (K, Value)>,
    ) -> Result<(), OptionsError> {
        let api = api().await?;
        let mut writes = Vec::new();
        for (option, value) in values {
            writes.push((api.resolve(option.as_ref())?, value));
        }
        api.set_many(writes, self.owner.as_ref()).await
    }

    /// The scope's stored options as raw `(key, column value)` pairs.
    ///
    /// # Errors
    ///
    /// When the read fails.
    pub async fn all(&self) -> Result<Vec<(String, Option<String>)>, OptionsError> {
        api().await?.all(self.owner.as_ref()).await
    }

    /// The scope's stored options as payloads (only the global ones for the global scope).
    ///
    /// # Errors
    ///
    /// When the read fails.
    pub async fn export(&self) -> Result<Vec<OptionPayload>, OptionsError> {
        api().await?.export(self.owner.as_ref(), self.owner.is_none()).await
    }

    /// A setting group in this scope.
    pub fn group(&self, group: GroupEntry) -> PendingGroup {
        PendingGroup::new(group).for_owner(self.owner.clone())
    }
}

/// Options owned by a host model. Implement it on the model (`impl HasOptions for Team {}`) to
/// get `team.option::<Theme>()` and `team.options()`.
pub trait HasOptions: Model
where
    Self::Key: Into<RefKey>,
{
    /// The model as an option owner.
    fn option_owner(&self) -> ModelRef {
        ModelRef::of(self)
    }

    /// A typed option owned by this model.
    fn option<O: Setting>(&self) -> OptionContext<O> {
        OptionContext::new(Some(self.option_owner()))
    }

    /// This model's options, by alias or key.
    fn options(&self) -> PendingOptions {
        PendingOptions::new(Some(self.option_owner()))
    }

    /// A setting group owned by this model.
    fn option_group(&self, group: GroupEntry) -> PendingGroup {
        PendingGroup::new(group).for_owner(Some(self.option_owner()))
    }
}

/// The value a typed option holds for an erased JSON value (used by group pages).
///
/// # Errors
///
/// When the value isn't `T`.
pub fn typed<T: OptionValue>(json: &Value) -> Result<Option<T>, OptionsError> {
    value::from_json(json)
}
