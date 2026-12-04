//! The PHP twin's contract fixtures: column values per cast, owner scopes and fingerprints,
//! encrypted values, presentation labels, import rows and the export format.

#![allow(missing_docs)]

mod common;

use common::{Team, Theme, User};
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::civil::{Date, DateTime};
use options_for_rust_laravel::data::OptionPayload;
use options_for_rust_laravel::{
    GroupEntry, OptionEntry, OptionGroup, OptionValue, Setting, fingerprint, option_enum, options, owner_scope,
};
use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

macro_rules! cast_option {
    ($name:ident, $key:literal, $value:ty, $encrypted:literal) => {
        struct $name;

        impl Setting for $name {
            const KEY: &'static str = $key;
            type Value = $value;

            fn encrypted() -> bool {
                $encrypted
            }
        }
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Active,
    Inactive,
}

option_enum!(Status);

/// An int-backed enum: serialized as its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "i64", into = "i64")]
enum Level {
    Low = 1,
    High = 2,
}

impl From<Level> for i64 {
    fn from(level: Level) -> Self {
        level as i64
    }
}

impl TryFrom<i64> for Level {
    type Error = String;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Low),
            2 => Ok(Self::High),
            other => Err(format!("no level {other}")),
        }
    }
}

option_enum!(Level);

cast_option!(StringCast, "string", String, false);
cast_option!(IntegerCast, "integer", i64, false);
cast_option!(FloatCast, "float", f64, false);
cast_option!(BooleanCast, "boolean", bool, false);
cast_option!(ArrayCast, "array", Value, false);
cast_option!(ListCast, "collection", Vec<String>, false);
cast_option!(DateCast, "date", Date, false);
cast_option!(DateTimeCast, "datetime", DateTime, false);
cast_option!(StatusCast, "status", Status, false);
cast_option!(LevelCast, "level", Level, false);
cast_option!(SecretString, "secret_string", String, true);
cast_option!(SecretInteger, "secret_integer", i64, true);
cast_option!(SecretBoolean, "secret_boolean", bool, true);
cast_option!(SecretArray, "secret_array", Value, true);

fn entry(cast: &str) -> OptionEntry {
    match cast {
        "string" => StringCast::entry(),
        "integer" => IntegerCast::entry(),
        "float" => FloatCast::entry(),
        "boolean" => BooleanCast::entry(),
        "array" | "json" => ArrayCast::entry(),
        "collection" => ListCast::entry(),
        "date" => DateCast::entry(),
        "datetime" | "immutable_datetime" => DateTimeCast::entry(),
        "enum:string" => StatusCast::entry(),
        "enum:int" => LevelCast::entry(),
        other => panic!("no option for cast [{other}]"),
    }
}

fn secret_entry(cast: &str) -> OptionEntry {
    match cast {
        "string" => SecretString::entry(),
        "integer" => SecretInteger::entry(),
        "boolean" => SecretBoolean::entry(),
        "array" => SecretArray::entry(),
        other => panic!("no encrypted option for cast [{other}]"),
    }
}

/// A golden value as the JSON the erased layer takes: PHP's wrapped values
/// (`{"datetime": ..}`, `{"enum": ..}`, `{"collection": ..}`) unwrapped.
fn input(value: &Value) -> Value {
    match value {
        Value::Object(map) if map.len() == 1 => map
            .get("datetime")
            .or_else(|| map.get("enum"))
            .or_else(|| map.get("collection"))
            .cloned()
            .unwrap_or_else(|| value.clone()),
        _ => value.clone(),
    }
}

/// What a read returns, in the golden's shape.
fn read(cast: &str, raw: Option<&str>) -> Value {
    let option = entry(cast);
    let Some(raw) = raw else {
        return Value::Null;
    };
    match cast {
        "date" => Date::from_raw(raw)
            .unwrap_or_else(|error| panic!("{error}"))
            .map_or(Value::Null, |date| json!({ "datetime": format!("{date} 00:00:00") })),
        "datetime" | "immutable_datetime" => DateTime::from_raw(raw)
            .unwrap_or_else(|error| panic!("{error}"))
            .map_or(
                Value::Null,
                |datetime| json!({ "datetime": datetime.strftime("%Y-%m-%d %H:%M:%S").to_string() }),
            ),
        "enum:string" | "enum:int" => {
            let value = option.hydrate(raw).unwrap_or_else(|error| panic!("{error}"));
            if value.is_null() {
                value
            } else {
                json!({ "enum": value })
            }
        }
        "collection" => json!({ "collection": option.hydrate(raw).unwrap_or_else(|error| panic!("{error}")) }),
        _ => option.hydrate(raw).unwrap_or_else(|error| panic!("{error}")),
    }
}

/// PHP decodes an empty JSON object as an empty array; both are "empty" here.
fn normalized(value: &Value) -> Value {
    match value {
        Value::Object(map) if map.is_empty() => json!([]),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), normalized(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(normalized).collect()),
        Value::Number(number) => number
            .as_f64()
            .filter(|_| number.is_f64())
            .map_or_else(|| value.clone(), |float| json!(float)),
        other => other.clone(),
    }
}

fn same(left: &Value, right: &Value) -> bool {
    match (left.as_f64(), right.as_f64()) {
        (Some(left), Some(right)) => (left - right).abs() <= f64::EPSILON * left.abs().max(1.0),
        _ => normalized(left) == normalized(right),
    }
}

#[test]
fn every_cast_writes_and_reads_the_php_column_values() {
    let golden = common::golden("casts");
    for case in golden["writes"].as_array().unwrap_or_else(|| panic!("no writes")) {
        let cast = case["cast"].as_str().unwrap_or_default();
        // A date option holds a date: Rust stores it at midnight, the value both twins read
        // back, where PHP's `date` cast stores the time a DateTime input carried.
        if cast == "date" && case["value"].is_object() {
            continue;
        }
        let raw = entry(cast)
            .serialize(&input(&case["value"]))
            .unwrap_or_else(|error| panic!("{cast}: {error}"));
        assert_eq!(raw.as_deref(), case["raw"].as_str(), "write {case}");
        let value = read(cast, raw.as_deref());
        assert!(same(&value, &case["read"]), "read {case}: got {value}");
    }
}

#[test]
fn every_cast_reads_php_column_values_as_php_does() {
    let golden = common::golden("casts");
    for case in golden["reads"].as_array().unwrap_or_else(|| panic!("no reads")) {
        let cast = case["cast"].as_str().unwrap_or_default();
        let value = read(cast, case["raw"].as_str());
        assert!(same(&value, &case["read"]), "read {case}: got {value}");
    }
}

#[test]
fn enum_options_store_their_backing_values() {
    let golden = common::golden("casts");
    let strings: Vec<Value> = [Status::Active, Status::Inactive]
        .iter()
        .map(|status| json!(status.to_raw().unwrap_or_default()))
        .collect();
    assert_eq!(Value::Array(strings), golden["enums"]["enum:string"]);
    let numbers: Vec<Value> = [Level::Low, Level::High]
        .iter()
        .map(|level| json!(level.to_raw().unwrap_or_default().parse::<i64>().unwrap_or_default()))
        .collect();
    assert_eq!(Value::Array(numbers), golden["enums"]["enum:int"]);
}

#[test]
fn owner_scopes_and_fingerprints_match() {
    let golden = common::golden("scopes");
    for case in golden["vectors"].as_array().unwrap_or_else(|| panic!("no vectors")) {
        let owner = match (&case["owner_type"], &case["owner_id"]) {
            (Value::String(kind), Value::Number(id)) => {
                Some(ModelRef::new(kind.clone(), id.as_i64().unwrap_or_default()))
            }
            (Value::String(kind), Value::String(id)) => Some(ModelRef::new(kind.clone(), RefKey::String(id.clone()))),
            _ => None,
        };
        assert_eq!(
            owner_scope(owner.as_ref()),
            case["scope"].as_str().unwrap_or_default(),
            "{case}"
        );
        assert_eq!(
            fingerprint("theme", owner.as_ref()),
            case["fingerprint"].as_str().unwrap_or_default(),
            "{case}"
        );
    }
}

fn create_with_php_key() -> Application {
    common::configure().create()
}

#[laravel::test(app = create_with_php_key)]
#[allow(clippy::unused_async)]
async fn php_ciphertext_decrypts_and_values_round_trip(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let golden = common::golden("encrypted");
    assert_eq!(golden["app_key"], "base64:BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=");
    for case in golden["vectors"].as_array().unwrap_or_else(|| panic!("no vectors")) {
        let option = secret_entry(case["cast"].as_str().unwrap_or_default());
        let raw = case["raw"].as_str().unwrap_or_default();
        assert_eq!(
            option.hydrate(&laravel::crypt::decrypt_string(raw)?)?,
            case["value"],
            "{case}"
        );

        let ours = options_for_rust_laravel::value::encrypted_raw(&option, &case["value"])?;
        assert_ne!(ours.as_deref(), Some(raw), "a fresh IV every write");
        let plain = laravel::crypt::decrypt_string(ours.as_deref().unwrap_or_default())?;
        assert_eq!(option.hydrate(&plain)?, case["value"], "{case}");
    }
    Ok(())
}

struct Labelled;

impl OptionGroup for Labelled {
    const KEY: &'static str = "";

    fn options() -> Vec<OptionEntry> {
        Vec::new()
    }
}

#[test]
fn readable_names_and_group_labels_match() {
    let golden = common::golden("presentation");
    for case in golden["vectors"].as_array().unwrap_or_else(|| panic!("no vectors")) {
        let key = case["key"].as_str().unwrap_or_default();
        assert_eq!(
            options_for_rust_laravel::value::readable(key),
            case["readable"],
            "{case}"
        );
        assert_eq!(
            options_for_rust_laravel::value::group_label(key),
            case["group_label"],
            "{case}"
        );
    }
    let _: GroupEntry = Labelled::entry();
}

#[test]
fn import_rows_normalise_as_php_does() -> Result<(), serde_json::Error> {
    let golden = common::golden("import-rows");
    for case in golden["vectors"].as_array().unwrap_or_else(|| panic!("no vectors")) {
        let payload = OptionPayload::from_row(&case["row"]);
        if let Some(error) = case.get("error") {
            let message = payload.err().map_or_else(String::new, |error| error.to_string());
            assert_eq!(message, error.as_str().unwrap_or_default(), "{case}");
        } else {
            let payload = payload.unwrap_or_else(|error| panic!("{case}: {error}"));
            assert_eq!(serde_json::to_value(&payload)?, case["payload"], "{case}");
        }
    }
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_export_matches_the_php_json(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let first = create!(User { id: 1 }).await?;
    let second = create!(User { id: 2 }).await?;
    Theme::global().set("dark").await?;
    Theme::of(&first).set("light").await?;
    Theme::of(&second).set_null().await?;
    let _: Option<Team> = None;

    let golden = std::fs::read_to_string(format!("{}/tests/goldens/contract/export.json", common::DIR))?;
    assert_eq!(options().await?.export_json(None, false).await?, golden.trim_end());

    let parsed = OptionPayload::list_from_json(&golden)?;
    assert_eq!(parsed, options().await?.export(None, false).await?);
    Ok(())
}
