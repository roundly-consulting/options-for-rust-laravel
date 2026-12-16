//! Shared test helpers: the host models, the options the tests declare and the test app.

#![allow(dead_code, missing_docs, clippy::missing_panics_doc)]

use laravel::foundation::ApplicationBuilder;
use laravel::model::{create, model};
use laravel::time::Timestamp;
use laravel::time::civil::{Date, DateTime};
use laravel::validation::InvalidInput;
use options_for_rust_laravel::{
    HasOptions, Json, OptionEntry, OptionGroup, OptionsServiceProvider, Setting, option_enum,
};
use package_toolkit_for_rust_laravel::database::SoftDeletable;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DIR: &str = env!("CARGO_MANIFEST_DIR");

laravel::db::migrations!(fn host_migrations = "tests/migrations");

#[model(table = "users", morph = "user")]
pub struct User {
    pub id: i64,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl HasOptions for User {}

impl SoftDeletable for User {}

#[model(table = "teams", morph = "team")]
pub struct Team {
    pub id: i64,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl HasOptions for Team {}

impl SoftDeletable for Team {
    const DELETED_AT: Option<&'static str> = Some("deleted_at");
}

pub struct Theme;

impl Setting for Theme {
    const KEY: &'static str = "theme";
    type Value = String;

    fn default_value() -> Option<String> {
        Some("light".into())
    }

    fn label() -> String {
        "Colour theme".into()
    }

    fn help() -> Option<String> {
        Some("How the app looks.".into())
    }

    fn order() -> i64 {
        2
    }
}

pub struct DarkMode;

impl Setting for DarkMode {
    const KEY: &'static str = "dark_mode";
    type Value = bool;

    fn default_value() -> Option<bool> {
        Some(false)
    }

    fn section() -> Option<String> {
        Some("display".into())
    }

    fn order() -> i64 {
        1
    }
}

pub struct PerPage;

impl Setting for PerPage {
    const KEY: &'static str = "per_page";
    type Value = i64;

    fn default_value() -> Option<i64> {
        Some(15)
    }

    // The hook may await (a database check); this one needn't.
    #[allow(clippy::unused_async_trait_impl)]
    async fn validate(value: Option<&i64>) -> Result<(), InvalidInput> {
        match value {
            Some(value) if !(1..=100).contains(value) => {
                Err(InvalidInput::new().with("value", "The value field must be between 1 and 100."))
            }
            _ => Ok(()),
        }
    }
}

pub struct Ratio;

impl Setting for Ratio {
    const KEY: &'static str = "ratio";
    type Value = f64;
}

pub struct ApiToken;

impl Setting for ApiToken {
    const KEY: &'static str = "api_token";
    type Value = String;

    fn encrypted() -> bool {
        true
    }
}

pub struct Tags;

impl Setting for Tags {
    const KEY: &'static str = "tags";
    type Value = Vec<String>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mail {
    pub from: String,
    pub name: String,
}

pub struct MailSettings;

impl Setting for MailSettings {
    const KEY: &'static str = "mail.from";
    type Value = Json<Mail>;
}

pub struct Launch;

impl Setting for Launch {
    const KEY: &'static str = "launch";
    type Value = Date;
}

pub struct Deadline;

impl Setting for Deadline {
    const KEY: &'static str = "deadline";
    type Value = DateTime;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Plan {
    Free,
    Pro,
}

option_enum!(Plan);

pub struct PlanOption;

impl Setting for PlanOption {
    const KEY: &'static str = "plan";
    type Value = Plan;
}

/// Only the owner itself may write; anyone may read except a guest.
pub struct Secret;

impl Setting for Secret {
    const KEY: &'static str = "secret";
    type Value = String;

    fn authorize_read(actor: Option<&ModelRef>, _owner: Option<&ModelRef>) -> bool {
        actor.is_some()
    }

    fn authorize_write(actor: Option<&ModelRef>, owner: Option<&ModelRef>) -> bool {
        actor.is_some() && actor == owner
    }
}

pub struct Settings;

impl OptionGroup for Settings {
    const KEY: &'static str = "general-settings";

    fn description() -> Option<String> {
        Some("The basics.".into())
    }

    fn options() -> Vec<OptionEntry> {
        vec![Theme::entry(), DarkMode::entry(), PerPage::entry()]
    }
}

/// The provider with every test option, the groups and the host models.
pub fn provider() -> OptionsServiceProvider {
    OptionsServiceProvider::new()
        .option::<Theme>()
        .option::<DarkMode>()
        .option::<PerPage>()
        .option::<Ratio>()
        .option::<ApiToken>()
        .option::<Tags>()
        .option::<MailSettings>()
        .option::<Launch>()
        .option::<Deadline>()
        .option::<PlanOption>()
        .option::<Secret>()
        .alias("colour", Theme::entry())
        .group::<Settings>()
        .owner::<Team>()
        .actor::<User>()
}

/// A test application with the package and a fresh database: in-memory SQLite, unless the
/// process names one (`DB_CONNECTION` + `DATABASE_URL`, as the PostgreSQL and MySQL CI legs do).
/// The in-memory cache store, and a fixed application key for encrypted options.
pub fn configure() -> ApplicationBuilder {
    let builder = testing_for_rust_laravel::app::configure(DIR, provider());
    let builder = if std::env::var_os("DB_CONNECTION").is_some() {
        builder
    } else {
        builder.with_envs([("DB_CONNECTION", "sqlite"), ("DATABASE_URL", "sqlite::memory:")])
    };
    builder
        .with_envs([
            ("CACHE_STORE", "memory"),
            ("APP_KEY", "base64:BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc="),
        ])
        .with_migrations(host_migrations())
        .refresh_database()
}

/// [`configure`]d and created.
pub fn create() -> laravel::Application {
    configure().create()
}

/// A golden contract fixture.
pub fn golden(name: &str) -> Value {
    testing_for_rust_laravel::goldens::json(DIR, &format!("contract/{name}.json"))
}

pub async fn team() -> laravel::Result<Team> {
    create!(Team {}).await
}

pub async fn user() -> laravel::Result<User> {
    create!(User {}).await
}

/// Whether the test database is SQLite (the default) rather than a CI leg's engine.
pub fn on_sqlite() -> bool {
    laravel::db::default_connection().is_ok_and(|connection| connection.driver() == laravel::db::Driver::Sqlite)
}
