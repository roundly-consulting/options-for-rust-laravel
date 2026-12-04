//! `OptionsFake`: in-memory values, recorded calls, the same checks as the real thing.

#![allow(missing_docs)]

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::{ApiToken, DarkMode, PerPage, Secret, Settings, Theme};
use laravel::event;
use laravel::testing::prelude::*;
use options_for_rust_laravel::data::OptionPayload;
use options_for_rust_laravel::events::OptionSet;
use options_for_rust_laravel::models::StoredOption;
use options_for_rust_laravel::{
    HasOptions, OptionGroup, OptionsApi, OptionsError, OptionsFake, Setting, acting_as, observer, options,
};
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::json;

async fn fake(app: &Application) -> laravel::Result<Arc<OptionsFake>> {
    let fake = Arc::new(OptionsFake::replacing(&*options().await?));
    app.swap_as(fake.clone() as Arc<dyn OptionsApi>);
    Ok(fake)
}

#[laravel::test(app = common::create)]
async fn the_fake_keeps_values_in_memory_and_records_writes(app: Application) -> laravel::Result<()> {
    let fake = fake(&app).await?;
    let events = event::fake();
    fake.assert_nothing_set();
    fake.assert_nothing_forgotten();
    fake.assert_nothing_imported();

    let team = common::team().await?;
    let owner = team.option_owner();
    assert_eq!(Theme::global().get().await?.as_deref(), Some("light"));
    Theme::global().set("dark").await?;
    team.option::<PerPage>().set(30).await?;
    ApiToken::global().set("s3cret").await?;

    assert_eq!(Theme::global().get().await?.as_deref(), Some("dark"));
    assert_eq!(PerPage::of(&team).get().await?, Some(30));
    assert_eq!(PerPage::global().get().await?, Some(15));
    assert_eq!(ApiToken::global().get().await?.as_deref(), Some("s3cret"));
    assert!(Theme::global().has().await?);
    fake.assert_set(&Theme::entry(), Some(&json!("dark")), None);
    fake.assert_set(&PerPage::entry(), None, Some(&owner));
    assert_eq!(fake.sets().len(), 3);

    Theme::global().forget().await?;
    assert!(!Theme::global().has().await?);
    fake.assert_forgotten(&Theme::entry(), None);
    assert_eq!(fake.forgotten().len(), 1);

    assert_eq!(StoredOption::query().count().await?, 0, "nothing reaches the database");
    events.assert_not_dispatched::<OptionSet>();
    fake.flush_cache().await?;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_fake_runs_validation_casts_and_observers(app: Application) -> laravel::Result<()> {
    let fake = fake(&app).await?;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let seen = heard.clone();
    options().await?.observe(
        &PerPage::entry(),
        observer(move |change| {
            let seen = seen.clone();
            async move {
                seen.lock().unwrap_or_else(PoisonError::into_inner).push(change.value);
                Ok(())
            }
        }),
    );
    let api = options().await?;
    api.set(&PerPage::entry(), json!("42"), None).await?;
    assert_eq!(api.get(&PerPage::entry(), None).await?, json!(42));
    assert!(matches!(PerPage::global().set(0).await, Err(OptionsError::Invalid(_))));
    Theme::global().forget().await?;
    assert_eq!(*heard.lock().unwrap_or_else(PoisonError::into_inner), vec![json!(42)]);

    let batch = api
        .set_many(
            vec![(Theme::entry(), json!("dark")), (PerPage::entry(), json!(0))],
            None,
        )
        .await;
    assert!(batch.is_err());
    assert_eq!(fake.sets().len(), 1, "a batch is checked before any write");
    api.set_many(
        vec![(Theme::entry(), json!("dark")), (DarkMode::entry(), json!(true))],
        None,
    )
    .await?;
    assert_eq!(fake.sets().len(), 3);

    assert_eq!(
        Theme::global().remember(async || "other".to_owned()).await?.as_deref(),
        Some("dark")
    );
    assert_eq!(DarkMode::global().remember(async || false).await?, Some(true));
    let group = api.group(Settings::entry()).all().await?;
    assert_eq!(group[2], ("theme".to_owned(), json!("dark")));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_fake_lists_exports_and_imports(app: Application) -> laravel::Result<()> {
    let fake = fake(&app).await?;
    let team = common::team().await?;
    let owner = team.option_owner();
    let api = options().await?;
    Theme::global().set("dark").await?;
    Theme::of(&team).set("blue").await?;

    assert_eq!(
        api.all(None).await?,
        vec![("theme".to_owned(), Some("dark".to_owned()))]
    );
    assert_eq!(
        api.all(Some(&owner)).await?,
        vec![("theme".to_owned(), Some("blue".to_owned()))]
    );
    assert_eq!(api.export(None, false).await?.len(), 2);
    assert_eq!(api.export(None, true).await?.len(), 1);
    assert_eq!(api.export(Some(&owner), false).await?[0].owner(), Some(owner.clone()));
    assert_eq!(api.export(Some(&ModelRef::new("team", 999)), false).await?, []);

    let count = api
        .import(vec![OptionPayload::scoped("per_page", Some("25".into()), Some(&owner))])
        .await?;
    assert_eq!(count, 1);
    assert_eq!(PerPage::of(&team).get().await?, Some(25));
    fake.assert_imported(None);
    fake.assert_imported(Some(&|payloads: &[OptionPayload]| payloads[0].key == "per_page"));
    assert_eq!(fake.imports().len(), 1);
    Ok(())
}

fn create_enforcing() -> Application {
    common::configure()
        .with_envs([("OPTIONS_AUTHORIZATION", "true")])
        .create()
}

#[laravel::test(app = create_enforcing)]
async fn the_fake_enforces_authorization_as_configured(app: Application) -> laravel::Result<()> {
    let _fake = fake(&app).await?;
    assert!(matches!(
        Secret::global().get().await,
        Err(OptionsError::UnauthorizedRead { .. })
    ));
    assert!(matches!(
        Secret::global().set("x").await,
        Err(OptionsError::UnauthorizedWrite { .. })
    ));
    assert!(matches!(
        Secret::global().forget().await,
        Err(OptionsError::UnauthorizedWrite { .. })
    ));
    assert!(matches!(
        Secret::global().has().await,
        Err(OptionsError::UnauthorizedRead { .. })
    ));

    let user = common::user().await?;
    let actor = Some(ModelRef::new("user", user.id));
    acting_as(actor.clone(), Secret::scoped(actor.clone()).set("mine")).await?;
    Theme::global().set("dark").await?;
    let api = options().await?;
    let listed = acting_as(actor.clone(), api.all(actor.as_ref())).await?;
    assert_eq!(listed.len(), 1);
    assert_eq!(
        api.all(actor.as_ref()).await?.len(),
        0,
        "a guest may not read the secret"
    );
    assert_eq!(api.all(None).await?.len(), 1);
    assert!(api.import(vec![OptionPayload::global("secret", None)]).await.is_err());
    Ok(())
}

#[test]
#[should_panic(expected = "Failed asserting that option [theme] was set.")]
fn assert_set_fails_without_a_write() {
    OptionsFake::default().assert_set(&Theme::entry(), None, None);
}

#[test]
#[should_panic(expected = "Failed asserting that option [theme] was forgotten.")]
fn assert_forgotten_fails_without_a_forget() {
    OptionsFake::default().assert_forgotten(&Theme::entry(), None);
}

#[test]
#[should_panic(expected = "Failed asserting that options were imported.")]
fn assert_imported_fails_without_an_import() {
    OptionsFake::default().assert_imported(None);
}
