//! The value types' column forms, and the registry's lookups.

#![allow(missing_docs)]

mod common;

use std::collections::{BTreeMap, HashMap};

use common::{Settings, Team, Theme};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::{date, datetime};
use options_for_rust_laravel::{
    Json, OptionGroup, OptionObservers, OptionRegistry, OptionValue, OptionsError, Setting, observer,
};
use serde_json::{Value, json};

#[test]
fn narrow_integers_saturate_like_a_cast() -> Result<(), OptionsError> {
    assert_eq!(i32::from_raw("12")?, Some(12));
    assert_eq!(i32::from_raw("99999999999")?, Some(i32::MAX));
    assert_eq!(i32::from_raw("-99999999999")?, Some(i32::MIN));
    assert_eq!(7_i32.to_raw()?, "7");
    assert_eq!(u32::from_raw("-4")?, Some(0));
    assert_eq!(u32::from_raw("99999999999")?, Some(u32::MAX));
    assert_eq!(u32::from_raw("8")?, Some(8));
    assert_eq!(8_u32.to_raw()?, "8");
    Ok(())
}

#[test]
fn collections_are_json_columns() -> Result<(), OptionsError> {
    let map: BTreeMap<String, i64> = [("b".to_owned(), 2), ("a".to_owned(), 1)].into_iter().collect();
    assert_eq!(map.to_raw()?, r#"{"a":1,"b":2}"#);
    assert_eq!(
        BTreeMap::<String, i64>::from_raw(r#"{"x":5}"#)?,
        Some([("x".to_owned(), 5)].into())
    );
    let hashed: HashMap<String, bool> = [("on".to_owned(), true)].into_iter().collect();
    assert_eq!(hashed.to_raw()?, r#"{"on":true}"#);
    assert_eq!(HashMap::<String, bool>::from_raw("null")?, None);
    assert_eq!(Json(vec![1, 2]).to_raw()?, "[1,2]");
    assert_eq!(Json::<Vec<i64>>::from_raw("[3]")?, Some(Json(vec![3])));
    assert_eq!(Value::from_raw("{bad")?, None);
    assert!(matches!(
        Vec::<i64>::from_raw(r#"{"not":"a list"}"#),
        Err(OptionsError::InvalidValue { .. })
    ));
    assert_eq!(<Vec<i64> as OptionValue>::CAST, "array");
    Ok(())
}

#[test]
fn dates_read_every_form_eloquent_accepts() -> Result<(), OptionsError> {
    let moment = datetime(2026, 3, 4, 5, 6, 7, 0);
    assert_eq!(
        laravel::time::civil::DateTime::from_raw("2026-03-04 05:06:07")?,
        Some(moment)
    );
    assert_eq!(
        laravel::time::civil::DateTime::from_raw("2026-03-04T05:06:07")?,
        Some(moment)
    );
    assert_eq!(
        laravel::time::civil::DateTime::from_raw("2026-03-04")?,
        Some(datetime(2026, 3, 4, 0, 0, 0, 0))
    );
    assert_eq!(
        laravel::time::civil::DateTime::from_raw("0")?,
        Some(datetime(1970, 1, 1, 0, 0, 0, 0))
    );
    assert_eq!(
        laravel::time::civil::DateTime::from_raw("2026-03-04T05:06:07Z")?,
        Some(moment)
    );
    assert!(matches!(
        laravel::time::civil::DateTime::from_raw("someday"),
        Err(OptionsError::InvalidValue { .. })
    ));
    let timestamp: Timestamp = "2026-03-04T05:06:07Z".parse().unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(timestamp.to_raw()?, "2026-03-04 05:06:07");
    assert_eq!(Timestamp::from_raw("2026-03-04 05:06:07")?, Some(timestamp));
    assert!(Timestamp::from_raw("never").is_err());
    assert_eq!(
        laravel::time::civil::Date::from_raw("2026-03-04 23:59:59")?,
        Some(date(2026, 3, 4))
    );
    Ok(())
}

#[test]
fn an_enum_must_serialize_to_a_scalar() {
    #[derive(Clone, serde::Serialize, serde::Deserialize)]
    struct NotAnEnum {
        field: bool,
    }
    let error = options_for_rust_laravel::value::enum_to_raw(&NotAnEnum { field: true }).err();
    assert!(matches!(error, Some(OptionsError::InvalidPayload { .. })));
    assert_eq!(
        options_for_rust_laravel::value::enum_from_raw::<NotAnEnum>("")
            .ok()
            .flatten()
            .map(|value| value.field),
        None
    );
}

#[test]
fn errors_carry_php_messages_and_statuses() {
    let cases: [(OptionsError, u16); 4] = [
        (OptionsError::InvalidOption { option: "x".into() }, 404),
        (OptionsError::UnauthorizedRead { key: "x".into() }, 403),
        (
            OptionsError::InvalidValue {
                cast: "date".into(),
                value: "x".into(),
            },
            422,
        ),
        (OptionsError::from(laravel::Error::msg("database down")), 500),
    ];
    for (error, status) in cases {
        let message = error.to_string();
        assert_eq!(laravel::Error::from(error).status().as_u16(), status, "{message}");
    }
    assert_eq!(
        OptionsError::InvalidValue {
            cast: "date".into(),
            value: "x".into()
        }
        .to_string(),
        "The value [x] cannot be read as [date]."
    );
}

#[test]
fn the_registry_resolves_aliases_keys_groups_and_owners() {
    let registry = OptionRegistry::default();
    registry.option::<Theme>();
    registry.register("colour", Theme::entry());
    registry.register("colour", Theme::entry());
    registry.group::<Settings>();
    registry.group::<Settings>();
    registry.owner::<Team>();
    registry.owner::<Team>();

    assert_eq!(registry.registered().len(), 2);
    assert_eq!(registry.resolve("colour").map(|entry| entry.key()).ok(), Some("theme"));
    assert_eq!(registry.for_key("theme").map(|entry| entry.key()), Some("theme"));
    assert_eq!(registry.for_key("colour"), None);
    assert_eq!(registry.groups(), ["general-settings"]);
    assert_eq!(
        registry.resolve_group("general-settings").map(|group| group.key()).ok(),
        Some("general-settings")
    );
    assert_eq!(registry.owners(), ["team"]);
    assert_eq!(registry.actor_morph(), None);
    let debug = format!("{registry:?}");
    assert!(debug.contains("colour") && debug.contains("general-settings") && debug.contains("team"));
    assert!(format!("{:?}", Theme::entry()).contains("theme"));
    assert!(format!("{:?}", Settings::entry()).contains("general-settings"));
}

#[laravel::test(app = common::create)]
async fn the_shared_registry_and_observers_resolve_from_the_app(_app: Application) -> laravel::Result<()> {
    let registry = OptionRegistry::current().await;
    assert_eq!(registry.actor_morph(), Some("user"));
    assert!(registry.owners().contains(&"team"));

    let observers = OptionObservers::current().await;
    observers.observe("theme", observer(|_| async { Ok(()) }));
    assert!(format!("{observers:?}").contains("theme"));
    observers.flush();
    let _ = json!(null);
    Ok(())
}

#[tokio::test]
async fn outside_an_app_the_registry_and_observers_are_empty() {
    assert_eq!(OptionRegistry::current().await.registered().len(), 0);
    assert!(format!("{:?}", OptionObservers::current().await).contains("[]"));
    let Err(error) = options_for_rust_laravel::options().await else {
        panic!("options() outside an application must fail");
    };
    assert!(
        error
            .downcast_ref::<package_toolkit_for_rust_laravel::app::NoApplication>()
            .is_some()
    );
    assert!(options_for_rust_laravel::setting().await.is_err());
    assert_eq!(options_for_rust_laravel::current_actor().await, None);
    options_for_rust_laravel::set_current_actor(None).await;
    assert_eq!(options_for_rust_laravel::OptionsConfig::current().prefix(), "options");
}
