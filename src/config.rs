use std::fmt;
use std::str::FromStr;

use laravel::config::Section;
use laravel::context::Context;
use package_toolkit_for_rust_laravel::config::{ConfigError, ConfigValueError};

/// The `options` settings, read from the same environment variables as the PHP twin.
///
/// The string-key registry, groups and owner models are registered on
/// [`OptionsServiceProvider`](crate::OptionsServiceProvider) instead of config arrays.
// One switch per PHP config flag, each its own environment variable.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, Section)]
pub struct OptionsConfig {
    /// The owner key type (`OPTIONS_KEY_TYPE`). Only `bigint` is supported in Rust: model
    /// fields are typed at compile time. `uuid` and `ulid` stop the boot.
    #[env("OPTIONS_KEY_TYPE", default = "bigint")]
    pub key_type: String,

    /// Whether resolved values are cached persistently, on top of the in-request memo
    /// (`OPTIONS_CACHE_ENABLED`).
    #[env("OPTIONS_CACHE_ENABLED", default = true)]
    pub cache_enabled: bool,

    /// The cache store; unset or blank uses the default store (`OPTIONS_CACHE_STORE`).
    #[env("OPTIONS_CACHE_STORE")]
    pub cache_store: Option<String>,

    /// How long a cached value lives: whole seconds ≥ 1, or `forever` (`OPTIONS_CACHE_TTL`,
    /// default 3600). Laravel Rust reads an environment value of `null` as unset (the hour),
    /// where PHP's `env()` reads it as `null` (forever): write `forever` instead.
    #[env("OPTIONS_CACHE_TTL", default = "3600")]
    pub cache_ttl: CacheTtl,

    /// The cache key prefix; blank means `options` (`OPTIONS_CACHE_PREFIX`).
    #[env("OPTIONS_CACHE_PREFIX", default = "options")]
    pub cache_prefix: String,

    /// Whether `OptionSet` and `OptionForgotten` are dispatched (`OPTIONS_EVENTS_ENABLED`).
    #[env("OPTIONS_EVENTS_ENABLED", default = true)]
    pub events_enabled: bool,

    /// Whether `OptionResolved` is dispatched on every read (`OPTIONS_EVENTS_RESOLVED`).
    #[env("OPTIONS_EVENTS_RESOLVED", default = false)]
    pub events_resolved: bool,

    /// Whether the per-option authorization hooks are enforced (`OPTIONS_AUTHORIZATION`).
    #[env("OPTIONS_AUTHORIZATION", default = false)]
    pub authorization_enabled: bool,

    /// Whether a bound [`OptionGate`](crate::OptionGate) is consulted too
    /// (`OPTIONS_AUTHORIZATION_GATE`).
    #[env("OPTIONS_AUTHORIZATION_GATE", default = false)]
    pub authorization_use_gate: bool,

    /// Whether the provider registers the migration (`OPTIONS_RUN_MIGRATIONS`); switch it off
    /// to copy the migration into the application.
    #[env("OPTIONS_RUN_MIGRATIONS", default = true)]
    pub run_migrations: bool,
}

impl OptionsConfig {
    /// The running application's settings; the defaults outside one.
    pub fn current() -> Self {
        Context::current()
            .and_then(|_| laravel::config().get::<Self>().cloned())
            .unwrap_or_default()
    }

    /// The cache store name, or `None` for the default store.
    pub fn store(&self) -> Option<&str> {
        self.cache_store
            .as_deref()
            .map(str::trim)
            .filter(|store| !store.is_empty())
    }

    /// The cache key prefix (`options` when blank).
    pub fn prefix(&self) -> &str {
        let prefix = self.cache_prefix.trim();
        if prefix.is_empty() { "options" } else { prefix }
    }

    /// Checks what the environment can't express: the owner key type, which must be the type
    /// this build stores (`uuid` and `ulid` need the `uuid-keys` / `ulid-keys` feature).
    pub fn validate(&self) -> Result<(), ConfigError> {
        let built = crate::keys::key_type();
        match self.key_type.trim().to_lowercase().as_str() {
            "" if built == "bigint" => Ok(()),
            given if given == built => Ok(()),
            "" | "bigint" | "uuid" | "ulid" => Err(ConfigError::invalid(
                "OPTIONS_KEY_TYPE",
                &self.key_type,
                format!(
                    "expected {built}, the type this build stores (enable the `uuid-keys` or `ulid-keys` feature for another)"
                ),
            )),
            _ => Err(ConfigError::not_one_of(
                "OPTIONS_KEY_TYPE",
                &self.key_type,
                &["bigint", "uuid", "ulid"],
            )),
        }
    }
}

/// How long a cached option value lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheTtl {
    /// This many seconds (at least 1).
    Seconds(u64),
    /// Until flushed (`forever`; PHP: `null`).
    Forever,
}

impl Default for CacheTtl {
    fn default() -> Self {
        Self::Seconds(3600)
    }
}

/// The field default's form: like [`FromStr`], falling back to one hour for a value that
/// doesn't parse (only the compile-time default comes this way).
impl From<&str> for CacheTtl {
    fn from(value: &str) -> Self {
        value.parse().unwrap_or_default()
    }
}

impl FromStr for CacheTtl {
    type Err = ConfigValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(Self::default());
        }
        if ["forever", "null", "(null)"]
            .iter()
            .any(|word| value.eq_ignore_ascii_case(word))
        {
            return Ok(Self::Forever);
        }
        match value.parse::<u64>() {
            Ok(seconds) if seconds >= 1 => Ok(Self::Seconds(seconds)),
            _ => Err(ConfigValueError(format!(
                "`{value}` isn't a cache lifetime: expected whole seconds of at least 1, or forever"
            ))),
        }
    }
}

impl fmt::Display for CacheTtl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Seconds(seconds) => write!(formatter, "{seconds}"),
            Self::Forever => formatter.write_str("forever"),
        }
    }
}
