//! Reading and writing options: defaults, scopes, casts, validation, encryption, remember,
//! batches, string lookups and the stored rows.

#![allow(missing_docs)]

mod common;

use common::{
    ApiToken, DarkMode, Deadline, Launch, Mail, MailSettings, PerPage, Plan, PlanOption, Ratio, Tags, Team, Theme,
};
use laravel::testing::prelude::*;
use laravel::time::civil::{date, datetime};
use options_for_rust_laravel::models::StoredOption;
use options_for_rust_laravel::{GLOBAL_SCOPE, HasOptions, Json, OptionsError, Setting, options, owner_scope};
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::{Value, json};

async fn rows(key: &str) -> laravel::Result<Vec<StoredOption>> {
    StoredOption::query()
        .filter(StoredOption::key.eq(key.to_owned()))
        .order_by(StoredOption::id.asc())
        .get()
        .await
}

#[laravel::test(app = common::create)]
async fn an_unset_option_reads_its_default(_app: Application) -> laravel::Result<()> {
    assert_eq!(Theme::global().get().await?.as_deref(), Some("light"));
    assert_eq!(DarkMode::global().value().await?, Some(false));
    assert_eq!(Ratio::global().get().await?, None);
    assert!(!Theme::global().has().await?);
    assert_eq!(Theme::global().default_value().as_deref(), Some("light"));
    assert_eq!(Theme::global().key(), "theme");
    assert_eq!(Theme::global().readable(), "Theme");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_global_value_is_stored_as_one_row(_app: Application) -> laravel::Result<()> {
    Theme::global().set("dark").await?;
    assert_eq!(Theme::global().get().await?.as_deref(), Some("dark"));
    assert!(Theme::global().has().await?);

    let stored = rows("theme").await?;
    assert_eq!(stored.len(), 1);
    let row = &stored[0];
    assert!(row.is_global());
    assert_eq!(row.owner(), None);
    assert_eq!(row.owner_scope, GLOBAL_SCOPE);
    assert_eq!(row.value.as_deref(), Some("dark"));

    Theme::global().set("blue").await?;
    assert_eq!(rows("theme").await?.len(), 1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn owners_keep_their_own_values(_app: Application) -> laravel::Result<()> {
    let first = common::team().await?;
    let second = common::team().await?;
    Theme::global().set("dark").await?;
    first.option::<Theme>().set("blue").await?;

    assert_eq!(Theme::of(&first).get().await?.as_deref(), Some("blue"));
    assert_eq!(second.option::<Theme>().get().await?.as_deref(), Some("light"));
    assert_eq!(Theme::global().get().await?.as_deref(), Some("dark"));
    assert_eq!(Theme::of(&first).owner(), Some(&ModelRef::new("team", first.id)));

    let owned = rows("theme").await?;
    let row = owned
        .iter()
        .find(|row| !row.is_global())
        .unwrap_or_else(|| panic!("no owned row"));
    assert_eq!(row.owner_type.as_deref(), Some("team"));
    assert_eq!(row.owner_id, Some(first.id));
    assert_eq!(row.owner_scope, owner_scope(Some(&first.option_owner())));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn forgetting_reverts_to_the_default_and_a_write_revives_the_row(_app: Application) -> laravel::Result<()> {
    Theme::global().set("dark").await?;
    Theme::global().forget().await?;
    assert_eq!(Theme::global().get().await?.as_deref(), Some("light"));
    assert!(!Theme::global().has().await?);
    let trashed = rows("theme").await?;
    assert_eq!(trashed.len(), 1);
    assert!(trashed[0].is_trashed());

    Theme::global().set("blue").await?;
    let revived = rows("theme").await?;
    assert_eq!(revived.len(), 1, "the forgotten row is reused");
    assert!(!revived[0].is_trashed());
    assert_eq!(Theme::global().get().await?.as_deref(), Some("blue"));

    Theme::global().reset().await?;
    assert!(!Theme::global().has().await?);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_stored_null_is_stored_not_the_default(_app: Application) -> laravel::Result<()> {
    Theme::global().set_null().await?;
    assert!(Theme::global().has().await?);
    assert_eq!(Theme::global().get().await?, None);
    assert_eq!(rows("theme").await?[0].value, None);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn values_are_stored_in_the_php_column_form(_app: Application) -> laravel::Result<()> {
    DarkMode::global().set(true).await?;
    PerPage::global().set(25).await?;
    Ratio::global().set(0.1 + 0.2).await?;
    Tags::global().set(vec!["a/b".to_owned(), "ž".to_owned()]).await?;
    MailSettings::global()
        .set(Json(Mail {
            from: "hi@example.com".into(),
            name: "Hi".into(),
        }))
        .await?;
    Launch::global().set(date(2026, 3, 4)).await?;
    Deadline::global().set(datetime(2026, 3, 4, 5, 6, 7, 999)).await?;
    PlanOption::global().set(Plan::Pro).await?;

    let raw = async |key: &str| -> laravel::Result<Option<String>> { Ok(rows(key).await?[0].value.clone()) };
    assert_eq!(raw("dark_mode").await?.as_deref(), Some("1"));
    assert_eq!(raw("per_page").await?.as_deref(), Some("25"));
    assert_eq!(raw("ratio").await?.as_deref(), Some("0.3"));
    assert_eq!(raw("tags").await?.as_deref(), Some("[\"a\\/b\",\"\\u017e\"]"));
    assert_eq!(
        raw("mail.from").await?.as_deref(),
        Some(r#"{"from":"hi@example.com","name":"Hi"}"#)
    );
    assert_eq!(raw("launch").await?.as_deref(), Some("2026-03-04 00:00:00"));
    assert_eq!(raw("deadline").await?.as_deref(), Some("2026-03-04 05:06:07"));
    assert_eq!(raw("plan").await?.as_deref(), Some("pro"));

    assert_eq!(DarkMode::global().get().await?, Some(true));
    assert_eq!(PerPage::global().get().await?, Some(25));
    assert_eq!(Ratio::global().get().await?, Some(0.3));
    assert_eq!(
        Tags::global().get().await?,
        Some(vec!["a/b".to_owned(), "ž".to_owned()])
    );
    assert_eq!(
        MailSettings::global().get().await?.map(|mail| mail.0.name),
        Some("Hi".to_owned())
    );
    assert_eq!(Launch::global().get().await?, Some(date(2026, 3, 4)));
    assert_eq!(Deadline::global().get().await?, Some(datetime(2026, 3, 4, 5, 6, 7, 0)));
    assert_eq!(PlanOption::global().get().await?, Some(Plan::Pro));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn validation_refuses_a_value_before_anything_is_stored(_app: Application) -> laravel::Result<()> {
    let error = PerPage::global().set(500).await.err();
    let Some(OptionsError::Invalid(errors)) = error else {
        panic!("expected a validation error, got {error:?}");
    };
    assert_eq!(errors.errors()["value"], ["The value field must be between 1 and 100."]);
    assert!(rows("per_page").await?.is_empty());
    assert_eq!(PerPage::global().get().await?, Some(15));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_value_of_the_wrong_type_is_refused(_app: Application) -> laravel::Result<()> {
    let api = options().await?;
    let error = api.set(&Tags::entry(), json!({"not": "a list"}), None).await.err();
    assert!(matches!(error, Some(OptionsError::InvalidValue { .. })), "{error:?}");
    // A scalar reaches a typed option the way PHP's casts take it.
    api.set(&PerPage::entry(), json!("42"), None).await?;
    assert_eq!(PerPage::global().get().await?, Some(42));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_encrypted_option_is_never_stored_in_plaintext(_app: Application) -> laravel::Result<()> {
    ApiToken::global().set("s3cret").await?;
    let raw = rows("api_token").await?[0].value.clone().unwrap_or_default();
    assert!(!raw.contains("s3cret"));
    assert_eq!(laravel::crypt::decrypt_string(&raw)?, "s3cret");
    assert_eq!(ApiToken::global().get().await?.as_deref(), Some("s3cret"));

    options().await?.flush_cache().await?;
    assert_eq!(ApiToken::global().get().await?.as_deref(), Some("s3cret"));
    let exported = options().await?.export_json(None, true).await?;
    assert!(!exported.contains("s3cret"), "exports keep ciphertext");

    ApiToken::global().set_null().await?;
    assert_eq!(rows("api_token").await?[0].value, None);
    assert_eq!(ApiToken::global().get().await?, None);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn remember_stores_once_and_returns_the_stored_value(_app: Application) -> laravel::Result<()> {
    assert_eq!(
        Theme::global().remember(async || "first".to_owned()).await?.as_deref(),
        Some("first")
    );
    assert_eq!(
        Theme::global().remember(async || "second".to_owned()).await?.as_deref(),
        Some("first")
    );

    Theme::global().forget().await?;
    assert_eq!(
        Theme::global().remember(async || "third".to_owned()).await?.as_deref(),
        Some("third")
    );
    assert_eq!(rows("theme").await?.len(), 1);

    let handle = options().await?.option("colour")?;
    assert_eq!(handle.remember(json!("ignored")).await?, json!("third"));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn set_if_absent_keeps_a_live_value_and_revives_a_forgotten_row(_app: Application) -> laravel::Result<()> {
    let api = options().await?;
    api.set_if_absent(&Theme::entry(), json!("first"), None).await?;
    api.set_if_absent(&Theme::entry(), json!("second"), None).await?;
    assert_eq!(Theme::global().get().await?.as_deref(), Some("first"));

    Theme::global().forget().await?;
    api.set_if_absent(&Theme::entry(), json!("third"), None).await?;
    assert_eq!(Theme::global().get().await?.as_deref(), Some("third"));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_batch_writes_all_or_nothing(_app: Application) -> laravel::Result<()> {
    let team = common::team().await?;
    let scope = team.options();
    let error = scope
        .set_many([("theme", json!("dark")), ("per_page", json!(500))])
        .await
        .err();
    assert!(matches!(error, Some(OptionsError::Invalid(_))), "{error:?}");
    assert!(rows("theme").await?.is_empty(), "nothing is written");

    scope
        .set_many([("colour", json!("dark")), ("per_page", json!(30))])
        .await?;
    assert_eq!(team.option::<Theme>().get().await?.as_deref(), Some("dark"));
    assert_eq!(team.option::<PerPage>().get().await?, Some(30));

    let unknown = scope.set_many([("nope", json!(1))]).await.err();
    assert_eq!(
        unknown.map(|error| error.to_string()).as_deref(),
        Some("Invalid class name provided for option selection. [nope]")
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn string_lookups_go_through_the_registry(_app: Application) -> laravel::Result<()> {
    let team = common::team().await?;
    let scope = options().await?.for_owner(Some(team.option_owner()));
    scope.set("colour", json!("green")).await?;
    assert_eq!(scope.get("theme").await?, json!("green"));
    assert!(scope.has("colour").await?);
    assert_eq!(
        scope.many(&["theme", "dark_mode"]).await?,
        vec![
            ("theme".to_owned(), json!("green")),
            ("dark_mode".to_owned(), json!(false))
        ]
    );
    assert_eq!(scope.all().await?, vec![("theme".to_owned(), Some("green".to_owned()))]);
    assert_eq!(scope.export().await?.len(), 1);
    assert_eq!(scope.setting::<Theme>().get().await?.as_deref(), Some("green"));
    let handle = scope.option("colour").await?;
    assert_eq!(handle.key(), "theme");
    assert_eq!(handle.readable(), "Theme");
    assert_eq!(handle.default_value(), json!("light"));
    assert_eq!(handle.entry(), Theme::entry());
    handle.set(json!("red")).await?;
    assert_eq!(handle.get().await?, json!("red"));
    assert!(handle.has().await?);
    scope.forget("theme").await?;
    assert!(!handle.has().await?);
    handle.forget().await?;

    let api = options().await?;
    assert_eq!(api.registered().len(), 12);
    assert_eq!(api.resolve("colour")?, Theme::entry());
    assert_eq!(
        api.resolve("App\\Options\\Missing")
            .err()
            .map(|error| error.to_string())
            .as_deref(),
        Some("Invalid class name provided for option selection. [App\\Options\\Missing]")
    );
    let many = api.many(&[Theme::entry(), PerPage::entry()], None).await?;
    assert_eq!(many[1], ("per_page".to_owned(), json!(15)));
    api.reset(&Theme::entry(), None).await?;

    api.register("runtime", Ratio::entry());
    assert_eq!(api.resolve("runtime")?.key(), "ratio");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn all_lists_one_scope_in_insertion_order(_app: Application) -> laravel::Result<()> {
    let team = common::team().await?;
    Theme::global().set("dark").await?;
    PerPage::global().set(20).await?;
    Theme::of(&team).set("blue").await?;
    DarkMode::global().set(true).await?;
    DarkMode::global().forget().await?;

    let api = options().await?;
    assert_eq!(
        api.all(None).await?,
        vec![
            ("theme".to_owned(), Some("dark".to_owned())),
            ("per_page".to_owned(), Some("20".to_owned()))
        ]
    );
    assert_eq!(
        api.all(Some(&team.option_owner())).await?,
        vec![("theme".to_owned(), Some("blue".to_owned()))]
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_typed_value_reads_through_the_erased_api(_app: Application) -> laravel::Result<()> {
    let team = common::team().await?;
    Tags::of(&team).set(vec!["x".to_owned()]).await?;
    let value: Value = options().await?.get(&Tags::entry(), Some(&team.option_owner())).await?;
    assert_eq!(value, json!(["x"]));
    assert_eq!(
        options_for_rust_laravel::typed::<Vec<String>>(&value)?,
        Some(vec!["x".to_owned()])
    );
    let _: Option<Team> = None;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_owner_without_an_integer_key_is_refused(_app: Application) -> laravel::Result<()> {
    let owner = ModelRef::new("team", "abc");
    let error = Theme::scoped(Some(owner)).set("dark").await.err();
    assert!(matches!(error, Some(OptionsError::InvalidOwner { .. })), "{error:?}");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_factory_builds_rows_the_options_read(_app: Application) -> laravel::Result<()> {
    let team = common::team().await?;
    let owner = team.option_owner();
    StoredOption::factory()
        .for_owner(&owner)
        .key("theme")
        .value(Some("from-factory"))
        .with_meta(json!({"source": "seed"}))
        .create()
        .await?;
    StoredOption::factory()
        .global()
        .key("per_page")
        .value(Some("12abc"))
        .create()
        .await?;
    StoredOption::factory().create().await?;

    assert_eq!(Theme::of(&team).get().await?.as_deref(), Some("from-factory"));
    assert_eq!(PerPage::global().get().await?, Some(12));
    let row = &rows("theme").await?[0];
    assert_eq!(row.owner(), Some(owner));
    assert_eq!(row.meta, Some(json!({"source": "seed"})));
    Ok(())
}
