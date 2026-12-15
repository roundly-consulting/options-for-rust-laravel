use std::sync::{Mutex, PoisonError};

use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::OptionsApi;
use crate::authorization::Authorizer;
use crate::config::OptionsConfig;
use crate::data::{OptionChange, OptionChangeType, OptionPayload};
use crate::error::OptionsError;
use crate::observers::OptionObservers;
use crate::registry::OptionRegistry;
use crate::setting::OptionEntry;
use crate::storage;
use crate::store::{self, StoredValue};

/// A recorded write.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedSet {
    /// The option key.
    pub key: String,
    /// The value as given.
    pub value: Value,
    /// The owner, or `None` for the global scope.
    pub owner: Option<ModelRef>,
}

/// A recorded forget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedForget {
    /// The option key.
    pub key: String,
    /// The owner, or `None` for the global scope.
    pub owner: Option<ModelRef>,
}

/// One scope's values: key → column value, in the order of their first write (the real
/// manager lists by row id). A forgotten key keeps its place, trashed, and a later write
/// revives it there, as a soft-deleted row keeps its id.
#[derive(Debug, Default)]
struct ScopeValues(Vec<(String, Option<String>, bool)>);

impl ScopeValues {
    fn get(&self, key: &str) -> Option<&Option<String>> {
        self.iter().find(|(stored, _)| *stored == key).map(|(_, raw)| raw)
    }

    fn insert(&mut self, key: String, raw: Option<String>) {
        match self.0.iter_mut().find(|(stored, _, _)| *stored == key) {
            Some(slot) => {
                slot.1 = raw;
                slot.2 = true;
            }
            None => self.0.push((key, raw, true)),
        }
    }

    fn remove(&mut self, key: &str) {
        if let Some(slot) = self.0.iter_mut().find(|(stored, _, _)| stored == key) {
            slot.2 = false;
        }
    }

    fn iter(&self) -> impl Iterator<Item = (&String, &Option<String>)> {
        self.0
            .iter()
            .filter(|(_, _, live)| *live)
            .map(|(key, raw, _)| (key, raw))
    }
}

/// One scope: its token (so `5` and `"05"` are one owner, as in the database), the owner as
/// first written, and its values.
#[derive(Debug)]
struct Scope {
    token: String,
    owner: Option<ModelRef>,
    values: ScopeValues,
}

/// A predicate over one import's payloads.
pub type ImportCheck<'a> = &'a dyn Fn(&[OptionPayload]) -> bool;

#[derive(Debug, Default)]
struct State {
    // Scopes in the order of their first write.
    store: Vec<Scope>,
    sets: Vec<RecordedSet>,
    forgotten: Vec<RecordedForget>,
    imports: Vec<Vec<OptionPayload>>,
}

impl State {
    fn scope(&self, owner: Option<&ModelRef>) -> Option<&ScopeValues> {
        let token = store::scope(owner);
        self.store
            .iter()
            .find(|scope| scope.token == token)
            .map(|scope| &scope.values)
    }

    fn scope_mut(&mut self, owner: Option<&ModelRef>) -> &mut ScopeValues {
        let token = store::scope(owner);
        let position = if let Some(position) = self.store.iter().position(|scope| scope.token == token) {
            position
        } else {
            self.store.push(Scope {
                token,
                owner: owner.cloned(),
                values: ScopeValues::default(),
            });
            self.store.len() - 1
        };
        // In bounds: found above, or just pushed.
        &mut self.store[position].values
    }
}

/// A test double for the package's API, the PHP twin's `OptionsFake`: values live in memory
/// (in their column form, so casts, encryption and validation run as for real), every write is
/// recorded, observers still run, no event is dispatched and nothing touches the database or
/// the cache. Authorization is enforced as configured.
///
/// ```ignore
/// let fake = Arc::new(OptionsFake::replacing(&manager));
/// app.swap_as(fake.clone() as Arc<dyn OptionsApi>);
/// // … run the code under test …
/// fake.assert_set(&Theme::entry(), Some(&json!("dark")), None);
/// ```
#[derive(Debug, Default)]
pub struct OptionsFake {
    registry: OptionRegistry,
    observers: OptionObservers,
    state: Mutex<State>,
}

impl OptionsFake {
    /// A fake sharing the real manager's registrations and observers.
    pub fn replacing(api: &dyn OptionsApi) -> Self {
        Self {
            registry: api.registry().clone(),
            observers: api.observers().clone(),
            state: Mutex::default(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn authorizer() -> Authorizer {
        Authorizer::new(OptionsConfig::current())
    }

    /// Refuses an owner key the real manager can't store (`OptionsError::InvalidOwner`).
    fn check_owner(owner: Option<&ModelRef>) -> Result<(), OptionsError> {
        owner.map(storage::owner_key).transpose().map(|_| ())
    }

    fn stored(&self, key: &str, owner: Option<&ModelRef>) -> StoredValue {
        self.state()
            .scope(owner)
            .and_then(|values| values.get(key))
            .map_or_else(StoredValue::missing, |raw| StoredValue::stored(raw.clone()))
    }

    /// The writes so far.
    pub fn sets(&self) -> Vec<RecordedSet> {
        self.state().sets.clone()
    }

    /// The forgets so far.
    pub fn forgotten(&self) -> Vec<RecordedForget> {
        self.state().forgotten.clone()
    }

    /// The imports so far, each as its payloads.
    pub fn imports(&self) -> Vec<Vec<OptionPayload>> {
        self.state().imports.clone()
    }

    /// Asserts that the option was set in `owner`'s scope, to `value` when one is given.
    ///
    /// # Panics
    ///
    /// When it wasn't.
    #[track_caller]
    pub fn assert_set(&self, option: &OptionEntry, value: Option<&Value>, owner: Option<&ModelRef>) {
        let key = option.key();
        let matched = self.sets().iter().any(|record| {
            record.key == key && record.owner.as_ref() == owner && value.is_none_or(|value| &record.value == value)
        });
        assert!(matched, "Failed asserting that option [{key}] was set.");
    }

    /// Asserts that nothing was set.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_set(&self) {
        let sets = self.sets();
        assert!(
            sets.is_empty(),
            "Failed asserting that no options were set; set: {sets:?}"
        );
    }

    /// Asserts that the option was forgotten in `owner`'s scope.
    ///
    /// # Panics
    ///
    /// When it wasn't.
    #[track_caller]
    pub fn assert_forgotten(&self, option: &OptionEntry, owner: Option<&ModelRef>) {
        let key = option.key();
        let matched = self
            .forgotten()
            .iter()
            .any(|record| record.key == key && record.owner.as_ref() == owner);
        assert!(matched, "Failed asserting that option [{key}] was forgotten.");
    }

    /// Asserts that nothing was forgotten.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_forgotten(&self) {
        let forgotten = self.forgotten();
        assert!(
            forgotten.is_empty(),
            "Failed asserting that no options were forgotten; forgotten: {forgotten:?}"
        );
    }

    /// Asserts that an import matching `check` happened (any import without one).
    ///
    /// # Panics
    ///
    /// When none did.
    #[track_caller]
    pub fn assert_imported(&self, check: Option<ImportCheck<'_>>) {
        let matched = self
            .imports()
            .iter()
            .any(|payloads| check.is_none_or(|check| check(payloads)));
        assert!(matched, "Failed asserting that options were imported.");
    }

    /// Asserts that nothing was imported.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_imported(&self) {
        assert!(
            self.imports().is_empty(),
            "Failed asserting that no options were imported."
        );
    }

    async fn announce(
        &self,
        option: &OptionEntry,
        owner: Option<&ModelRef>,
        change_type: OptionChangeType,
        value: Value,
    ) -> Result<(), OptionsError> {
        self.observers
            .dispatch(&OptionChange {
                key: option.key().to_owned(),
                change_type,
                value,
                owner: owner.cloned(),
            })
            .await?;
        Ok(())
    }
}

#[async_trait]
impl OptionsApi for OptionsFake {
    async fn get(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<Value, OptionsError> {
        Self::check_owner(owner)?;
        Self::authorizer().read(option, owner).await?;
        storage::hydrate(option, &self.stored(option.key(), owner))
    }

    async fn set(&self, option: &OptionEntry, value: Value, owner: Option<&ModelRef>) -> Result<(), OptionsError> {
        Self::check_owner(owner)?;
        Self::authorizer().write(option, owner).await?;
        option.validate(value.clone()).await?;
        let raw = storage::serialize(option, &value)?;
        let cast = storage::hydrate(option, &StoredValue::stored(raw.clone()))?;
        {
            let mut state = self.state();
            state.scope_mut(owner).insert(option.key().to_owned(), raw);
            state.sets.push(RecordedSet {
                key: option.key().to_owned(),
                value,
                owner: owner.cloned(),
            });
        }
        self.announce(option, owner, OptionChangeType::Set, cast).await
    }

    async fn set_if_absent(
        &self,
        option: &OptionEntry,
        value: Value,
        owner: Option<&ModelRef>,
    ) -> Result<(), OptionsError> {
        // As `WriteOptionIfAbsent`: the write is authorized and validated first, and no read
        // check runs.
        Self::check_owner(owner)?;
        Self::authorizer().write(option, owner).await?;
        option.validate(value.clone()).await?;
        if self.stored(option.key(), owner).exists {
            return Ok(());
        }
        self.set(option, value, owner).await
    }

    async fn has(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<bool, OptionsError> {
        Self::check_owner(owner)?;
        Self::authorizer().read(option, owner).await?;
        Ok(self.stored(option.key(), owner).exists)
    }

    async fn forget(&self, option: &OptionEntry, owner: Option<&ModelRef>) -> Result<(), OptionsError> {
        Self::check_owner(owner)?;
        Self::authorizer().write(option, owner).await?;
        {
            let mut state = self.state();
            state.scope_mut(owner).remove(option.key());
            state.forgotten.push(RecordedForget {
                key: option.key().to_owned(),
                owner: owner.cloned(),
            });
        }
        self.announce(option, owner, OptionChangeType::Forgotten, Value::Null)
            .await
    }

    async fn set_many(&self, values: Vec<(OptionEntry, Value)>, owner: Option<&ModelRef>) -> Result<(), OptionsError> {
        Self::check_owner(owner)?;
        let authorizer = Self::authorizer();
        for (option, value) in &values {
            authorizer.write(option, owner).await?;
            option.validate(value.clone()).await?;
        }
        for (option, value) in values {
            self.set(&option, value, owner).await?;
        }
        Ok(())
    }

    async fn all(&self, owner: Option<&ModelRef>) -> Result<Vec<(String, Option<String>)>, OptionsError> {
        Self::check_owner(owner)?;
        let values: Vec<(String, Option<String>)> = self.state().scope(owner).map_or_else(Vec::new, |values| {
            values.iter().map(|(key, raw)| (key.clone(), raw.clone())).collect()
        });
        let authorizer = Self::authorizer();
        if !authorizer.enforcing() {
            return Ok(values);
        }
        let mut readable = Vec::new();
        for (key, raw) in values {
            if let Some(option) = self.registry.for_key(&key)
                && authorizer.allows_read(&option, owner).await
            {
                readable.push((key, raw));
            }
        }
        Ok(readable)
    }

    async fn export(&self, owner: Option<&ModelRef>, global_only: bool) -> Result<Vec<OptionPayload>, OptionsError> {
        Self::check_owner(owner)?;
        let payloads: Vec<OptionPayload> = self
            .state()
            .store
            .iter()
            .filter(|scope| match owner {
                Some(owner) => scope.token == store::scope(Some(owner)),
                None => !global_only || scope.owner.is_none(),
            })
            .flat_map(|scope| {
                scope
                    .values
                    .iter()
                    .map(|(key, raw)| OptionPayload::scoped(key.clone(), raw.clone(), scope.owner.as_ref()))
            })
            .collect();
        Self::authorizer().readable_payloads(&self.registry, payloads).await
    }

    async fn import(&self, payloads: Vec<OptionPayload>) -> Result<usize, OptionsError> {
        Self::authorizer().authorize_import(&self.registry, &payloads).await?;
        for payload in &payloads {
            Self::check_owner(payload.owner().as_ref())?;
        }
        let mut state = self.state();
        for payload in &payloads {
            state
                .scope_mut(payload.owner().as_ref())
                .insert(payload.key.clone(), payload.value.clone());
        }
        let count = payloads.len();
        state.imports.push(payloads);
        Ok(count)
    }

    async fn flush_cache(&self) -> Result<(), OptionsError> {
        // No persistent cache in the fake; nothing to flush.
        Ok(())
    }

    fn registry(&self) -> &OptionRegistry {
        &self.registry
    }

    fn observers(&self) -> &OptionObservers {
        &self.observers
    }
}
