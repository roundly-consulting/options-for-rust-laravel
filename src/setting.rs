//! Declaring options: the [`Setting`] trait and its erased form, [`OptionEntry`].

use std::fmt;
use std::future::Future;

use futures_util::future::BoxFuture;
use laravel::model::Model;
use laravel::validation::InvalidInput;
use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};
use serde_json::Value;

use crate::error::OptionsError;
use crate::handles::OptionContext;
use crate::php;
use crate::value::{self, OptionValue};

/// An option: a typed value stored globally or per owner model, with hooks for its default,
/// encryption, validation, access and presentation. The PHP twin's `BaseOption`.
///
/// ```
/// use options_for_rust_laravel::Setting;
///
/// pub struct Theme;
///
/// impl Setting for Theme {
///     const KEY: &'static str = "theme";
///     type Value = String;
///
///     fn default_value() -> Option<String> {
///         Some("light".into())
///     }
/// }
///
/// assert_eq!(Theme::readable(), "Theme");
/// ```
///
/// Read and write it through [`Setting::global`], [`Setting::of`] or [`Setting::scoped`]:
/// `Theme::of(&team).set("dark").await?`. Every call goes through [`options()`](crate::options),
/// so a test's [`OptionsFake`](crate::OptionsFake) sees it.
pub trait Setting: Send + Sync + 'static {
    /// The stored key. Required: Rust has no stable type name to default it from.
    const KEY: &'static str;

    /// The value type, which decides the column form.
    type Value: OptionValue;

    /// The value when nothing is stored.
    fn default_value() -> Option<Self::Value> {
        None
    }

    /// Whether the value is encrypted at rest with the application key.
    fn encrypted() -> bool {
        false
    }

    /// Checks a value (`None` for `null`) before every write (PHP: `rules()`). Add errors under
    /// `value`.
    fn validate(value: Option<&Self::Value>) -> impl Future<Output = Result<(), InvalidInput>> + Send {
        let _ = value;
        async { Ok(()) }
    }

    /// May `actor` read the option in `owner`'s scope? Enforced only with
    /// `OPTIONS_AUTHORIZATION=true`.
    fn authorize_read(actor: Option<&ModelRef>, owner: Option<&ModelRef>) -> bool {
        let _ = (actor, owner);
        true
    }

    /// May `actor` write the option in `owner`'s scope? Enforced only with
    /// `OPTIONS_AUTHORIZATION=true`.
    fn authorize_write(actor: Option<&ModelRef>, owner: Option<&ModelRef>) -> bool {
        let _ = (actor, owner);
        true
    }

    /// The key as words: `ThemeOption` → `Theme Option`.
    fn readable() -> String {
        php::readable(Self::KEY)
    }

    /// The label a settings UI shows; [`readable`](Self::readable) by default.
    fn label() -> String {
        Self::readable()
    }

    /// Help text shown under the field.
    fn help() -> Option<String> {
        None
    }

    /// The section a UI may group the field under.
    fn section() -> Option<String> {
        None
    }

    /// The sort order within a group (ascending).
    fn order() -> i64 {
        0
    }

    /// The option in the global scope.
    fn global() -> OptionContext<Self>
    where
        Self: Sized,
    {
        OptionContext::new(None)
    }

    /// The option in `owner`'s scope.
    fn of<M>(owner: &M) -> OptionContext<Self>
    where
        Self: Sized,
        M: Model,
        M::Key: Into<RefKey>,
    {
        OptionContext::new(Some(ModelRef::of(owner)))
    }

    /// The option in the scope of `owner`, or the global one for `None`.
    fn scoped(owner: Option<ModelRef>) -> OptionContext<Self>
    where
        Self: Sized,
    {
        OptionContext::new(owner)
    }

    /// The option's erased form, for the [`OptionsApi`](crate::OptionsApi) contract.
    fn entry() -> OptionEntry
    where
        Self: Sized,
    {
        OptionEntry::of::<Self>()
    }
}

/// An option with its type erased: what the [`OptionsApi`](crate::OptionsApi) contract, the
/// registry, groups and commands work with. Values cross it as JSON (`serde_json::Value`).
/// Build one with [`Setting::entry`].
#[derive(Clone, Copy)]
pub struct OptionEntry {
    key: &'static str,
    cast: &'static str,
    encrypted: fn() -> bool,
    default: fn() -> Value,
    hydrate: fn(&str) -> Result<Value, OptionsError>,
    serialize: fn(&Value) -> Result<Option<String>, OptionsError>,
    validate: fn(Value) -> BoxFuture<'static, Result<(), OptionsError>>,
    authorize_read: fn(Option<&ModelRef>, Option<&ModelRef>) -> bool,
    authorize_write: fn(Option<&ModelRef>, Option<&ModelRef>) -> bool,
    readable: fn() -> String,
    label: fn() -> String,
    help: fn() -> Option<String>,
    section: fn() -> Option<String>,
    order: fn() -> i64,
}

impl OptionEntry {
    /// The erased form of `O`.
    pub fn of<O: Setting>() -> Self {
        Self {
            key: O::KEY,
            cast: <O::Value as OptionValue>::CAST,
            encrypted: O::encrypted,
            default: default_json::<O>,
            hydrate: hydrate::<O>,
            serialize: serialize::<O>,
            validate: validate::<O>,
            authorize_read: O::authorize_read,
            authorize_write: O::authorize_write,
            readable: O::readable,
            label: O::label,
            help: O::help,
            section: O::section,
            order: O::order,
        }
    }

    /// The stored key.
    pub fn key(&self) -> &'static str {
        self.key
    }

    /// The PHP cast the value type matches.
    pub fn cast(&self) -> &'static str {
        self.cast
    }

    /// Whether the value is encrypted at rest.
    pub fn encrypted(&self) -> bool {
        (self.encrypted)()
    }

    /// The default value, as JSON (`null` for none).
    pub fn default_value(&self) -> Value {
        (self.default)()
    }

    /// The key as words.
    pub fn readable(&self) -> String {
        (self.readable)()
    }

    /// The UI label.
    pub fn label(&self) -> String {
        (self.label)()
    }

    /// The UI help text.
    pub fn help(&self) -> Option<String> {
        (self.help)()
    }

    /// The UI section.
    pub fn section(&self) -> Option<String> {
        (self.section)()
    }

    /// The sort order within a group.
    pub fn order(&self) -> i64 {
        (self.order)()
    }

    /// Whether `actor` may read the option in `owner`'s scope (the hook alone).
    pub fn authorize_read(&self, actor: Option<&ModelRef>, owner: Option<&ModelRef>) -> bool {
        (self.authorize_read)(actor, owner)
    }

    /// Whether `actor` may write the option in `owner`'s scope (the hook alone).
    pub fn authorize_write(&self, actor: Option<&ModelRef>, owner: Option<&ModelRef>) -> bool {
        (self.authorize_write)(actor, owner)
    }

    /// The column string for a JSON value (before encryption); `None` for `null`.
    ///
    /// # Errors
    ///
    /// When the value isn't the option's type.
    pub fn serialize(&self, value: &Value) -> Result<Option<String>, OptionsError> {
        (self.serialize)(value)
    }

    /// The JSON value for a column string (after decryption).
    ///
    /// # Errors
    ///
    /// When the string can't be the option's type.
    pub fn hydrate(&self, raw: &str) -> Result<Value, OptionsError> {
        (self.hydrate)(raw)
    }

    /// Runs the option's `validate` hook on a JSON value.
    ///
    /// # Errors
    ///
    /// When the value isn't the option's type, or the hook refuses it.
    pub async fn validate(&self, value: Value) -> Result<(), OptionsError> {
        (self.validate)(value).await
    }
}

impl fmt::Debug for OptionEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OptionEntry")
            .field("key", &self.key)
            .field("cast", &self.cast)
            .finish_non_exhaustive()
    }
}

impl PartialEq for OptionEntry {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for OptionEntry {}

fn default_json<O: Setting>() -> Value {
    value::to_json(O::default_value().as_ref())
}

fn hydrate<O: Setting>(raw: &str) -> Result<Value, OptionsError> {
    match O::Value::from_raw(raw)? {
        // A stored value JSON can't carry (an infinite or NaN float) is an error, never `null`.
        Some(typed) => value::to_written_json(&typed).map_err(|_| OptionsError::UnreadableValue {
            key: O::KEY.to_owned(),
            cast: O::Value::CAST.to_owned(),
        }),
        None => Ok(Value::Null),
    }
}

fn serialize<O: Setting>(json: &Value) -> Result<Option<String>, OptionsError> {
    value::from_json::<O::Value>(json)?
        .map(|typed| typed.to_raw())
        .transpose()
}

fn validate<O: Setting>(json: Value) -> BoxFuture<'static, Result<(), OptionsError>> {
    Box::pin(async move {
        let typed = value::from_json::<O::Value>(&json)?;
        O::validate(typed.as_ref()).await.map_err(OptionsError::from)
    })
}
