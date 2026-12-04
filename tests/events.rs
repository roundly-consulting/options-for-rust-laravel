//! `OptionSet`, `OptionForgotten`, `OptionResolved` and the per-option observers.

#![allow(missing_docs)]

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::{PerPage, Team, Theme};
use laravel::event;
use laravel::testing::prelude::*;
use options_for_rust_laravel::data::{OptionChange, OptionChangeType};
use options_for_rust_laravel::events::{OptionForgotten, OptionResolved, OptionSet};
use options_for_rust_laravel::{HasOptions, Setting, observer, options};
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::json;

#[laravel::test(app = common::create)]
async fn writes_and_forgets_dispatch_their_events(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let team = common::team().await?;
    PerPage::of(&team).set(20).await?;
    team.option::<PerPage>().forget().await?;
    PerPage::global().get().await?;

    let owner = Some(ModelRef::new("team", team.id));
    events.assert_dispatched_where::<OptionSet>(|event| {
        event.key == "per_page" && event.value == json!(20) && event.owner == owner
    });
    events.assert_dispatched_where::<OptionForgotten>(|event| event.key == "per_page" && event.owner == owner);
    events.assert_not_dispatched::<OptionResolved>();
    let _: Option<Team> = None;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_option_set_event_carries_the_cast_value(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    options().await?.set(&PerPage::entry(), json!("42"), None).await?;
    events.assert_dispatched_where::<OptionSet>(|event| event.value == json!(42));
    Ok(())
}

fn create_resolving() -> Application {
    common::configure()
        .with_envs([("OPTIONS_EVENTS_RESOLVED", "true")])
        .create()
}

#[laravel::test(app = create_resolving)]
async fn reads_dispatch_option_resolved_when_enabled(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    Theme::global().get().await?;
    events.assert_dispatched_where::<OptionResolved>(|event| event.key == "theme" && event.value == json!("light"));
    Ok(())
}

fn create_silent() -> Application {
    common::configure()
        .with_envs([("OPTIONS_EVENTS_ENABLED", "false"), ("OPTIONS_EVENTS_RESOLVED", "true")])
        .create()
}

#[laravel::test(app = create_silent)]
async fn disabled_events_are_not_dispatched_but_observers_still_run(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let heard = Arc::new(Mutex::new(Vec::<OptionChange>::new()));
    let seen = heard.clone();
    options().await?.observe(
        &Theme::entry(),
        observer(move |change| {
            let seen = seen.clone();
            async move {
                seen.lock().unwrap_or_else(PoisonError::into_inner).push(change);
                Ok(())
            }
        }),
    );
    Theme::global().set("dark").await?;
    Theme::global().get().await?;
    Theme::global().forget().await?;

    events.assert_not_dispatched::<OptionSet>();
    events.assert_not_dispatched::<OptionResolved>();
    events.assert_not_dispatched::<OptionForgotten>();
    let heard = heard.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(heard.len(), 2);
    assert_eq!(heard[0].change_type, OptionChangeType::Set);
    assert_eq!(heard[0].value, json!("dark"));
    assert_eq!(heard[1].change_type, OptionChangeType::Forgotten);
    assert_eq!(heard[1].value, json!(null));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn observers_run_in_order_with_the_scope_and_can_be_removed(_app: Application) -> laravel::Result<()> {
    let heard = Arc::new(Mutex::new(Vec::<String>::new()));
    let api = options().await?;
    for name in ["first", "second"] {
        let seen = heard.clone();
        api.observe(
            &Theme::entry(),
            observer(move |change| {
                let seen = seen.clone();
                async move {
                    let owner = change
                        .owner
                        .map_or_else(String::new, |owner| format!("{}#{}", owner.kind, owner.id));
                    seen.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(format!("{name}:{}:{owner}", change.value));
                    Ok(())
                }
            }),
        );
    }
    let other = heard.clone();
    api.observe(
        &PerPage::entry(),
        observer(move |_| {
            let other = other.clone();
            async move {
                other
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push("per_page".into());
                Ok(())
            }
        }),
    );

    let team = common::team().await?;
    Theme::of(&team).set("dark").await?;
    Theme::of(&team).get().await?;
    let owner = format!("team#{}", team.id);
    assert_eq!(
        *heard.lock().unwrap_or_else(PoisonError::into_inner),
        vec![format!("first:\"dark\":{owner}"), format!("second:\"dark\":{owner}")]
    );

    api.forget_observers(&Theme::entry());
    Theme::global().set("blue").await?;
    PerPage::global().set(5).await?;
    assert_eq!(heard.lock().unwrap_or_else(PoisonError::into_inner).len(), 3);

    api.flush_observers();
    PerPage::global().set(6).await?;
    assert_eq!(heard.lock().unwrap_or_else(PoisonError::into_inner).len(), 3);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_failing_observer_fails_the_write(_app: Application) -> laravel::Result<()> {
    options().await?.observe(
        &Theme::entry(),
        observer(|_| async { Err(laravel::Error::msg("observer broke")) }),
    );
    let error = Theme::global().set("dark").await.err();
    assert!(error.is_some_and(|error| error.to_string().contains("observer broke")));
    Ok(())
}

#[test]
fn the_change_notice_serializes_without_class_names() {
    let change = OptionChange {
        key: "theme".into(),
        change_type: OptionChangeType::Forgotten,
        value: json!(null),
        owner: Some(ModelRef::new("team", 7)),
    };
    let json = serde_json::to_value(&change).unwrap_or_default();
    assert_eq!(
        json,
        json!({"key": "theme", "type": "forgotten", "value": null, "owner": {"type": "team", "id": 7}})
    );
    testing_for_rust_laravel::json::assert_no_class_names(&json);
}
