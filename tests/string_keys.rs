//! Owners keyed by UUID or ULID (`OPTIONS_KEY_TYPE=uuid|ulid`), built with the `uuid-keys` /
//! `ulid-keys` feature: `cargo test --features sqlite,uuid-keys --test string_keys`.

#![cfg(any(feature = "uuid-keys", feature = "ulid-keys"))]

use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use options_for_rust_laravel::{
    ModelRef, OptionsError, OptionsServiceProvider, RefKey, Setting, key_type, options, owner_scope,
};
use serde_json::json;

/// The setting the tests store per owner.
pub struct Theme;

impl Setting for Theme {
    const KEY: &'static str = "theme";
    type Value = String;

    fn default_value() -> Option<String> {
        Some("light".into())
    }
}

fn configure() -> ApplicationBuilder {
    let builder = testing_for_rust_laravel::app::configure(
        env!("CARGO_MANIFEST_DIR"),
        OptionsServiceProvider::new().option::<Theme>(),
    );
    let builder = if std::env::var_os("DB_CONNECTION").is_some() {
        builder
    } else {
        builder.with_envs([("DB_CONNECTION", "sqlite"), ("DATABASE_URL", "sqlite::memory:")])
    };
    builder
        .with_envs([("CACHE_STORE", "memory"), ("OPTIONS_KEY_TYPE", key_type())])
        .refresh_database()
}

fn keyed() -> Application {
    configure().create()
}

fn team() -> ModelRef {
    let key = if key_type() == "uuid" {
        "0193b6a2-6f1e-7c3a-9d2b-4c5e6f708192"
    } else {
        "01HZY3M5Q8V2N4K6R9T0W1X2Y3"
    };
    ModelRef::new("team", RefKey::String(key.to_owned()))
}

#[laravel::test(app = keyed)]
async fn a_string_keyed_owner_has_its_own_scope(_app: Application) -> laravel::Result<()> {
    Theme::scoped(Some(team())).set("dark").await?;
    assert_eq!(Theme::scoped(Some(team())).get().await?.as_deref(), Some("dark"));
    assert_eq!(Theme::global().get().await?.as_deref(), Some("light"));
    assert_ne!(owner_scope(Some(&team())), owner_scope(None));

    let api = options().await?;
    let theme = api.resolve("theme")?;
    let integer = ModelRef::new("team", 5_i64);
    assert!(matches!(
        api.set(&theme, json!("blue"), Some(&integer)).await,
        Err(OptionsError::InvalidOwner { .. })
    ));
    Ok(())
}

#[laravel::test]
async fn the_boot_refuses_a_key_type_this_build_does_not_store() {
    let booted = configure().with_env("OPTIONS_KEY_TYPE", "bigint").create().boot().await;
    assert!(booted.is_err());
    keyed().boot().await.unwrap_or_else(|error| panic!("{error}"));
}

/// Q28: a ULID owner key is stored lower case, as PHP's `HasUlids` writes it, so a row PHP wrote
/// is found however the caller spells the key.
#[cfg(feature = "ulid-keys")]
#[laravel::test(app = keyed)]
async fn ulid_owner_keys_are_stored_and_matched_lower_case(_app: Application) -> laravel::Result<()> {
    let upper = team();
    let lower = ModelRef::new("team", RefKey::String(upper.id.to_string().to_lowercase()));
    Theme::scoped(Some(upper.clone())).set("dark").await?;
    let stored: Vec<String> = laravel::db::table("options")
        .select(["owner_id"])
        .pluck("owner_id")
        .await?;
    assert_eq!(stored, vec![upper.id.to_string().to_lowercase()]);
    assert_eq!(Theme::scoped(Some(lower)).get().await?.as_deref(), Some("dark"));
    Ok(())
}

/// A ULID owner key is read in one case, upper or lower, never mixed: one row answers to two
/// spellings at most (Laravel Rust 0.4's parser alone would take `01Hzy…`).
#[cfg(feature = "ulid-keys")]
#[laravel::test(app = keyed)]
async fn a_mixed_case_ulid_owner_key_is_refused(_app: Application) -> laravel::Result<()> {
    let mixed = ModelRef::new("team", RefKey::String("01Hzy3M5Q8V2N4K6R9T0W1X2Y3".to_owned()));
    let api = options().await?;
    let theme = api.resolve("theme")?;
    let refused = api.set(&theme, json!("blue"), Some(&mixed)).await;
    assert!(matches!(refused, Err(OptionsError::InvalidOwner { .. })), "{refused:?}");
    Ok(())
}
