//! Setting groups: a named, ordered set of options a settings page reads and writes together.

use std::fmt;

use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::data::{GroupDefinition, OptionDefinition};
use crate::error::OptionsError;
use crate::php;
use crate::setting::OptionEntry;

/// A group of options, the PHP twin's `OptionGroup`.
///
/// ```ignore
/// pub struct Appearance;
///
/// impl OptionGroup for Appearance {
///     const KEY: &'static str = "appearance";
///
///     fn options() -> Vec<OptionEntry> {
///         vec![Theme::entry(), Locale::entry()]
///     }
/// }
///
/// let values = options().await?.group(Appearance::entry()).for_owner(Some(team)).all().await?;
/// ```
pub trait OptionGroup: Send + Sync + 'static {
    /// The group's key.
    const KEY: &'static str;

    /// The label for the group's page: the key as title-cased words by default.
    fn label() -> String {
        php::group_label(Self::KEY)
    }

    /// An optional description.
    fn description() -> Option<String> {
        None
    }

    /// The member options, in declaration order.
    fn options() -> Vec<OptionEntry>;

    /// The group's erased form.
    fn entry() -> GroupEntry
    where
        Self: Sized,
    {
        GroupEntry::of::<Self>()
    }
}

/// A group with its type erased.
#[derive(Clone, Copy)]
pub struct GroupEntry {
    key: &'static str,
    label: fn() -> String,
    description: fn() -> Option<String>,
    options: fn() -> Vec<OptionEntry>,
}

impl GroupEntry {
    /// The erased form of `G`.
    pub fn of<G: OptionGroup>() -> Self {
        Self {
            key: G::KEY,
            label: G::label,
            description: G::description,
            options: G::options,
        }
    }

    /// The group's key.
    pub fn key(&self) -> &'static str {
        self.key
    }

    /// The group's label.
    pub fn label(&self) -> String {
        (self.label)()
    }

    /// The group's description.
    pub fn description(&self) -> Option<String> {
        (self.description)()
    }

    /// The member options in declaration order.
    pub fn declared(&self) -> Vec<OptionEntry> {
        (self.options)()
    }

    /// The member options ordered by `order()`, declaration order breaking ties.
    pub fn options(&self) -> Vec<OptionEntry> {
        let mut options: Vec<(usize, OptionEntry)> = self.declared().into_iter().enumerate().collect();
        options.sort_by_key(|(index, option)| (option.order(), *index));
        options.into_iter().map(|(_, option)| option).collect()
    }
}

impl fmt::Debug for GroupEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GroupEntry")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// A group in one owner scope: the PHP twin's `PendingGroup`. Every read and write goes through
/// [`options()`](crate::options).
#[derive(Debug, Clone)]
pub struct PendingGroup {
    group: GroupEntry,
    owner: Option<ModelRef>,
}

impl PendingGroup {
    /// The group in the global scope.
    pub fn new(group: GroupEntry) -> Self {
        Self { group, owner: None }
    }

    /// The same group in `owner`'s scope.
    #[must_use]
    pub fn for_owner(mut self, owner: Option<ModelRef>) -> Self {
        self.owner = owner;
        self
    }

    /// The group.
    pub fn group(&self) -> GroupEntry {
        self.group
    }

    /// The member options, ordered.
    pub fn options(&self) -> Vec<OptionEntry> {
        self.group.options()
    }

    /// Every member's current value (JSON), keyed by option key, in order.
    ///
    /// # Errors
    ///
    /// When a read fails or isn't authorized.
    pub async fn all(&self) -> Result<Vec<(String, Value)>, OptionsError> {
        let api = crate::handles::api().await?;
        let mut values = Vec::new();
        for option in self.group.options() {
            values.push((option.key().to_owned(), api.get(&option, self.owner.as_ref()).await?));
        }
        Ok(values)
    }

    /// Writes several members at once, all or nothing (see
    /// [`OptionsApi::set_many`](crate::OptionsApi::set_many)). Each name is a member's key.
    ///
    /// # Errors
    ///
    /// [`OptionsError::UnknownGroupKey`] for a name the group doesn't hold (before any write),
    /// or what the write fails with.
    pub async fn set<K>(&self, values: impl IntoIterator<Item = (K, Value)>) -> Result<(), OptionsError>
    where
        K: Into<String>,
    {
        let members = self.group.declared();
        let mut writes = Vec::new();
        for (key, value) in values {
            let key = key.into();
            let Some(option) = members.iter().find(|option| option.key() == key) else {
                return Err(OptionsError::UnknownGroupKey {
                    group: self.group.key().to_owned(),
                    key,
                });
            };
            writes.push((*option, value));
        }
        crate::handles::api().await?.set_many(writes, self.owner.as_ref()).await
    }

    /// Everything a settings UI needs to render the group.
    ///
    /// # Errors
    ///
    /// When a read fails or isn't authorized.
    pub async fn definition(&self) -> Result<GroupDefinition, OptionsError> {
        let api = crate::handles::api().await?;
        let mut options = Vec::new();
        for option in self.group.options() {
            options.push(OptionDefinition {
                key: option.key().to_owned(),
                label: option.label(),
                help: option.help(),
                section: option.section(),
                order: option.order(),
                cast: option.cast().to_owned(),
                encrypted: option.encrypted(),
                current: api.get(&option, self.owner.as_ref()).await?,
                default: option.default_value(),
            });
        }
        Ok(GroupDefinition {
            key: self.group.key().to_owned(),
            label: self.group.label(),
            description: self.group.description(),
            options,
        })
    }
}
