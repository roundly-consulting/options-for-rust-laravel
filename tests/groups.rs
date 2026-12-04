//! Setting groups and import/export.

#![allow(missing_docs)]

mod common;

use common::{ApiToken, DarkMode, PerPage, Settings, Team, Theme};
use laravel::testing::prelude::*;
use options_for_rust_laravel::data::OptionPayload;
use options_for_rust_laravel::models::StoredOption;
use options_for_rust_laravel::{GroupEntry, HasOptions, OptionEntry, OptionGroup, OptionsError, Setting, options};
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::{Value, json};

struct Plain;

impl OptionGroup for Plain {
    const KEY: &'static str = "billing-address";

    fn options() -> Vec<OptionEntry> {
        vec![ApiToken::entry()]
    }
}

#[test]
fn groups_have_php_defaults_and_order_their_options() {
    let group: GroupEntry = Plain::entry();
    assert_eq!(group.key(), "billing-address");
    assert_eq!(group.label(), "Billing Address");
    assert_eq!(group.description(), None);

    let settings = Settings::entry();
    assert_eq!(settings.label(), "General Settings");
    assert_eq!(settings.description().as_deref(), Some("The basics."));
    let keys: Vec<&str> = settings.options().iter().map(OptionEntry::key).collect();
    assert_eq!(keys, ["per_page", "dark_mode", "theme"], "by order, then declaration");
    let declared: Vec<&str> = settings.declared().iter().map(OptionEntry::key).collect();
    assert_eq!(declared, ["theme", "dark_mode", "per_page"]);
}

#[laravel::test(app = common::create)]
async fn a_group_reads_and_writes_one_scope(_app: Application) -> laravel::Result<()> {
    let team = common::team().await?;
    let group = team.option_group(Settings::entry());
    group.set([("theme", json!("dark")), ("per_page", json!(40))]).await?;

    assert_eq!(
        group.all().await?,
        vec![
            ("per_page".to_owned(), json!(40)),
            ("dark_mode".to_owned(), json!(false)),
            ("theme".to_owned(), json!("dark")),
        ]
    );
    assert_eq!(Theme::global().get().await?.as_deref(), Some("light"));
    assert_eq!(group.options().len(), 3);
    assert_eq!(group.group().key(), "general-settings");

    let api = options().await?;
    let global = api.group_named("general-settings")?;
    assert_eq!(global.all().await?[2], ("theme".to_owned(), json!("light")));
    assert_eq!(api.for_owner(None).group(Settings::entry()).all().await?.len(), 3);
    assert!(api.group(Plain::entry()).all().await.is_ok());
    let _: Option<Team> = None;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_group_write_is_checked_before_anything_is_written(_app: Application) -> laravel::Result<()> {
    let group = options().await?.group(Settings::entry());
    let unknown = group.set([("theme", json!("dark")), ("ratio", json!(1))]).await.err();
    assert_eq!(
        unknown.map(|error| error.to_string()).as_deref(),
        Some("Unknown option key [ratio] for group [general-settings].")
    );
    let invalid = group
        .set([("theme", json!("dark")), ("per_page", json!(0))])
        .await
        .err();
    assert!(matches!(invalid, Some(OptionsError::Invalid(_))));
    assert_eq!(StoredOption::query().count().await?, 0);

    let missing = options().await?.group_named("nope").err();
    assert_eq!(
        missing.map(|error| error.to_string()).as_deref(),
        Some("Invalid option group [nope]; expected an OptionGroup subclass.")
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_group_definition_describes_every_field(_app: Application) -> laravel::Result<()> {
    PerPage::global().set(30).await?;
    let definition = options().await?.group(Settings::entry()).definition().await?;
    let json = serde_json::to_value(&definition).unwrap_or_default();
    assert_eq!(
        json,
        json!({
            "key": "general-settings",
            "label": "General Settings",
            "description": "The basics.",
            "options": [
                {"key": "per_page", "label": "Per_Page", "help": null, "section": null, "order": 0,
                 "type": "integer", "encrypted": false, "current": 30, "default": 15},
                {"key": "dark_mode", "label": "Dark_Mode", "help": null, "section": "display", "order": 1,
                 "type": "boolean", "encrypted": false, "current": false, "default": false},
                {"key": "theme", "label": "Colour theme", "help": "How the app looks.", "section": null, "order": 2,
                 "type": "string", "encrypted": false, "current": "light", "default": "light"},
            ],
        })
    );
    testing_for_rust_laravel::json::assert_no_class_names(&json);

    let plain = options().await?.group(Plain::entry()).definition().await?;
    assert!(plain.options[0].encrypted);
    let _ = DarkMode::entry();
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_export_round_trips_through_an_import(app: Application) -> laravel::Result<()> {
    let team = common::team().await?;
    Theme::global().set("dark").await?;
    Theme::of(&team).set("blue").await?;
    ApiToken::global().set("s3cret").await?;
    PerPage::global().set(30).await?;
    PerPage::global().forget().await?;

    let api = options().await?;
    let owner = team.option_owner();
    assert_eq!(api.export(Some(&owner), false).await?.len(), 1);
    assert_eq!(api.export(None, true).await?.len(), 2);
    let json = api.export_json(None, false).await?;
    let rows: Value = serde_json::from_str(&json).unwrap_or_default();
    assert_eq!(
        rows[1],
        json!({"key": "theme", "value": "blue", "owner_type": "team", "owner_id": team.id})
    );

    // Into a fresh request after wiping the table: same values, ciphertext included.
    StoredOption::query().delete().await?;
    api.flush_cache().await?;
    assert_eq!(api.import_json(&json).await?, 3);
    assert_eq!(api.import_json(&json).await?, 3, "idempotent");
    assert_eq!(StoredOption::query().count().await?, 3);
    let (theme, token) = app
        .scope(async || Ok::<_, OptionsError>((Theme::of(&team).get().await?, ApiToken::global().get().await?)))
        .await?;
    assert_eq!(theme.as_deref(), Some("blue"));
    assert_eq!(token.as_deref(), Some("s3cret"));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_import_revives_forgotten_rows_and_updates_the_cache(app: Application) -> laravel::Result<()> {
    app.scope(async || {
        Theme::global().set("dark").await?;
        Theme::global().get().await?;
        Theme::global().forget().await
    })
    .await?;
    let api = options().await?;
    assert_eq!(
        api.import(vec![OptionPayload::global("theme", Some("imported".into()))])
            .await?,
        1
    );
    assert_eq!(
        Theme::global().get().await?.as_deref(),
        Some("imported"),
        "this request at once"
    );
    let next = app.scope(async || Theme::global().get().await).await?;
    assert_eq!(next.as_deref(), Some("imported"), "the next request via the cache");
    assert_eq!(StoredOption::query().count().await?, 1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn malformed_imports_are_refused_before_any_write(_app: Application) -> laravel::Result<()> {
    let api = options().await?;
    for (json, message) in [
        ("{oops", "Invalid JSON payload: Syntax error"),
        ("\"text\"", "Expected a JSON array of option rows."),
        ("[1]", "Each option row must be an array or an OptionPayload."),
        (
            r#"[{"key": "a", "value": "x"}, {"key": "b", "value": [1]}]"#,
            "The value of option row [b] must be a string, number, boolean or null, array given.",
        ),
    ] {
        let error = api.import_json(json).await.err();
        assert_eq!(error.map(|error| error.to_string()).as_deref(), Some(message));
    }
    let keyed = OptionPayload::list_from_json(r#"{"x": {"key": "a", "value": 1}}"#)?;
    assert_eq!(keyed, vec![OptionPayload::global("a", Some("1".into()))]);

    let bad_owner = api
        .import(vec![OptionPayload::scoped(
            "theme",
            None,
            Some(&ModelRef::new("team", "abc")),
        )])
        .await
        .err();
    assert!(matches!(bad_owner, Some(OptionsError::InvalidOwner { .. })));
    assert_eq!(StoredOption::query().count().await?, 0);
    Ok(())
}
