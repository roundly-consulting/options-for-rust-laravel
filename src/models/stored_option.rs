//! The `options` row: one option's stored value in one owner scope.

use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::store;

/// One stored option value. Global when `owner_type` and `owner_id` are both null; otherwise
/// it belongs to the host model they name. `owner_scope` is `global` or a hash of the owner
/// (see [`owner_scope`](crate::owner_scope)); the unique `(owner_scope, key)` index holds a
/// scope to one row per key.
///
/// The PHP twin's model is `Option`; the Rust name avoids shadowing the prelude type.
/// Forgetting trashes the row (`deleted_at`, PHP's soft delete); the next write revives it.
#[model(table = "options")]
pub struct StoredOption {
    /// The key.
    pub id: i64,
    /// The owner's morph name, or `None` for a global option.
    pub owner_type: Option<String>,
    /// The owner's key, or `None` for a global option.
    pub owner_id: Option<i64>,
    /// `global`, or the owner's hash.
    pub owner_scope: String,
    /// The option's key.
    pub key: String,
    /// The stored value in its column form (ciphertext for an encrypted option).
    pub value: Option<String>,
    /// Free-form metadata.
    pub meta: Option<serde_json::Value>,
    /// When it was created.
    pub created_at: Option<Timestamp>,
    /// When it was last written.
    pub updated_at: Option<Timestamp>,
    /// When it was forgotten.
    pub deleted_at: Option<Timestamp>,
}

impl StoredOption {
    /// The owner, or `None` for a global option.
    pub fn owner(&self) -> Option<ModelRef> {
        match (&self.owner_type, self.owner_id) {
            (Some(kind), Some(id)) => Some(ModelRef::new(kind.clone(), id)),
            _ => None,
        }
    }

    /// Whether the option is global.
    pub fn is_global(&self) -> bool {
        self.owner_type.is_none() && self.owner_id.is_none()
    }

    /// Whether the option was forgotten (trashed).
    pub fn is_trashed(&self) -> bool {
        self.deleted_at.is_some()
    }
}

/// Builds `StoredOption` rows for tests: `StoredOption::factory().for_owner(&owner).value("dark")`.
#[factory(StoredOption)]
pub struct StoredOptionFactory;

impl StoredOptionFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<StoredOption> {
        create!(StoredOption {
            owner_type: None,
            owner_id: None,
            owner_scope: store::GLOBAL_SCOPE,
            key: format!("{}-{}", fake.word(), fake.number(1..1_000_000)),
            value: Some(fake.word()),
            meta: None,
        })
    }

    /// A row owned by `owner` (an integer-keyed model, see `OPTIONS_KEY_TYPE`).
    #[must_use]
    pub fn for_owner(self, owner: &ModelRef) -> Self {
        let kind = owner.kind.clone();
        let id = match &owner.id {
            package_toolkit_for_rust_laravel::reference::RefKey::Int(id) => Some(*id),
            package_toolkit_for_rust_laravel::reference::RefKey::String(id) => id.parse().ok(),
        };
        let scope = store::scope(Some(owner));
        self.state(move |row, _| {
            row.owner_type(Some(kind.clone()))
                .owner_id(id)
                .owner_scope(scope.clone())
        })
    }

    /// A global row.
    #[must_use]
    pub fn global(self) -> Self {
        self.state(|row, _| {
            row.owner_type(None::<String>)
                .owner_id(None::<i64>)
                .owner_scope(store::GLOBAL_SCOPE)
        })
    }

    /// A row for the key.
    #[must_use]
    pub fn key(self, key: &str) -> Self {
        let key = key.to_owned();
        self.state(move |row, _| row.key(key.clone()))
    }

    /// A row holding the raw column value.
    #[must_use]
    pub fn value(self, value: Option<&str>) -> Self {
        let value = value.map(str::to_owned);
        self.state(move |row, _| row.value(value.clone()))
    }

    /// A row with metadata.
    #[must_use]
    pub fn with_meta(self, meta: serde_json::Value) -> Self {
        self.state(move |row, _| row.meta(Some(meta.clone())))
    }
}
