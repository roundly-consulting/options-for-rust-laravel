//! The `options:*` commands and the startup checks.

#![allow(missing_docs)]

mod common;

use common::{PerPage, Secret, Tags, Theme};
use laravel::testing::prelude::*;
use options_for_rust_laravel::{OptionsServiceProvider, Setting, without_authorization};

#[laravel::test(app = common::create)]
async fn list_shows_every_registered_option(app: Application) -> laravel::Result<()> {
    Theme::global().set("dark").await?;
    Tags::global().set(vec!["a".to_owned()]).await?;
    app.command("options:list")
        .await
        .assert_successful()
        .assert_output_contains("colour")
        .assert_output_contains("Dark_Mode")
        .assert_output_contains("dark")
        .assert_output_contains("[\"a\"]")
        .assert_output_contains("—")
        .assert_output_contains("false");

    let team = common::team().await?;
    Theme::of(&team).set("blue").await?;
    app.command(&format!("options:list --owner team --owner-id {}", team.id))
        .await
        .assert_successful()
        .assert_output_contains("blue");
    Ok(())
}

fn create_empty() -> Application {
    testing_for_rust_laravel::app::configure(common::DIR, OptionsServiceProvider::new())
        .with_envs([("DB_CONNECTION", "sqlite"), ("DATABASE_URL", "sqlite::memory:")])
        .refresh_database()
        .create()
}

#[laravel::test(app = create_empty)]
async fn list_says_when_nothing_is_registered(app: Application) -> laravel::Result<()> {
    app.command("options:list")
        .await
        .assert_successful()
        .assert_error_output_contains("No options are registered.");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn get_and_set_work_on_the_command_line(app: Application) -> laravel::Result<()> {
    app.command("options:get theme")
        .await
        .assert_successful()
        .assert_output_contains("light");
    app.command("options:set colour dark")
        .await
        .assert_successful()
        .assert_error_output_contains("Option [colour] updated.");
    assert_eq!(Theme::global().get().await?.as_deref(), Some("dark"));

    app.command("options:set per_page 30").await.assert_successful();
    assert_eq!(PerPage::global().get().await?, Some(30));
    app.command("options:get dark_mode")
        .await
        .assert_successful()
        .assert_output_contains("false");
    app.command("options:get ratio").await.assert_successful();

    app.command(r#"options:set tags '["x","y"]' --json"#)
        .await
        .assert_successful();
    assert_eq!(Tags::global().get().await?, Some(vec!["x".to_owned(), "y".to_owned()]));
    app.command("options:get tags")
        .await
        .assert_output_contains(r#"["x","y"]"#);
    app.command("options:set tags {oops --json")
        .await
        .assert_failed()
        .assert_error_output_contains("The value is not valid JSON:");

    app.command("options:set per_page 500")
        .await
        .assert_failed()
        .assert_error_output_contains("The value field must be between 1 and 100.");
    app.command("options:get missing")
        .await
        .assert_failed()
        .assert_error_output_contains("No option is registered under [missing].");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn owners_are_resolved_by_morph_name(app: Application) -> laravel::Result<()> {
    let team = common::team().await?;
    app.command(&format!("options:set theme blue --owner team --owner-id {}", team.id))
        .await
        .assert_successful();
    assert_eq!(Theme::of(&team).get().await?.as_deref(), Some("blue"));

    app.command("options:get theme --owner planet --owner-id 1")
        .await
        .assert_failed()
        .assert_error_output_contains("Invalid option owner [planet].");
    app.command("options:get theme --owner team")
        .await
        .assert_failed()
        .assert_error_output_contains("team (missing --owner-id)");
    app.command("options:get theme --owner team --owner-id 999")
        .await
        .assert_failed()
        .assert_error_output_contains("team (no record with --owner-id=999)");
    app.command("options:list --owner team").await.assert_failed();
    app.command("options:export --owner team").await.assert_failed();
    Ok(())
}

fn create_enforcing() -> Application {
    common::configure()
        .with_envs([("OPTIONS_AUTHORIZATION", "true")])
        .create()
}

#[laravel::test(app = create_enforcing)]
async fn commands_bypass_authorization_unless_run_as_an_actor(app: Application) -> laravel::Result<()> {
    app.command("options:set secret hidden").await.assert_successful();
    app.command("options:get secret")
        .await
        .assert_successful()
        .assert_output_contains("hidden");
    app.command("options:list")
        .await
        .assert_successful()
        .assert_output_contains("hidden");

    let user = common::user().await?;
    app.command(&format!("options:get secret --as {}", user.id))
        .await
        .assert_successful()
        .assert_output_contains("hidden");
    app.command(&format!("options:set secret mine --as {}", user.id))
        .await
        .assert_failed()
        .assert_error_output_contains("Not authorized to write option [secret].");
    app.command("options:get secret --as 999")
        .await
        .assert_failed()
        .assert_error_output_contains("user [999]");
    app.command("options:get secret --as abc").await.assert_failed();
    assert_eq!(
        without_authorization(Secret::global().get()).await?.as_deref(),
        Some("hidden")
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn export_and_import_go_through_a_file(app: Application) -> laravel::Result<()> {
    Theme::global().set("dark").await?;
    app.command("options:export")
        .await
        .assert_successful()
        .assert_output_contains(r#"[{"key":"theme","value":"dark","owner_type":null,"owner_id":null}]"#);

    let dir = std::env::temp_dir().join(format!("options-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("export-{}.json", laravel::str::random(8)));
    let path = path.to_string_lossy().into_owned();
    app.command(&format!("options:export --path {path}"))
        .await
        .assert_successful()
        .assert_error_output_contains(&format!("Options exported to {path}."));

    Theme::global().set("light").await?;
    app.command(&format!("options:import {path}"))
        .await
        .assert_successful()
        .assert_error_output_contains("Imported 1 option(s).");
    let read = app.scope(async || Theme::global().get().await).await?;
    assert_eq!(read.as_deref(), Some("dark"));
    std::fs::remove_file(&path)?;

    app.command(&format!("options:import {path}"))
        .await
        .assert_failed()
        .assert_error_output_contains("File not found:");
    let bad = dir.join(format!("bad-{}.json", laravel::str::random(8)));
    std::fs::write(&bad, "{oops")?;
    app.command(&format!("options:import {}", bad.to_string_lossy()))
        .await
        .assert_failed()
        .assert_error_output_contains("Invalid JSON payload");
    std::fs::remove_file(&bad)?;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn clear_cache_flushes_the_caches(app: Application) -> laravel::Result<()> {
    app.command("options:clear-cache")
        .await
        .assert_successful()
        .assert_error_output_contains("Option caches cleared.");
    let _ = Theme::entry();
    Ok(())
}

/// Boots an app with `name=value` and returns the boot error's message.
async fn refused(name: &'static str, value: &'static str) -> String {
    let app = common::configure().with_envs([(name, value)]).create();
    match app.boot().await {
        Ok(()) => panic!("{name}={value} booted"),
        Err(error) => error.to_string(),
    }
}

#[tokio::test]
async fn uuid_owner_keys_stop_the_boot() {
    let message = refused("OPTIONS_KEY_TYPE", "uuid").await;
    assert!(
        message.contains("expected bigint, the type this build stores"),
        "{message}"
    );
}

#[tokio::test]
async fn an_unknown_key_type_stops_the_boot() {
    let message = refused("OPTIONS_KEY_TYPE", "int").await;
    assert!(message.contains("expected one of: bigint, uuid, ulid"), "{message}");
}

#[test]
#[should_panic(expected = "OPTIONS_CACHE_TTL")]
fn a_junk_cache_lifetime_stops_the_boot() {
    let _ = common::configure().with_envs([("OPTIONS_CACHE_TTL", "0")]).create();
}

fn create_unmigrated() -> Application {
    common::configure()
        .with_envs([("OPTIONS_RUN_MIGRATIONS", "false"), ("OPTIONS_KEY_TYPE", " BigInt ")])
        .create()
}

#[laravel::test(app = create_unmigrated)]
async fn the_migration_can_be_switched_off(_app: Application) -> laravel::Result<()> {
    assert!(Theme::global().set("dark").await.is_err(), "no options table");
    Ok(())
}

/// Q25: a trashed owner is no record, as PHP's `Team::query()->find()` under `SoftDeletes` says.
#[laravel::test(app = common::create)]
async fn a_trashed_owner_is_not_resolved(app: Application) -> laravel::Result<()> {
    let team = common::team().await?;
    laravel::db::default_connection()?
        .query(laravel::db::AssertSqlSafe(format!(
            "update teams set deleted_at = CURRENT_TIMESTAMP where id = {}",
            team.id
        )))
        .statement()
        .await?;
    app.command(&format!("options:get theme --owner team --owner-id {}", team.id))
        .await
        .assert_failed()
        .assert_error_output_contains(&format!("team (no record with --owner-id={})", team.id));
    Ok(())
}
