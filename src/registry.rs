//! What the application registered: string aliases for options, setting groups and the owner
//! models commands and import authorization may look up.

use std::sync::{Arc, PoisonError, RwLock};

use futures_util::future::BoxFuture;
use laravel::model::Model;
use package_toolkit_for_rust_laravel::database::{SoftDeletable, query_without_trashed};

use crate::error::OptionsError;
use crate::groups::{GroupEntry, OptionGroup};
use crate::keys::OwnerKey;
use crate::setting::{OptionEntry, Setting};

/// An owner model registered with [`OptionsServiceProvider::owner`](crate::OptionsServiceProvider::owner).
#[derive(Clone, Copy)]
pub(crate) struct OwnerEntry {
    pub(crate) morph: &'static str,
    pub(crate) exists: fn(OwnerKey) -> BoxFuture<'static, laravel::Result<bool>>,
}

/// Whether the owner row exists and isn't trashed, as PHP's `query()->find()` under `SoftDeletes`.
fn owner_exists<M>(id: OwnerKey) -> BoxFuture<'static, laravel::Result<bool>>
where
    M: Model<Key = OwnerKey> + SoftDeletable,
{
    Box::pin(async move {
        Ok(query_without_trashed::<M>()
            .filter(M::META.key.eq(id))
            .first()
            .await?
            .is_some())
    })
}

#[derive(Default)]
struct Inner {
    options: Vec<(String, OptionEntry)>,
    groups: Vec<(String, GroupEntry)>,
    owners: Vec<OwnerEntry>,
    actor: Option<&'static str>,
}

/// The registry, shared by the manager and a test's fake. Registration order is kept.
#[derive(Clone, Default)]
pub struct OptionRegistry {
    inner: Arc<RwLock<Inner>>,
}

impl std::fmt::Debug for OptionRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        formatter
            .debug_struct("OptionRegistry")
            .field(
                "options",
                &inner.options.iter().map(|(alias, _)| alias).collect::<Vec<_>>(),
            )
            .field(
                "groups",
                &inner.groups.iter().map(|(alias, _)| alias).collect::<Vec<_>>(),
            )
            .field(
                "owners",
                &inner.owners.iter().map(|owner| owner.morph).collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl OptionRegistry {
    /// The running application's registry; an empty one outside it.
    pub async fn current() -> Self {
        if laravel::context::Context::current().is_none() {
            return Self::default();
        }
        laravel::resolve::<Self>()
            .await
            .map_or_else(|_| Self::default(), |registry| (*registry).clone())
    }

    /// Registers `entry` under `alias`, replacing an earlier one with the alias.
    pub fn register(&self, alias: impl Into<String>, entry: OptionEntry) {
        let alias = alias.into();
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = inner.options.iter_mut().find(|(existing, _)| *existing == alias) {
            slot.1 = entry;
        } else {
            inner.options.push((alias, entry));
        }
    }

    /// Registers `O` under its key.
    pub fn option<O: Setting>(&self) {
        self.register(O::KEY, OptionEntry::of::<O>());
    }

    /// Registers the group `G` under its key.
    pub fn group<G: OptionGroup>(&self) {
        let entry = GroupEntry::of::<G>();
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = inner.groups.iter_mut().find(|(alias, _)| alias == G::KEY) {
            slot.1 = entry;
        } else {
            inner.groups.push((G::KEY.to_owned(), entry));
        }
    }

    /// Registers the owner model `M`, keyed as the build stores owner keys ([`OwnerKey`]). A
    /// trashed `M` ([`SoftDeletable`]) is no record, as in PHP.
    pub fn owner<M: Model<Key = OwnerKey> + SoftDeletable>(&self) {
        let entry = OwnerEntry {
            morph: M::META.morph,
            exists: owner_exists::<M>,
        };
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        inner.owners.retain(|owner| owner.morph != entry.morph);
        inner.owners.push(entry);
    }

    /// Registers the model `--as` resolves an actor from in the `options:get` / `options:set`
    /// commands (PHP: the default guard's user provider). It is an owner model too.
    pub fn actor<M: Model<Key = OwnerKey> + SoftDeletable>(&self) {
        self.owner::<M>();
        self.inner.write().unwrap_or_else(PoisonError::into_inner).actor = Some(M::META.morph);
    }

    /// The actor model's morph name, if one is registered.
    pub fn actor_morph(&self) -> Option<&'static str> {
        self.inner.read().unwrap_or_else(PoisonError::into_inner).actor
    }

    /// Every alias with its option, in registration order.
    pub fn registered(&self) -> Vec<(String, OptionEntry)> {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .options
            .clone()
    }

    /// The option an alias or an option key names.
    ///
    /// # Errors
    ///
    /// [`OptionsError::InvalidOption`] when none does.
    pub fn resolve(&self, option: &str) -> Result<OptionEntry, OptionsError> {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        inner
            .options
            .iter()
            .find(|(alias, _)| alias == option)
            .or_else(|| inner.options.iter().find(|(_, entry)| entry.key() == option))
            .map(|(_, entry)| *entry)
            .ok_or_else(|| OptionsError::InvalidOption {
                option: option.to_owned(),
            })
    }

    /// The registered option whose stored key is `key`, if any.
    pub fn for_key(&self, key: &str) -> Option<OptionEntry> {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .options
            .iter()
            .find(|(_, entry)| entry.key() == key)
            .map(|(_, entry)| *entry)
    }

    /// The group an alias names.
    ///
    /// # Errors
    ///
    /// [`OptionsError::InvalidGroup`] when none does.
    pub fn resolve_group(&self, group: &str) -> Result<GroupEntry, OptionsError> {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .groups
            .iter()
            .find(|(alias, _)| alias == group)
            .map(|(_, entry)| *entry)
            .ok_or_else(|| OptionsError::InvalidGroup {
                group: group.to_owned(),
            })
    }

    /// The registered group aliases.
    pub fn groups(&self) -> Vec<String> {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .groups
            .iter()
            .map(|(alias, _)| alias.clone())
            .collect()
    }

    /// The registered owner morph names.
    pub fn owners(&self) -> Vec<&'static str> {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .owners
            .iter()
            .map(|owner| owner.morph)
            .collect()
    }

    pub(crate) fn owner_entry(&self, morph: &str) -> Option<OwnerEntry> {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .owners
            .iter()
            .find(|owner| owner.morph == morph)
            .copied()
    }
}
