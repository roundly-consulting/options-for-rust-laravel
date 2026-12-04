//! The two cache layers: the in-request memo and the generation-keyed persistent cache, and
//! how writes inside transactions reach them.

#![allow(missing_docs)]

mod common;

use std::sync::{Arc, Mutex};

use common::{ApiToken, Theme};
use laravel::cache;
use laravel::db;
use laravel::model::update;
use laravel::testing::prelude::*;
use options_for_rust_laravel::models::StoredOption;
use options_for_rust_laravel::{CacheTtl, OptionsConfig, OptionsError, Setting, fingerprint, observer, options};
use serde_json::{Value, json};

/// Changes the stored row behind the package's back, as another process would.
async fn overwrite(key: &str, value: &str) -> laravel::Result<()> {
    update!(StoredOption::query().filter(StoredOption::key.eq(key.to_owned())) {
        value: Some(value.to_owned()),
    })
    .await?;
    Ok(())
}

async fn cache_key(key: &str) -> laravel::Result<String> {
    let generation: Option<String> = cache::store("memory")?.get("options:generation").await?;
    Ok(format!(
        "options:{}:{}",
        generation.unwrap_or_default(),
        fingerprint(key, None)
    ))
}

#[laravel::test(app = common::create)]
async fn a_new_request_reads_the_persistent_cache_not_the_database(app: Application) -> laravel::Result<()> {
    app.scope(async || Theme::global().set("dark").await).await?;
    overwrite("theme", "changed").await?;

    let read = app.scope(async || Theme::global().get().await).await?;
    assert_eq!(read.as_deref(), Some("dark"));

    app.scope(async || options().await?.flush_cache().await).await?;
    let read = app.scope(async || Theme::global().get().await).await?;
    assert_eq!(read.as_deref(), Some("changed"));
    Ok(())
}

fn create_uncached() -> Application {
    common::configure()
        .with_envs([("OPTIONS_CACHE_ENABLED", "false")])
        .create()
}

#[laravel::test(app = create_uncached)]
async fn without_the_persistent_cache_each_request_reads_the_database(app: Application) -> laravel::Result<()> {
    app.scope(async || Theme::global().set("dark").await).await?;
    overwrite("theme", "changed").await?;
    let read = app.scope(async || Theme::global().get().await).await?;
    assert_eq!(read.as_deref(), Some("changed"));
    app.scope(async || options().await?.flush_cache().await).await?;
    app.scope(async || Theme::global().forget().await).await?;
    let read = app.scope(async || Theme::global().get().await).await?;
    assert_eq!(read.as_deref(), Some("light"));
    Ok(())
}

#[laravel::test(app = create_uncached)]
async fn one_request_memoises_what_it_read(app: Application) -> laravel::Result<()> {
    app.scope(async || {
        Theme::global().set("dark").await?;
        overwrite("theme", "changed").await?;
        assert_eq!(Theme::global().get().await?.as_deref(), Some("dark"));
        Ok::<_, OptionsError>(())
    })
    .await?;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_forget_replaces_the_cached_value(app: Application) -> laravel::Result<()> {
    app.scope(async || Theme::global().set("dark").await).await?;
    app.scope(async || Theme::global().get().await).await?;
    app.scope(async || Theme::global().forget().await).await?;
    let read = app.scope(async || Theme::global().get().await).await?;
    assert_eq!(read.as_deref(), Some("light"));

    let cached: Option<Value> = cache::store("memory")?.get(&cache_key("theme").await?).await?;
    assert_eq!(cached, Some(json!({"exists": false, "raw": null})));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_encrypted_value_is_cached_as_ciphertext(app: Application) -> laravel::Result<()> {
    app.scope(async || ApiToken::global().set("s3cret").await).await?;
    let cached: Option<Value> = cache::store("memory")?.get(&cache_key("api_token").await?).await?;
    let raw = cached
        .and_then(|cached| cached["raw"].as_str().map(str::to_owned))
        .unwrap_or_default();
    assert!(!raw.is_empty() && !raw.contains("s3cret"));
    let read = app.scope(async || ApiToken::global().get().await).await?;
    assert_eq!(read.as_deref(), Some("s3cret"));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_cache_entry_that_is_not_a_stored_value_is_read_again(app: Application) -> laravel::Result<()> {
    app.scope(async || Theme::global().set("dark").await).await?;
    let store = cache::store("memory")?;
    for junk in [
        json!("dark"),
        json!({"exists": "yes"}),
        json!({"exists": true, "raw": 5}),
    ] {
        store.put(&cache_key("theme").await?, junk, 60.seconds()).await?;
        overwrite("theme", "fresh").await?;
        let read = app.scope(async || Theme::global().get().await).await?;
        assert_eq!(read.as_deref(), Some("fresh"));
        overwrite("theme", "dark").await?;
        store.forget(&cache_key("theme").await?).await?;
    }
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_evicted_generation_starts_a_fresh_one(app: Application) -> laravel::Result<()> {
    app.scope(async || Theme::global().set("dark").await).await?;
    let before = cache_key("theme").await?;
    cache::store("memory")?.forget("options:generation").await?;
    overwrite("theme", "changed").await?;
    let read = app.scope(async || Theme::global().get().await).await?;
    assert_eq!(read.as_deref(), Some("changed"));
    assert_ne!(cache_key("theme").await?, before);
    Ok(())
}

fn create_forever() -> Application {
    common::configure()
        .with_envs([
            ("OPTIONS_CACHE_TTL", "forever"),
            ("OPTIONS_CACHE_STORE", "memory"),
            ("OPTIONS_CACHE_PREFIX", " "),
        ])
        .create()
}

#[laravel::test(app = create_forever)]
async fn the_cache_settings_are_read_from_the_environment(app: Application) -> laravel::Result<()> {
    let config = app.config().section::<OptionsConfig>().clone();
    assert_eq!(config.cache_ttl, CacheTtl::Forever);
    assert_eq!(config.store(), Some("memory"));
    assert_eq!(config.prefix(), "options");
    app.scope(async || Theme::global().set("dark").await).await?;
    let cached: Option<Value> = cache::store("memory")?.get(&cache_key("theme").await?).await?;
    assert_eq!(cached, Some(json!({"exists": true, "raw": "dark"})));
    Ok(())
}

#[test]
fn cache_lifetimes_parse_like_the_php_config() {
    assert_eq!("".parse::<CacheTtl>(), Ok(CacheTtl::Seconds(3600)));
    assert_eq!(" 60 ".parse::<CacheTtl>(), Ok(CacheTtl::Seconds(60)));
    assert_eq!("NULL".parse::<CacheTtl>(), Ok(CacheTtl::Forever));
    assert!("0".parse::<CacheTtl>().is_err());
    assert!("-5".parse::<CacheTtl>().is_err());
    assert!("soon".parse::<CacheTtl>().is_err());
    assert_eq!(CacheTtl::from("junk"), CacheTtl::Seconds(3600));
    assert_eq!(CacheTtl::Forever.to_string(), "forever");
    assert_eq!("Forever".parse::<CacheTtl>(), Ok(CacheTtl::Forever));
    assert_eq!(CacheTtl::Seconds(5).to_string(), "5");
}

#[laravel::test(app = common::create)]
async fn a_write_that_rolls_back_is_neither_cached_nor_announced(app: Application) -> laravel::Result<()> {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let seen = heard.clone();
    options().await?.observe(
        &Theme::entry(),
        observer(move |change| {
            let seen = seen.clone();
            async move {
                seen.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(change.value);
                Ok(())
            }
        }),
    );

    let result: laravel::Result<()> = app
        .scope(async || {
            db::transaction(async |_tx| {
                Theme::global().set("dark").await?;
                // Inside the transaction, this request reads its own write.
                assert_eq!(Theme::global().get().await?.as_deref(), Some("dark"));
                Err(laravel::Error::msg("roll back"))
            })
            .await
        })
        .await;
    assert!(result.is_err());

    let read = app.scope(async || Theme::global().get().await).await?;
    assert_eq!(read.as_deref(), Some("light"));
    assert!(
        heard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    );

    app.scope(async || {
        db::transaction(async |_tx| {
            Theme::global().set("blue").await?;
            Ok(())
        })
        .await
    })
    .await?;
    assert_eq!(
        *heard.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
        vec![json!("blue")]
    );
    Ok(())
}
