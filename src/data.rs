//! The crate's data structs: export/import rows, change notices and group definitions.

use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::OptionsError;
use crate::php;

/// One stored option as exported and imported: the raw stored value in its scope.
/// `owner_type`/`owner_id` are both `None` for a global option. The JSON form is the PHP
/// twin's `{key, value, owner_type, owner_id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionPayload {
    /// The option key.
    pub key: String,
    /// The column string (ciphertext for an encrypted option), or `None`.
    pub value: Option<String>,
    /// The owner's morph name, or `None` for a global option.
    pub owner_type: Option<String>,
    /// The owner's key, or `None` for a global option.
    pub owner_id: Option<RefKey>,
}

impl OptionPayload {
    /// A global payload.
    pub fn global(key: impl Into<String>, value: Option<String>) -> Self {
        Self {
            key: key.into(),
            value,
            owner_type: None,
            owner_id: None,
        }
    }

    /// A payload in `owner`'s scope (global for `None`).
    pub fn scoped(key: impl Into<String>, value: Option<String>, owner: Option<&ModelRef>) -> Self {
        Self {
            key: key.into(),
            value,
            owner_type: owner.map(|owner| owner.kind.clone()),
            owner_id: owner.map(|owner| owner.id.clone()),
        }
    }

    /// The owner, or `None` for a global payload.
    pub fn owner(&self) -> Option<ModelRef> {
        match (&self.owner_type, &self.owner_id) {
            (Some(kind), Some(id)) => Some(ModelRef::new(kind.clone(), id.clone())),
            _ => None,
        }
    }

    /// A decoded export row, normalised as the PHP twin does: a digit-string owner id becomes
    /// an integer, a half scope (type without id, or the reverse) is global, and a scalar value
    /// becomes its column string (`true` → `1`).
    ///
    /// # Errors
    ///
    /// [`OptionsError::InvalidPayload`] for a row without a string `key`, or with a value that
    /// isn't a string, number, boolean or `null`.
    pub fn from_row(row: &Value) -> Result<Self, OptionsError> {
        let Value::Object(row) = row else {
            return Err(OptionsError::InvalidPayload {
                message: "Each option row must be an array or an OptionPayload.".to_owned(),
            });
        };
        let Some(Value::String(key)) = row.get("key") else {
            return Err(OptionsError::InvalidPayload {
                message: "Each option row requires a string \"key\".".to_owned(),
            });
        };
        let owner_type = match row.get("owner_type") {
            Some(Value::String(kind)) if !kind.is_empty() => Some(kind.clone()),
            _ => None,
        };
        let owner_id = match row.get("owner_id") {
            Some(Value::Number(number)) => number.as_i64().map(RefKey::Int),
            Some(Value::String(id)) if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()) => Some(
                id.parse::<i64>()
                    .map_or_else(|_| RefKey::String(id.clone()), RefKey::Int),
            ),
            Some(Value::String(id)) if !id.is_empty() => Some(RefKey::String(id.clone())),
            _ => None,
        };
        let owned = owner_type.is_some() && owner_id.is_some();
        Ok(Self {
            key: key.clone(),
            value: column_value(key, row.get("value").unwrap_or(&Value::Null))?,
            owner_type: if owned { owner_type } else { None },
            owner_id: if owned { owner_id } else { None },
        })
    }

    /// The payloads of a JSON export (an array of rows).
    ///
    /// # Errors
    ///
    /// [`OptionsError::InvalidPayload`] for malformed JSON, a value that isn't an array, or an
    /// invalid row.
    pub fn list_from_json(json: &str) -> Result<Vec<Self>, OptionsError> {
        let decoded: Value = serde_json::from_str(json).map_err(|_| OptionsError::InvalidPayload {
            message: "Invalid JSON payload: Syntax error".to_owned(),
        })?;
        match decoded {
            Value::Array(rows) => rows.iter().map(Self::from_row).collect(),
            // A JSON object decodes to a PHP array too; its values are the rows.
            Value::Object(rows) => rows.values().map(Self::from_row).collect(),
            _ => Err(OptionsError::InvalidPayload {
                message: "Expected a JSON array of option rows.".to_owned(),
            }),
        }
    }

    /// Payloads as the PHP twin's `exportJson()` writes them (`json_encode`, default flags).
    pub fn list_to_json(payloads: &[Self]) -> String {
        let rows: Vec<Value> = payloads
            .iter()
            .map(|payload| {
                serde_json::json!({
                    "key": payload.key,
                    "value": payload.value,
                    "owner_type": payload.owner_type,
                    "owner_id": payload.owner_id,
                })
            })
            .collect();
        php::json_encode(&Value::Array(rows))
    }
}

/// The column string an imported value is stored as: a scalar as the database holds it, or
/// `None`. Anything else can't be stored and is refused before any row is written.
fn column_value(key: &str, value: &Value) -> Result<Option<String>, OptionsError> {
    match value {
        Value::Null => Ok(None),
        Value::Array(_) | Value::Object(_) => Err(OptionsError::InvalidPayload {
            message: format!("The value of option row [{key}] must be a string, number, boolean or null, array given."),
        }),
        scalar => Ok(crate::value::scalar_raw(scalar)),
    }
}

/// What happened to an option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionChangeType {
    /// A value was stored.
    Set,
    /// The stored value was forgotten.
    Forgotten,
}

/// The notice an observer receives: the PHP twin's `OptionChange`, without the class name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptionChange {
    /// The option key.
    pub key: String,
    /// What happened.
    #[serde(rename = "type")]
    pub change_type: OptionChangeType,
    /// The new value (JSON), `null` when forgotten.
    pub value: Value,
    /// The owner, or `None` for the global scope.
    pub owner: Option<ModelRef>,
}

/// One option as a settings UI renders it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptionDefinition {
    /// The option key.
    pub key: String,
    /// The label.
    pub label: String,
    /// The help text.
    pub help: Option<String>,
    /// The section.
    pub section: Option<String>,
    /// The sort order.
    pub order: i64,
    /// The PHP cast the value type matches (PHP: `type`).
    #[serde(rename = "type")]
    pub cast: String,
    /// Whether the value is encrypted at rest.
    pub encrypted: bool,
    /// The current value (JSON).
    pub current: Value,
    /// The default value (JSON).
    pub default: Value,
}

/// A group as a settings UI renders it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupDefinition {
    /// The group's key.
    pub key: String,
    /// The group's label.
    pub label: String,
    /// The group's description.
    pub description: Option<String>,
    /// The member options, ordered.
    pub options: Vec<OptionDefinition>,
}
