//! Option values and their column form.
//!
//! Every value is stored as one string in the `options.value` text column, in exactly the form
//! the PHP twin's Eloquent casts write: `1`/`0` for booleans, PHP float strings,
//! `Y-m-d H:i:s` for dates, `json_encode` output for arrays, an enum's backing value. Either
//! twin reads the other's rows. Reading never fails where PHP's cast wouldn't: an integer
//! column holding `12abc` reads `12`, an unknown enum value reads `None`.

use std::collections::{BTreeMap, HashMap};

use laravel::time::Timestamp;
use laravel::time::civil::{Date, DateTime};
use laravel::time::tz::TimeZone;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::OptionsError;
use crate::php;

/// A type an option can hold: how it is written to and read from the `value` column.
///
/// Implemented for `String`, `bool`, `i64`, `i32`, `u32`, `f64`, the date types, JSON-shaped
/// collections (`Vec<T>`, string-keyed maps, [`serde_json::Value`]) and [`Json<T>`] for any
/// serde type. Enums use [`option_enum!`](crate::option_enum). Implement it for any other type
/// the way a custom Eloquent cast would.
pub trait OptionValue: Serialize + DeserializeOwned + Clone + Send + Sync + 'static {
    /// The PHP cast this matches (`string`, `integer`, `array`, …), shown in group definitions.
    const CAST: &'static str;

    /// The column string for the value.
    ///
    /// # Errors
    ///
    /// When the value can't be stored (a JSON value that doesn't serialize, for example).
    fn to_raw(&self) -> Result<String, OptionsError>;

    /// The value for a column string; `None` where PHP's cast reads `null`.
    ///
    /// # Errors
    ///
    /// When the string can't be this type at all (a date column that isn't a date).
    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError>;
}

impl OptionValue for String {
    const CAST: &'static str = "string";

    fn to_raw(&self) -> Result<String, OptionsError> {
        Ok(self.clone())
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        Ok(Some(raw.to_owned()))
    }
}

impl OptionValue for bool {
    const CAST: &'static str = "boolean";

    fn to_raw(&self) -> Result<String, OptionsError> {
        Ok(if *self { "1" } else { "0" }.to_owned())
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        Ok(Some(php::bool_cast(raw)))
    }
}

impl OptionValue for i64 {
    const CAST: &'static str = "integer";

    fn to_raw(&self) -> Result<String, OptionsError> {
        Ok(self.to_string())
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        Ok(Some(php::int_cast(raw)))
    }
}

impl OptionValue for i32 {
    const CAST: &'static str = "integer";

    fn to_raw(&self) -> Result<String, OptionsError> {
        Ok(self.to_string())
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        let value = php::int_cast(raw);
        Ok(Some(i32::try_from(value).unwrap_or(if value < 0 {
            i32::MIN
        } else {
            i32::MAX
        })))
    }
}

impl OptionValue for u32 {
    const CAST: &'static str = "integer";

    fn to_raw(&self) -> Result<String, OptionsError> {
        Ok(self.to_string())
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        let value = php::int_cast(raw);
        Ok(Some(u32::try_from(value).unwrap_or(if value < 0 {
            0
        } else {
            u32::MAX
        })))
    }
}

impl OptionValue for f64 {
    const CAST: &'static str = "float";

    fn to_raw(&self) -> Result<String, OptionsError> {
        Ok(php::float_to_string(*self))
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        Ok(Some(php::float_cast(raw)))
    }
}

/// The `Y-m-d H:i:s` form Eloquent writes dates in.
const DATETIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

/// A stored date string as a civil date-time: `Y-m-d H:i:s`, `Y-m-d` (midnight), a Unix
/// timestamp, or anything jiff reads (ISO 8601). Times are the application's UTC.
fn parse_datetime(raw: &str) -> Result<DateTime, OptionsError> {
    let trimmed = raw.trim();
    if let Ok(datetime) = DateTime::strptime(DATETIME_FORMAT, trimmed) {
        return Ok(datetime);
    }
    if let Ok(date) = Date::strptime("%Y-%m-%d", trimmed) {
        return Ok(date.to_datetime(laravel::time::civil::Time::midnight()));
    }
    if !trimmed.is_empty()
        && trimmed.bytes().all(|byte| byte.is_ascii_digit())
        && let Some(timestamp) = trimmed
            .parse::<i64>()
            .ok()
            .and_then(|seconds| Timestamp::from_second(seconds).ok())
    {
        return Ok(timestamp.to_zoned_datetime(TimeZone::UTC).datetime());
    }
    if let Ok(timestamp) = trimmed.parse::<Timestamp>() {
        return Ok(timestamp.to_zoned_datetime(TimeZone::UTC).datetime());
    }
    trimmed.parse::<DateTime>().map_err(|_| OptionsError::InvalidValue {
        cast: "datetime".to_owned(),
        value: raw.to_owned(),
    })
}

impl OptionValue for DateTime {
    const CAST: &'static str = "datetime";

    fn to_raw(&self) -> Result<String, OptionsError> {
        Ok(self.strftime(DATETIME_FORMAT).to_string())
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        parse_datetime(raw).map(Some)
    }
}

impl OptionValue for Timestamp {
    const CAST: &'static str = "datetime";

    fn to_raw(&self) -> Result<String, OptionsError> {
        self.to_zoned_datetime(TimeZone::UTC).datetime().to_raw()
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        let datetime = parse_datetime(raw)?;
        datetime
            .to_zoned_datetime(TimeZone::UTC)
            .map(|zoned| Some(zoned.timestamp()))
            .map_err(|_| OptionsError::InvalidValue {
                cast: "datetime".to_owned(),
                value: raw.to_owned(),
            })
    }
}

impl OptionValue for Date {
    const CAST: &'static str = "date";

    fn to_raw(&self) -> Result<String, OptionsError> {
        self.to_datetime(laravel::time::civil::Time::midnight()).to_raw()
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        parse_datetime(raw).map(|datetime| Some(datetime.date()))
    }
}

/// A JSON column value: `json_encode` on write, `json_decode` on read. Malformed JSON reads
/// `None`, as PHP's `json_decode` returns `null`. PHP writes an empty map as `[]` and a list
/// that lost keys as an object; both read into the Rust shape (see `lenient`).
fn json_to_raw<T: Serialize>(value: &T) -> Result<String, OptionsError> {
    let value = serde_json::to_value(value).map_err(|error| OptionsError::InvalidPayload {
        message: format!("The value cannot be encoded as JSON: {error}"),
    })?;
    Ok(php::json_encode(&value))
}

fn json_from_raw<T: DeserializeOwned>(raw: &str) -> Result<Option<T>, OptionsError> {
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    crate::lenient::from_value(value)
        .map(Some)
        .map_err(|_| OptionsError::InvalidValue {
            cast: "array".to_owned(),
            value: raw.to_owned(),
        })
}

/// Any serde type stored as JSON: the PHP `array`, `json` and `collection` casts.
///
/// ```
/// use options_for_rust_laravel::Json;
///
/// #[derive(Clone, serde::Serialize, serde::Deserialize)]
/// struct Mail { from: String }
///
/// let value = Json(Mail { from: "a@b.c".into() });
/// assert_eq!(value.0.from, "a@b.c");
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Json<T>(pub T);

impl<T> OptionValue for Json<T>
where
    T: Serialize + DeserializeOwned + Clone + Send + Sync + 'static,
{
    const CAST: &'static str = "array";

    fn to_raw(&self) -> Result<String, OptionsError> {
        json_to_raw(&self.0)
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        json_from_raw(raw).map(|value| value.map(Json))
    }
}

impl<T> OptionValue for Vec<T>
where
    T: Serialize + DeserializeOwned + Clone + Send + Sync + 'static,
{
    const CAST: &'static str = "array";

    fn to_raw(&self) -> Result<String, OptionsError> {
        json_to_raw(self)
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        json_from_raw(raw)
    }
}

impl<T> OptionValue for BTreeMap<String, T>
where
    T: Serialize + DeserializeOwned + Clone + Send + Sync + 'static,
{
    const CAST: &'static str = "array";

    fn to_raw(&self) -> Result<String, OptionsError> {
        json_to_raw(self)
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        json_from_raw(raw)
    }
}

impl<T, S> OptionValue for HashMap<String, T, S>
where
    T: Serialize + DeserializeOwned + Clone + Send + Sync + 'static,
    S: std::hash::BuildHasher + Default + Clone + Send + Sync + 'static,
{
    const CAST: &'static str = "array";

    fn to_raw(&self) -> Result<String, OptionsError> {
        json_to_raw(self)
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        json_from_raw(raw)
    }
}

impl OptionValue for Value {
    const CAST: &'static str = "array";

    fn to_raw(&self) -> Result<String, OptionsError> {
        Ok(php::json_encode(self))
    }

    fn from_raw(raw: &str) -> Result<Option<Self>, OptionsError> {
        json_from_raw(raw)
    }
}

/// The column string for an enum: its serde form, which `#[serde(rename = "…")]` sets to the
/// PHP backing value (a string, or a number for an int-backed enum).
#[doc(hidden)]
pub fn enum_to_raw<E: Serialize>(value: &E) -> Result<String, OptionsError> {
    match serde_json::to_value(value) {
        Ok(Value::String(text)) => Ok(text),
        Ok(Value::Number(number)) => Ok(number.to_string()),
        _ => Err(OptionsError::InvalidPayload {
            message: "An enum option value must serialize to a string or a number.".to_owned(),
        }),
    }
}

/// The enum case for a column string, or `None` when no case has that value (PHP's
/// `tryFrom`).
#[doc(hidden)]
pub fn enum_from_raw<E: DeserializeOwned>(raw: &str) -> Result<Option<E>, OptionsError> {
    if raw.is_empty() {
        return Ok(None);
    }
    if let Ok(value) = serde_json::from_value(Value::String(raw.to_owned())) {
        return Ok(Some(value));
    }
    Ok(raw
        .parse::<i64>()
        .ok()
        .and_then(|number| serde_json::from_value(Value::from(number)).ok()))
}

/// Stores enums as their backing value, like the PHP twin's `EnumCast`.
///
/// ```
/// use options_for_rust_laravel::{OptionValue, option_enum};
///
/// #[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
/// #[serde(rename_all = "snake_case")]
/// enum Status { Active, Inactive }
///
/// option_enum!(Status);
///
/// assert_eq!(Status::Active.to_raw().unwrap(), "active");
/// assert_eq!(Status::from_raw("unknown").unwrap(), None);
/// ```
#[macro_export]
macro_rules! option_enum {
    ($($enum:ty),+ $(,)?) => {$(
        impl $crate::OptionValue for $enum {
            const CAST: &'static str = "enum";

            fn to_raw(&self) -> ::core::result::Result<::std::string::String, $crate::OptionsError> {
                $crate::value::enum_to_raw(self)
            }

            fn from_raw(raw: &str) -> ::core::result::Result<::core::option::Option<Self>, $crate::OptionsError> {
                $crate::value::enum_from_raw(raw)
            }
        }
    )+};
}

/// An option value as a PHP column string, for the erased layer: a scalar input the way PHP's
/// import normalises it (`true` → `1`), so a command's `5` reaches an integer option.
pub(crate) fn scalar_raw(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(if *flag { "1" } else { "0" }.to_owned()),
        Value::Number(number) => Some(match number.as_f64() {
            Some(float) if number.is_f64() => php::float_to_string(float),
            _ => number.to_string(),
        }),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

/// The typed value for an erased JSON value: its serde form, else (for a scalar) what the
/// column cast reads from its PHP string.
pub(crate) fn from_json<T: OptionValue>(value: &Value) -> Result<Option<T>, OptionsError> {
    if value.is_null() {
        return Ok(None);
    }
    if let Ok(typed) = serde_json::from_value::<T>(value.clone()) {
        return Ok(Some(typed));
    }
    let invalid = || OptionsError::InvalidValue {
        cast: T::CAST.to_owned(),
        value: php::json_encode(value),
    };
    let raw = scalar_raw(value).ok_or_else(invalid)?;
    // Only JSON `null` is a null: a value the cast reads as nothing (no enum case, a string
    // for a list) is refused, as PHP's casts throw for it.
    let typed = T::from_raw(&raw)?.ok_or_else(invalid)?;
    // An integer the option's type can't hold is refused, not saturated (reads still clamp).
    if T::CAST == "integer" && typed.to_raw()? != php::int_cast(&raw).to_string() {
        return Err(invalid());
    }
    // `"Infinity"`, `"NaN"`: a float JSON can't carry back.
    to_written_json(&typed).map_err(|_| invalid())?;
    Ok(Some(typed))
}

/// The erased JSON value of a typed one.
pub(crate) fn to_json<T: Serialize>(value: Option<&T>) -> Value {
    value
        .and_then(|value| serde_json::to_value(value).ok())
        .unwrap_or(Value::Null)
}

/// The erased JSON value of a value to write. A value JSON can't hold (a NaN or infinite
/// float, which would become `null`) is refused.
pub(crate) fn to_written_json<T: OptionValue>(value: &T) -> Result<Value, OptionsError> {
    let json = to_json(Some(value));
    if json.is_null() {
        let raw = value.to_raw()?;
        if raw != "null" {
            return Err(OptionsError::InvalidValue {
                cast: T::CAST.to_owned(),
                value: raw,
            });
        }
    }
    Ok(json)
}

/// The column string an encrypted write stores (for the contract tests).
#[doc(hidden)]
pub fn encrypted_raw(option: &crate::OptionEntry, value: &Value) -> Result<Option<String>, OptionsError> {
    crate::storage::serialize(option, value)
}

/// An option's default readable name for a key (for the contract tests).
#[doc(hidden)]
pub fn readable(key: &str) -> String {
    php::readable(key)
}

/// A group's default label for a key (for the contract tests).
#[doc(hidden)]
pub fn group_label(key: &str) -> String {
    php::group_label(key)
}
