//! Typed global and per-model options for Laravel Rust, the twin of `options-for-laravel`:
//! settings stored in one `options` table, globally or per owner model, with PHP-compatible
//! column values, encryption at rest, an in-request memo over a persistent cache, setting
//! groups, observers, opt-in authorization, events, import/export and console commands.
//!
//! Declare an option with [`Setting`], then read and write it:
//!
//! ```ignore
//! pub struct Theme;
//!
//! impl Setting for Theme {
//!     const KEY: &'static str = "theme";
//!     type Value = String;
//!
//!     fn default_value() -> Option<String> {
//!         Some("light".into())
//!     }
//! }
//!
//! Theme::of(&team).set("dark").await?;
//! assert_eq!(Theme::of(&team).get().await?.as_deref(), Some("dark"));
//! ```
//!
//! The public API comes in three layers that run the same code:
//!
//! - [`options()`]: the facade stand-in, resolving the [`OptionsApi`] contract from the
//!   container (a test can swap in [`OptionsFake`]); every handle goes through it;
//! - [`OptionsManager`]: the contract's implementation, for dependency injection;
//! - [`actions`]: the use cases themselves.
//!
//! Register [`OptionsServiceProvider`] in your application:
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(OptionsServiceProvider::new().option::<Theme>().owner::<Team>());
//! });
//! ```

use laravel::container::Inject;

pub mod actions;
mod authorization;
pub mod commands;
mod config;
mod contract;
pub mod data;
mod error;
pub mod events;
mod fake;
mod generators;
mod groups;
mod handles;
mod keys;
mod lenient;
mod manager;
pub mod models;
mod observers;
mod php;
mod provider;
mod registry;
mod setting;
mod storage;
mod store;
#[doc(hidden)]
pub mod value;

pub use authorization::{OptionGate, acting_as, current_actor, set_current_actor, without_authorization};
pub use config::{CacheTtl, OptionsConfig};
pub use contract::OptionsApi;
pub use error::OptionsError;
pub use fake::{OptionsFake, RecordedForget, RecordedSet};
pub use groups::{GroupEntry, OptionGroup, PendingGroup};
pub use handles::{HasOptions, OptionContext, OptionHandle, PendingOptions, typed};
pub use keys::{OwnerKey, key_type};
pub use manager::OptionsManager;
pub use observers::{Observer, OptionObservers, observer};
pub use package_toolkit_for_rust_laravel::async_trait;
/// The host-model soft-delete hook an owner model implements (`impl SoftDeletable for Team {}`).
pub use package_toolkit_for_rust_laravel::database::SoftDeletable;
pub use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};
pub use provider::OptionsServiceProvider;
pub use registry::OptionRegistry;
pub use setting::{OptionEntry, Setting};
pub use store::{GLOBAL_SCOPE, fingerprint, owner_scope};
pub use value::{Json, OptionValue};

/// The package's API, as registered in the container: the manager, or a fake in tests.
///
/// # Errors
///
/// [`NoApplication`](package_toolkit_for_rust_laravel::app::NoApplication) outside a running
/// application (a request, a command, a job or `Application::scope`), or before the provider
/// registered.
pub async fn options() -> laravel::Result<Inject<dyn OptionsApi>> {
    package_toolkit_for_rust_laravel::app::resolve::<dyn OptionsApi>().await
}

/// Alias of [`options()`], for teams that prefer the "setting" vocabulary.
///
/// # Errors
///
/// As [`options()`].
pub async fn setting() -> laravel::Result<Inject<dyn OptionsApi>> {
    options().await
}
