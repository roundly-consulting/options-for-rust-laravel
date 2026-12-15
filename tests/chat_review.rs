//! The claude.ai chat review findings (2026-12-15), pinned.

#![allow(missing_docs)]

mod common;

use std::sync::Arc;

use common::{PerPage, PlanOption, Ratio, Tags, Theme};
use laravel::model::update;
use laravel::testing::prelude::*;
use options_for_rust_laravel::models::StoredOption;
use options_for_rust_laravel::{OptionsApi, OptionsError, OptionsFake, Setting, acting_as, options};
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::{Value, json};

/// Anyone may write; nobody may read.
pub struct WriteOnly;

impl Setting for WriteOnly {
    const KEY: &'static str = "write_only";
    type Value = String;

    fn authorize_read(_actor: Option<&ModelRef>, _owner: Option<&ModelRef>) -> bool {
        false
    }
}

pub struct Small;

impl Setting for Small {
    const KEY: &'static str = "small";
    type Value = i32;
}

fn create() -> Application {
    common::create()
}

fn create_enforcing() -> Application {
    common::configure()
        .with_envs([("OPTIONS_AUTHORIZATION", "true")])
        .create()
}

async fn register() -> laravel::Result<Arc<dyn OptionsApi>> {
    let api: Arc<dyn OptionsApi> = options().await?.into();
    api.registry().option::<WriteOnly>();
    api.registry().option::<Small>();
    Ok(api)
}

/// Changes the stored row behind the package's back, as another process would.
async fn overwrite(key: &str, value: &str) -> laravel::Result<()> {
    update!(StoredOption::query().filter(StoredOption::key.eq(key.to_owned())) {
        value: Some(value.to_owned()),
    })
    .await?;
    Ok(())
}

async fn fake(app: &Application) -> laravel::Result<Arc<OptionsFake>> {
    let fake = Arc::new(OptionsFake::replacing(&*options().await?));
    app.swap_as(fake.clone() as Arc<dyn OptionsApi>);
    Ok(fake)
}

#[laravel::test(app = create)]
async fn f1_a_value_that_is_no_case_or_no_list_is_refused_not_stored_as_null(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let api = options().await?;
    api.set(&PlanOption::entry(), json!("pro"), None).await?;
    let refused = api.set(&PlanOption::entry(), json!("bogus"), None).await;
    assert!(matches!(refused, Err(OptionsError::InvalidValue { .. })), "{refused:?}");
    assert_eq!(api.get(&PlanOption::entry(), None).await?, json!("pro"));

    api.set(&Tags::entry(), json!(["a"]), None).await?;
    let refused = api.set(&Tags::entry(), json!("foo"), None).await;
    assert!(matches!(refused, Err(OptionsError::InvalidValue { .. })), "{refused:?}");
    assert_eq!(api.get(&Tags::entry(), None).await?, json!(["a"]));

    // `null` is still a stored null.
    api.set(&PlanOption::entry(), Value::Null, None).await?;
    assert_eq!(api.get(&PlanOption::entry(), None).await?, Value::Null);
    Ok(())
}

#[laravel::test(app = create_enforcing)]
async fn f3_the_fake_writes_if_absent_like_the_real_manager(app: Application) -> laravel::Result<()> {
    let actor = ModelRef::of(&common::user().await?);
    let real = register().await?;
    real.set(&PerPage::entry(), json!(20), None).await.ok();
    let outcomes = |api: Arc<dyn OptionsApi>| {
        let actor = actor.clone();
        async move {
            acting_as(Some(actor), async {
                let write_only = api.set_if_absent(&WriteOnly::entry(), json!("x"), None).await;
                let invalid = api.set_if_absent(&PerPage::entry(), json!(500), None).await;
                (format!("{write_only:?}"), format!("{invalid:?}"))
            })
            .await
        }
    };
    let from_real = outcomes(real.clone()).await;
    let fake = fake(&app).await?;
    let from_fake = outcomes(fake as Arc<dyn OptionsApi>).await;
    assert!(from_real.0.starts_with("Ok"), "{from_real:?}");
    assert!(from_real.1.starts_with("Err(Invalid"), "{from_real:?}");
    assert_eq!(from_fake, from_real);
    Ok(())
}

#[laravel::test(app = create)]
async fn f4_a_non_finite_float_is_refused(app: Application) -> laravel::Result<()> {
    Ratio::global().set(1.5).await?;
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(Ratio::global().set(value).await.is_err(), "{value} was stored");
    }
    assert_eq!(Ratio::global().get().await?, Some(1.5));
    let api = options().await?;
    for raw in ["Infinity", "NaN"] {
        assert!(
            api.set(&Ratio::entry(), json!(raw), None).await.is_err(),
            "{raw} was stored"
        );
    }
    // A stored infinity (written outside the package) is an error on read, never `null`.
    overwrite("ratio", "Infinity").await?;
    api.flush_cache().await?;
    assert!(app.scope(async || Ratio::global().get().await).await.is_err());
    Ok(())
}

#[laravel::test(app = create)]
async fn f5_an_out_of_range_integer_is_refused_on_write(app: Application) -> laravel::Result<()> {
    let api = register().await?;
    api.set(&Small::entry(), json!(7), None).await?;
    for value in [json!(5_000_000_000_i64), json!("5000000000"), json!(-5_000_000_000_i64)] {
        let refused = api.set(&Small::entry(), value.clone(), None).await;
        assert!(
            matches!(refused, Err(OptionsError::InvalidValue { .. })),
            "{value}: {refused:?}"
        );
    }
    assert_eq!(api.get(&Small::entry(), None).await?, json!(7));
    // Reads still clamp a stored value out of range.
    overwrite("small", "99999999999").await?;
    api.flush_cache().await?;
    assert_eq!(app.scope(async || Small::global().get().await).await?, Some(i32::MAX));
    Ok(())
}

#[laravel::test(app = create)]
async fn f6_the_fake_keeps_a_forgotten_option_in_place(app: Application) -> laravel::Result<()> {
    let sequence = |api: Arc<dyn OptionsApi>| async move {
        api.set(&Theme::entry(), json!("dark"), None).await?;
        api.set(&Ratio::entry(), json!(2.5), None).await?;
        api.forget(&Theme::entry(), None).await?;
        api.set(&Theme::entry(), json!("light"), None).await?;
        let all: Vec<String> = api.all(None).await?.into_iter().map(|(key, _)| key).collect();
        let export: Vec<String> = api
            .export(None, true)
            .await?
            .into_iter()
            .map(|payload| payload.key)
            .collect();
        Ok::<_, OptionsError>((all, export))
    };
    let real = sequence(options().await?.into()).await?;
    assert_eq!(real.0, ["theme", "ratio"]);
    laravel::db::table("options").delete().await?;
    let fake = fake(&app).await?;
    let faked = sequence(fake as Arc<dyn OptionsApi>).await?;
    assert_eq!(faked, real);
    Ok(())
}
