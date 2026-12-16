use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::model::Model;
use package_toolkit_for_rust_laravel::database::SoftDeletable;

use crate::error::OptionsError;
use crate::groups::OptionGroup;
use crate::observers::OptionObservers;
use crate::registry::OptionRegistry;
use crate::setting::{OptionEntry, Setting};
use crate::{OptionsApi, OptionsConfig, OptionsManager};

laravel::db::migrations!(fn migrations = "database/migrations");

/// Registers the package: its config, the options migration, the commands and the API, with
/// the options, groups and owner models the application declares (the PHP twin's
/// `options.registry`, `options.groups` and morph map).
///
/// ```ignore
/// providers.add(
///     OptionsServiceProvider::new()
///         .option::<Theme>()
///         .group::<Appearance>()
///         .owner::<Team>()
///         .actor::<User>(),
/// );
/// ```
#[derive(Debug, Clone, Default)]
pub struct OptionsServiceProvider {
    registry: OptionRegistry,
}

impl OptionsServiceProvider {
    /// A provider with nothing registered yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `O` under its key, for string lookups and the commands.
    #[must_use]
    pub fn option<O: Setting>(self) -> Self {
        self.registry.option::<O>();
        self
    }

    /// Registers `entry` under `alias`.
    #[must_use]
    pub fn alias(self, alias: impl Into<String>, entry: OptionEntry) -> Self {
        self.registry.register(alias, entry);
        self
    }

    /// Registers a setting group under its key.
    #[must_use]
    pub fn group<G: OptionGroup>(self) -> Self {
        self.registry.group::<G>();
        self
    }

    /// Registers an owner model the commands' `--owner` and import authorization may look up. A
    /// trashed one (its `SoftDeletable::DELETED_AT` column set) is no record, as in PHP.
    #[must_use]
    pub fn owner<M: Model<Key = crate::keys::OwnerKey> + SoftDeletable>(self) -> Self {
        self.registry.owner::<M>();
        self
    }

    /// Registers the model the commands' `--as` resolves an actor from.
    #[must_use]
    pub fn actor<M: Model<Key = crate::keys::OwnerKey> + SoftDeletable>(self) -> Self {
        self.registry.actor::<M>();
        self
    }
}

impl ServiceProvider for OptionsServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        package_toolkit_for_rust_laravel::configure(config, env);
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let observers = OptionObservers::default();
        let manager = OptionsManager::new(self.registry.clone(), observers.clone());
        app.instance(self.registry.clone());
        app.instance(observers);
        app.instance(manager.clone());
        app.instance_as(Arc::new(manager) as Arc<dyn OptionsApi>);
        app.discover(env!("CARGO_CRATE_NAME"));
        if app.config().section::<OptionsConfig>().run_migrations {
            app.migrations().add(migrations());
        }
    }

    // The trait's `boot` is async; the check only reads the configuration.
    #[allow(clippy::unused_async_trait_impl)]
    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        app.config()
            .section::<OptionsConfig>()
            .validate()
            .map_err(OptionsError::from)?;
        Ok(())
    }
}
