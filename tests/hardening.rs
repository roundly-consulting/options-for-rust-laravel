//! Fixes from the wave 2b dual review: stored values that don't fit, PHP-written empty arrays,
//! extreme cache lifetimes, non-canonical owner keys refused, the import race and the fake's parity.

#![allow(missing_docs)]

mod common;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use common::{Team, Theme};
use laravel::model::create;
use laravel::testing::prelude::*;
use options_for_rust_laravel::data::OptionPayload;
use options_for_rust_laravel::models::StoredOption;
use options_for_rust_laravel::{
    CacheTtl, HasOptions, Json, OptionValue, OptionsApi, OptionsConfig, OptionsError, OptionsFake, PendingOptions,
    Setting, options, owner_scope,
};
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Credentials {
    pub user: String,
    pub password: String,
}

pub struct SmtpCredentials;

impl Setting for SmtpCredentials {
    const KEY: &'static str = "smtp";
    type Value = Json<Credentials>;

    fn encrypted() -> bool {
        true
    }
}

pub struct Launch;

impl Setting for Launch {
    const KEY: &'static str = "launch_at";
    type Value = laravel::time::civil::Date;
}

async fn store_raw(key: &str, raw: String) -> laravel::Result<()> {
    create!(StoredOption {
        owner_type: None,
        owner_id: None,
        owner_scope: "global".to_owned(),
        key: key.to_owned(),
        value: Some(raw),
        meta: None,
        deleted_at: None,
    })
    .await?;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_encrypted_value_that_does_not_fit_never_reaches_the_error(_app: Application) -> laravel::Result<()> {
    store_raw("smtp", laravel::crypt::encrypt_string(r#"{"password":"hunter2"}"#)?).await?;
    let Err(error) = SmtpCredentials::global().get().await else {
        panic!("a value missing a field must not read");
    };
    assert!(!error.to_string().contains("hunter2"), "{error}");
    assert!(!format!("{error:?}").contains("hunter2"), "{error:?}");
    assert_eq!(laravel::Error::from(error).status().as_u16(), 500);

    store_raw("launch_at", laravel::crypt::encrypt_string("hunter2")?).await?;
    let Err(error) = Launch::global().get().await else {
        panic!("not a date");
    };
    assert_eq!(laravel::Error::from(error).status().as_u16(), 500);
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct WithMap {
    m: BTreeMap<String, i64>,
    v: Vec<String>,
}

#[test]
fn php_empty_arrays_read_as_empty_maps() -> Result<(), OptionsError> {
    assert_eq!(BTreeMap::<String, i64>::from_raw("[]")?, Some(BTreeMap::new()));
    assert_eq!(HashMap::<String, i64>::from_raw("[]")?, Some(HashMap::new()));
    assert_eq!(
        Json::<WithMap>::from_raw(r#"{"m":[],"v":[]}"#)?,
        Some(Json(WithMap {
            m: BTreeMap::new(),
            v: Vec::new()
        }))
    );
    assert_eq!(
        Json::<BTreeMap<String, BTreeMap<String, i64>>>::from_raw(r#"{"a":[]}"#)?,
        Some(Json([("a".to_owned(), BTreeMap::new())].into()))
    );
    // A PHP array whose keys are no longer a list (`array_filter`) reads as its values.
    assert_eq!(
        Vec::<String>::from_raw(r#"{"0":"a","2":"b"}"#)?,
        Some(vec!["a".to_owned(), "b".to_owned()])
    );
    Ok(())
}

fn create_with_huge_ttl() -> Application {
    common::configure()
        .with_envs([("OPTIONS_CACHE_TTL", "999999999999")])
        .create()
}

#[laravel::test(app = create_with_huge_ttl)]
async fn a_huge_cache_lifetime_reads_and_writes(_app: Application) -> laravel::Result<()> {
    assert_eq!(OptionsConfig::current().cache_ttl, CacheTtl::Seconds(999_999_999_999));
    assert_eq!(Theme::global().get().await?.as_deref(), Some("light"));
    Theme::global().set("dark").await?;
    Theme::global().forget().await?;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_non_canonical_owner_key_is_refused(app: Application) -> laravel::Result<()> {
    let team = app.scope(async || common::team().await).await?;
    let canonical = team.option_owner();
    let written = ModelRef::new("team", team.id.to_string());
    assert_eq!(owner_scope(Some(&written)), owner_scope(Some(&canonical)));
    app.scope(async || Theme::scoped(Some(written.clone())).set("dark").await)
        .await?;
    let read = app.scope(async || Theme::of(&team).get().await).await?;
    assert_eq!(read.as_deref(), Some("dark"));

    for spelling in [
        format!("0{}", team.id),
        format!("+{}", team.id),
        format!(" {}", team.id),
    ] {
        let other = ModelRef::new("team", spelling.clone());
        assert_ne!(owner_scope(Some(&other)), owner_scope(Some(&canonical)), "{spelling:?}");
        let written = app
            .scope(async || Theme::scoped(Some(other.clone())).set("blue").await)
            .await;
        assert!(
            matches!(written, Err(OptionsError::InvalidOwner { .. })),
            "{spelling:?}"
        );
    }
    let read = app.scope(async || Theme::of(&team).get().await).await?;
    assert_eq!(read.as_deref(), Some("dark"));
    Ok(())
}

async fn fake(app: &Application) -> laravel::Result<Arc<OptionsFake>> {
    let fake = Arc::new(OptionsFake::replacing(&*options().await?));
    app.swap_as(fake.clone() as Arc<dyn OptionsApi>);
    Ok(fake)
}

#[laravel::test(app = common::create)]
async fn the_fake_lists_in_write_order_and_refuses_owners_like_the_manager(app: Application) -> laravel::Result<()> {
    let fake = fake(&app).await?;
    let api = options().await?;
    let zeta = api.resolve("theme")?;
    let alpha = api.resolve("dark_mode")?;
    api.set(&zeta, json!("dark"), None).await?;
    api.set(&alpha, json!(true), None).await?;
    let keys: Vec<String> = fake.all(None).await?.into_iter().map(|(key, _)| key).collect();
    assert_eq!(keys, ["theme", "dark_mode"]);
    let exported: Vec<String> = fake
        .export(None, true)
        .await?
        .into_iter()
        .map(|payload| payload.key)
        .collect();
    assert_eq!(exported, ["theme", "dark_mode"]);

    let bad = ModelRef::new("team", "abc");
    assert!(matches!(
        fake.set(&zeta, json!("x"), Some(&bad)).await,
        Err(OptionsError::InvalidOwner { .. })
    ));
    assert!(matches!(
        fake.import(vec![OptionPayload::scoped("theme", Some("x".to_owned()), Some(&bad))])
            .await,
        Err(OptionsError::InvalidOwner { .. })
    ));

    // `"05"` is refused, as in the manager; `"5"` is owner 5.
    let team = common::team().await?;
    fake.set(&zeta, json!("blue"), Some(&team.option_owner())).await?;
    let written = ModelRef::new("team", team.id.to_string());
    assert_eq!(fake.get(&zeta, Some(&written)).await?, json!("blue"));
    let padded = ModelRef::new("team", format!("0{}", team.id));
    assert!(matches!(
        fake.set(&zeta, json!("red"), Some(&padded)).await,
        Err(OptionsError::InvalidOwner { .. })
    ));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn pending_options_reset_and_remember_by_key(_app: Application) -> laravel::Result<()> {
    let team: Team = common::team().await?;
    let pending: PendingOptions = team.options();
    assert_eq!(pending.remember("theme", json!("dark")).await?, json!("dark"));
    assert_eq!(pending.remember("theme", json!("blue")).await?, json!("dark"));
    pending.reset("theme").await?;
    assert!(!pending.has("theme").await?);
    let handle = pending.option("colour").await?;
    handle.set(json!("red")).await?;
    handle.reset().await?;
    assert!(!handle.has().await?);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_failing_observer_fails_the_write_after_it_is_stored_like_php(_app: Application) -> laravel::Result<()> {
    let events = laravel::event::fake();
    let api = options().await?;
    api.observe(
        &Theme::entry(),
        options_for_rust_laravel::observer(|_| async { Err(laravel::Error::msg("observer failed")) }),
    );
    // PHP: the row is written, `afterCommit` runs the observers first and the throw stops the
    // `OptionSet` dispatch; the caller sees the observer's exception.
    assert!(Theme::global().set("dark").await.is_err());
    assert!(
        StoredOption::query()
            .filter(StoredOption::key.eq("theme".to_owned()))
            .exists()
            .await?
    );
    events.assert_not_dispatched::<options_for_rust_laravel::events::OptionSet>();
    Ok(())
}
