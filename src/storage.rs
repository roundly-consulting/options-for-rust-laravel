//! The storage behind every option read and write: the column codec (cast + encryption), the
//! `options` rows, the two cache layers and the change notices. The PHP twin keeps this in
//! `BaseOption`; here the actions share it.

use laravel::db::{self, Condition};
use laravel::model::{create, update};
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::config::OptionsConfig;
use crate::data::{OptionChange, OptionChangeType};
use crate::error::OptionsError;
use crate::events::{OptionForgotten, OptionResolved, OptionSet};
use crate::models::StoredOption;
use crate::observers::OptionObservers;
use crate::setting::OptionEntry;
use crate::store::{self, Memo, OptionStore, StoredValue};

/// The column string a write stores for `value`: the cast form, encrypted when the option is.
pub(crate) fn serialize(option: &OptionEntry, value: &Value) -> Result<Option<String>, OptionsError> {
    let Some(raw) = option.serialize(value)? else {
        return Ok(None);
    };
    if option.encrypted() {
        return Ok(Some(laravel::crypt::encrypt_string(&raw)?));
    }
    Ok(Some(raw))
}

/// What a read returns for what storage holds: the default when no row exists, `null` for a
/// `NULL` column, else the cast value (decrypted first when the option is encrypted).
pub(crate) fn hydrate(option: &OptionEntry, stored: &StoredValue) -> Result<Value, OptionsError> {
    if !stored.exists {
        return Ok(option.default_value());
    }
    let Some(raw) = &stored.raw else {
        return Ok(Value::Null);
    };
    let read = if option.encrypted() {
        option.hydrate(&laravel::crypt::decrypt_string(raw)?)
    } else {
        option.hydrate(raw)
    };
    read.map_err(|error| match error {
        // The stored value is never echoed: it may be a decrypted secret, and a row the
        // option can't read is the server's fault, not the caller's.
        OptionsError::InvalidValue { cast, .. } => OptionsError::UnreadableValue {
            key: option.key().to_owned(),
            cast,
        },
        other => other,
    })
}

/// An owner's key as the `options.owner_id` column stores it (`OPTIONS_KEY_TYPE`): a canonical
/// integer, or a UUID / ULID with the `uuid-keys` / `ulid-keys` feature.
pub(crate) fn owner_key(owner: &ModelRef) -> Result<crate::keys::OwnerKey, OptionsError> {
    crate::keys::parse(&owner.id).ok_or_else(|| OptionsError::InvalidOwner {
        owner: format!(
            "{} [{}] (owner keys must be {} keys, see OPTIONS_KEY_TYPE)",
            owner.kind,
            owner.id,
            crate::keys::key_type()
        ),
    })
}

/// The rows of one scope (PHP's `forOwner`): the owner's, or the global ones.
pub(crate) fn for_owner(owner: Option<&ModelRef>) -> Result<Condition, OptionsError> {
    Ok(match owner {
        None => StoredOption::owner_id.is_null() & StoredOption::owner_type.is_null(),
        Some(owner) => StoredOption::owner_type.eq(owner.kind.clone()) & StoredOption::owner_id.eq(owner_key(owner)?),
    })
}

/// The scope's row for the key, trashed or not.
async fn stored_row(key: &str, owner: Option<&ModelRef>, lock: bool) -> Result<Option<StoredOption>, OptionsError> {
    let query = StoredOption::query().filter(for_owner(owner)? & StoredOption::key.eq(key.to_owned()));
    let query = if lock { query.lock_for_update() } else { query };
    Ok(query.first().await?)
}

/// The scope's live row for the key.
async fn live_row(key: &str, owner: Option<&ModelRef>) -> Result<Option<StoredOption>, OptionsError> {
    Ok(StoredOption::query()
        .filter(for_owner(owner)? & StoredOption::key.eq(key.to_owned()) & StoredOption::deleted_at.is_null())
        .first()
        .await?)
}

/// Whether a live row exists for the key in the scope.
pub(crate) async fn exists(key: &str, owner: Option<&ModelRef>) -> Result<bool, OptionsError> {
    Ok(StoredOption::query()
        .filter(for_owner(owner)? & StoredOption::key.eq(key.to_owned()) & StoredOption::deleted_at.is_null())
        .exists()
        .await?)
}

/// Runs `work` in a database transaction (a savepoint inside another), returning its own error
/// as it was.
pub(crate) async fn transaction<T, F>(work: F) -> Result<T, OptionsError>
where
    F: AsyncFnOnce() -> Result<T, OptionsError>,
{
    let mut failure: Option<OptionsError> = None;
    let result = db::transaction(async |_tx| match work().await {
        Ok(value) => Ok(value),
        Err(error) => {
            failure = Some(error);
            Err(laravel::Error::msg("options rolled back its transaction"))
        }
    })
    .await;
    match result {
        Ok(value) => Ok(value),
        Err(error) => Err(failure.take().unwrap_or_else(|| error.into())),
    }
}

/// Writes the raw value into `row`, reviving it when it was forgotten.
async fn save_existing(mut row: StoredOption, raw: Option<String>) -> Result<(), OptionsError> {
    update!(row {
        value: raw,
        deleted_at: None,
    })
    .await?;
    Ok(())
}

/// Inserts the scope's row, under a savepoint so a lost race leaves an enclosing transaction
/// usable (PostgreSQL aborts it on any failed statement).
async fn insert(key: &str, owner: Option<&ModelRef>, raw: Option<String>) -> Result<(), OptionsError> {
    let owner_type = owner.map(|owner| owner.kind.clone());
    let owner_id = owner.map(owner_key).transpose()?;
    let owner_scope = store::scope(owner);
    let key = key.to_owned();
    transaction(async || {
        create!(StoredOption {
            owner_type: owner_type.clone(),
            owner_id,
            owner_scope: owner_scope.clone(),
            key: key.clone(),
            value: raw.clone(),
            meta: None,
            deleted_at: None,
        })
        .await?;
        Ok(())
    })
    .await
}

/// Upserts the scope's row. The unique `(owner_scope, key)` index settles a race between two
/// first writes: the loser's insert fails and it updates the winner's row, re-read with a
/// locking read (MySQL's REPEATABLE READ serves a plain read from the older snapshot).
pub(crate) async fn persist(key: &str, owner: Option<&ModelRef>, raw: Option<String>) -> Result<(), OptionsError> {
    if let Some(row) = stored_row(key, owner, false).await? {
        return save_existing(row, raw).await;
    }
    match insert(key, owner, raw.clone()).await {
        Ok(()) => Ok(()),
        Err(OptionsError::Framework(error)) if db::is_unique_violation(&error) => {
            match stored_row(key, owner, true).await? {
                Some(row) => save_existing(row, raw).await,
                None => Err(OptionsError::Framework(error)),
            }
        }
        Err(error) => Err(error),
    }
}

/// Writes the row unless a live one exists, which it returns instead. A forgotten row is
/// locked before it is revived, so only one caller revives it.
pub(crate) async fn insert_if_absent(
    key: &str,
    owner: Option<&ModelRef>,
    raw: Option<String>,
) -> Result<Option<StoredOption>, OptionsError> {
    transaction(async || {
        let Some(row) = stored_row(key, owner, false).await? else {
            return match insert(key, owner, raw.clone()).await {
                Ok(()) => Ok(None),
                Err(OptionsError::Framework(error)) if db::is_unique_violation(&error) => stored_row(key, owner, true)
                    .await?
                    .map(Some)
                    .ok_or(OptionsError::Framework(error)),
                Err(error) => Err(error),
            };
        };
        let row = stored_row(key, owner, true).await?.unwrap_or(row);
        if row.deleted_at.is_none() {
            return Ok(Some(row));
        }
        save_existing(row, raw.clone()).await?;
        Ok(None)
    })
    .await
}

/// Soft-deletes the scope's live rows for the key.
pub(crate) async fn trash(key: &str, owner: Option<&ModelRef>) -> Result<(), OptionsError> {
    update!(
        StoredOption::query().filter(
            for_owner(owner)? & StoredOption::key.eq(key.to_owned()) & StoredOption::deleted_at.is_null()
        ) {
            deleted_at: Some(laravel::now()),
        }
    )
    .await?;
    Ok(())
}

/// The scope's stored value: from the in-request memo, else the persistent cache, else the
/// database.
pub(crate) async fn stored_value(
    config: &OptionsConfig,
    key: &str,
    owner: Option<&ModelRef>,
) -> Result<StoredValue, OptionsError> {
    let memo = Memo::current().await;
    let fingerprint = store::fingerprint(key, owner);
    if let Some(memoised) = memo.get(&fingerprint) {
        return Ok(memoised);
    }
    let key_owned = key.to_owned();
    let owner_owned = owner.cloned();
    let stored = OptionStore::new(config.clone())
        .remember(&fingerprint, move || async move {
            live_row(&key_owned, owner_owned.as_ref())
                .await
                .map(|row| row.map_or_else(StoredValue::missing, |row| StoredValue::stored(row.value)))
                .map_err(laravel::Error::from)
        })
        .await?;
    memo.put(&fingerprint, stored.clone());
    Ok(stored)
}

/// What a row holds, as a stored value.
pub(crate) fn stored_of(row: &StoredOption) -> StoredValue {
    StoredValue::stored(row.value.clone())
}

/// After a write: this request reads its own value at once (inside a transaction too); the
/// shared cache entry is dropped now and refilled once the write commits, when the observers
/// and events hear of it.
pub(crate) async fn written(
    config: &OptionsConfig,
    observers: &OptionObservers,
    option: &OptionEntry,
    owner: Option<&ModelRef>,
    stored: StoredValue,
) -> Result<(), OptionsError> {
    let fingerprint = store::fingerprint(option.key(), owner);
    Memo::current().await.put(&fingerprint, stored.clone());
    let cache = OptionStore::new(config.clone());
    cache.forget(&fingerprint).await?;
    let (config, observers, option, owner) = (config.clone(), observers.clone(), *option, owner.cloned());
    db::after_commit(move || async move {
        cache.put(&fingerprint, &stored).await?;
        let value = hydrate(&option, &stored).map_err(laravel::Error::from)?;
        announce(&config, &observers, &option, owner, OptionChangeType::Set, value).await
    })
    .await?;
    Ok(())
}

/// After a forget: an explicit "nothing stored" entry rather than none, so a reader that read
/// the row before the delete can't fill the gap with it (it only ever `add`s).
pub(crate) async fn forgotten(
    config: &OptionsConfig,
    observers: &OptionObservers,
    option: &OptionEntry,
    owner: Option<&ModelRef>,
) -> Result<(), OptionsError> {
    let fingerprint = store::fingerprint(option.key(), owner);
    Memo::current().await.put(&fingerprint, StoredValue::missing());
    let cache = OptionStore::new(config.clone());
    cache.forget(&fingerprint).await?;
    let (config, observers, option, owner) = (config.clone(), observers.clone(), *option, owner.cloned());
    db::after_commit(move || async move {
        cache.put(&fingerprint, &StoredValue::missing()).await?;
        announce(
            &config,
            &observers,
            &option,
            owner,
            OptionChangeType::Forgotten,
            Value::Null,
        )
        .await
    })
    .await?;
    Ok(())
}

/// Drops the scope's memoised and cached value (after a rolled-back batch).
pub(crate) async fn forget_cached(config: &OptionsConfig, key: &str, owner: Option<&ModelRef>) -> laravel::Result<()> {
    let fingerprint = store::fingerprint(key, owner);
    Memo::current().await.forget(&fingerprint);
    OptionStore::new(config.clone()).forget(&fingerprint).await
}

/// Tells the rest of the app about a change: the observers always (an event fake or
/// `OPTIONS_EVENTS_ENABLED=false` doesn't silence them), the events when enabled.
async fn announce(
    config: &OptionsConfig,
    observers: &OptionObservers,
    option: &OptionEntry,
    owner: Option<ModelRef>,
    change_type: OptionChangeType,
    value: Value,
) -> laravel::Result<()> {
    observers
        .dispatch(&OptionChange {
            key: option.key().to_owned(),
            change_type,
            value: value.clone(),
            owner: owner.clone(),
        })
        .await?;
    if !config.events_enabled {
        return Ok(());
    }
    match change_type {
        OptionChangeType::Set => {
            OptionSet {
                key: option.key().to_owned(),
                value,
                owner,
            }
            .dispatch()
            .await
        }
        OptionChangeType::Forgotten => {
            OptionForgotten {
                key: option.key().to_owned(),
                owner,
            }
            .dispatch()
            .await
        }
    }
}

/// `OptionResolved`, when both event switches are on.
pub(crate) async fn resolved(
    config: &OptionsConfig,
    option: &OptionEntry,
    owner: Option<&ModelRef>,
    value: &Value,
) -> laravel::Result<()> {
    if !config.events_enabled || !config.events_resolved {
        return Ok(());
    }
    OptionResolved {
        key: option.key().to_owned(),
        value: value.clone(),
        owner: owner.cloned(),
    }
    .dispatch()
    .await
}
