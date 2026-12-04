//! The two cache layers over the `options` table, as in the PHP twin: an in-request memo and a
//! persistent cache store. Both keep a scope's **raw** column value (ciphertext for an
//! encrypted option), never the cast value, so every read runs the cast and no plaintext
//! reaches the store.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use laravel::cache::{self, Repository};
use laravel::context::Context;
use laravel::time::{Span, ToSpan};
use md5::{Digest, Md5};
use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{CacheTtl, OptionsConfig};

/// The scope of a global option.
pub const GLOBAL_SCOPE: &str = "global";

/// One owner scope as a fixed-width token: `global` without an owner, else
/// `md5("{len(type)}:{type}|{id}")`. The type is length-prefixed so no (type, id) pair can spell
/// another one.
pub fn owner_scope(owner: Option<&ModelRef>) -> String {
    scope(owner)
}

pub(crate) fn scope(owner: Option<&ModelRef>) -> String {
    match owner {
        None => GLOBAL_SCOPE.to_owned(),
        Some(owner) => {
            let input = format!("{}:{}|{}", owner.kind.len(), owner.kind, canonical_id(owner));
            hex::encode(Md5::digest(input.as_bytes()))
        }
    }
}

/// The owner key as the database holds it: `"05"` and `"+5"` are the row of owner `5` (they
/// read `owner_id = 5`), so they share its scope. A key that isn't an integer stays as given;
/// the database refuses it anyway.
fn canonical_id(owner: &ModelRef) -> String {
    match &owner.id {
        RefKey::Int(id) => id.to_string(),
        RefKey::String(text) => text.parse::<i64>().map_or_else(|_| text.clone(), |id| id.to_string()),
    }
}

/// The cache fingerprint of one option key in one scope: `options:{key}:{scope}`.
pub fn fingerprint(key: &str, owner: Option<&ModelRef>) -> String {
    format!("options:{key}:{}", scope(owner))
}

/// What one scope holds: whether a row exists and its raw value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoredValue {
    pub(crate) exists: bool,
    pub(crate) raw: Option<String>,
}

impl StoredValue {
    pub(crate) fn missing() -> Self {
        Self {
            exists: false,
            raw: None,
        }
    }

    pub(crate) fn stored(raw: Option<String>) -> Self {
        Self { exists: true, raw }
    }

    /// A persistent-cache payload, or `None` for anything else (an older layout, a corrupted
    /// entry), so it is read again.
    fn from_cache(payload: &Value) -> Option<Self> {
        let exists = payload.get("exists")?.as_bool()?;
        let raw = match payload.get("raw") {
            None | Some(Value::Null) => None,
            Some(Value::String(raw)) => Some(raw.clone()),
            Some(_) => return None,
        };
        Some(Self {
            exists,
            raw: if exists { raw } else { None },
        })
    }
}

/// The in-request memo: one per request, command or job (the context's own local), so one
/// never serves another's reads.
#[derive(Debug, Default)]
pub(crate) struct Memo {
    values: Mutex<HashMap<String, StoredValue>>,
    generation: Mutex<Option<String>>,
}

impl Memo {
    /// The current context's memo (one per request, command or job); a throwaway one outside
    /// the application.
    pub(crate) async fn current() -> Arc<Self> {
        if Context::current().is_none() {
            return Arc::new(Self::default());
        }
        laravel::once(|| async { Arc::new(Self::default()) }).await
    }

    pub(crate) fn get(&self, fingerprint: &str) -> Option<StoredValue> {
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(fingerprint)
            .cloned()
    }

    pub(crate) fn put(&self, fingerprint: &str, value: StoredValue) {
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(fingerprint.to_owned(), value);
    }

    pub(crate) fn forget(&self, fingerprint: &str) {
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(fingerprint);
    }

    pub(crate) fn flush(&self) {
        self.values.lock().unwrap_or_else(PoisonError::into_inner).clear();
        *self.generation.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn generation(&self) -> Option<String> {
        self.generation.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set_generation(&self, generation: &str) {
        *self.generation.lock().unwrap_or_else(PoisonError::into_inner) = Some(generation.to_owned());
    }
}

/// "Forever" for a framework cache entry, which always needs a lifetime: ten years.
const FOREVER_DAYS: i64 = 3650;

/// The persistent cache layer. Every key embeds a generation, so a flush moves to a new one and
/// orphans every old entry at once (they expire by their lifetime).
#[derive(Debug, Clone)]
pub(crate) struct OptionStore {
    config: OptionsConfig,
}

impl OptionStore {
    pub(crate) fn new(config: OptionsConfig) -> Self {
        Self { config }
    }

    fn enabled(&self) -> bool {
        self.config.cache_enabled
    }

    fn repository(&self) -> laravel::Result<Repository> {
        match self.config.store() {
            Some(name) => cache::store(name),
            None => cache::manager().default_store(),
        }
    }

    /// The entry lifetime: the configured seconds, at most "forever" (PHP takes any integer;
    /// jiff can't hold a span past about 20 000 years).
    fn ttl(&self) -> Span {
        match self.config.cache_ttl {
            CacheTtl::Seconds(seconds) => match i64::try_from(seconds) {
                Ok(seconds) if seconds < FOREVER_DAYS * 86_400 => seconds.seconds(),
                _ => FOREVER_DAYS.days(),
            },
            CacheTtl::Forever => FOREVER_DAYS.days(),
        }
    }

    async fn write(&self, repository: &Repository, key: &str, value: &StoredValue) -> laravel::Result<()> {
        repository.put(key, value, self.ttl()).await
    }

    /// The stored value: from the cache, else from `read`, cached only if nothing was cached
    /// meanwhile (`add`), so an older read never overwrites a newer write.
    pub(crate) async fn remember<F, Fut>(&self, fingerprint: &str, read: F) -> laravel::Result<StoredValue>
    where
        F: FnOnce() -> Fut + Send,
        Fut: Future<Output = laravel::Result<StoredValue>> + Send,
    {
        if !self.enabled() {
            return read().await;
        }
        let repository = self.repository()?;
        let key = self.key_for(&self.generation(&repository).await?, fingerprint);
        if let Some(cached) = repository
            .get::<Value>(&key)
            .await?
            .as_ref()
            .and_then(StoredValue::from_cache)
        {
            return Ok(cached);
        }
        let value = read().await?;
        repository.add(&key, &value, self.ttl()).await?;
        Ok(value)
    }

    /// Caches `value` under every generation a reader may use.
    pub(crate) async fn put(&self, fingerprint: &str, value: &StoredValue) -> laravel::Result<()> {
        if !self.enabled() {
            return Ok(());
        }
        let repository = self.repository()?;
        for key in self.write_keys(&repository, fingerprint).await? {
            self.write(&repository, &key, value).await?;
        }
        Ok(())
    }

    /// Drops the entry under every generation a reader may use.
    pub(crate) async fn forget(&self, fingerprint: &str) -> laravel::Result<()> {
        if !self.enabled() {
            return Ok(());
        }
        let repository = self.repository()?;
        for key in self.write_keys(&repository, fingerprint).await? {
            repository.forget(&key).await?;
        }
        Ok(())
    }

    /// Empties the cache by moving to a new generation. A random token, never an increment:
    /// it can't reuse an older generation after an eviction.
    pub(crate) async fn flush(&self) -> laravel::Result<()> {
        if !self.enabled() {
            return Ok(());
        }
        let repository = self.repository()?;
        repository
            .put(&self.generation_key(), laravel::str::random(16), FOREVER_DAYS.days())
            .await
    }

    /// The keys a write must reach: under the generation the store holds now, which every fresh
    /// request reads, and under this request's memoised one, should another process have moved
    /// on since.
    async fn write_keys(&self, repository: &Repository, fingerprint: &str) -> laravel::Result<Vec<String>> {
        let memoised = self.generation(repository).await?;
        let current = self.current_generation(repository).await?;
        let mut keys = vec![self.key_for(&current, fingerprint)];
        if memoised != current {
            keys.push(self.key_for(&memoised, fingerprint));
        }
        Ok(keys)
    }

    fn key_for(&self, generation: &str, fingerprint: &str) -> String {
        format!("{}:{generation}:{fingerprint}", self.config.prefix())
    }

    fn generation_key(&self) -> String {
        format!("{}:generation", self.config.prefix())
    }

    /// The generation, read once per request or job, so a flush elsewhere is seen from the next
    /// one on.
    async fn generation(&self, repository: &Repository) -> laravel::Result<String> {
        let memo = Memo::current().await;
        if let Some(generation) = memo.generation() {
            return Ok(generation);
        }
        let generation = self.current_generation(repository).await?;
        memo.set_generation(&generation);
        Ok(generation)
    }

    /// The generation the store holds now. A missing one is minted with `add` and read back, so
    /// requests that find it missing at once adopt whichever landed first.
    async fn current_generation(&self, repository: &Repository) -> laravel::Result<String> {
        let key = self.generation_key();
        if let Some(generation) = repository.get::<String>(&key).await?.filter(|token| !token.is_empty()) {
            return Ok(generation);
        }
        let minted = laravel::str::random(16);
        repository.add(&key, &minted, FOREVER_DAYS.days()).await?;
        Ok(repository
            .get::<String>(&key)
            .await?
            .filter(|token| !token.is_empty())
            .unwrap_or(minted))
    }
}
