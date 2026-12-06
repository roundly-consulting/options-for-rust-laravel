//! The `options:*` console commands: the PHP twin's names, arguments, options and messages.
//! `--owner` takes the owner model's morph name (registered with
//! [`OptionsServiceProvider::owner`](crate::OptionsServiceProvider::owner)) instead of a class.

use laravel::console::{Console, command};
use laravel::container::Inject;
use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};
use serde_json::Value;

use crate::authorization::{acting_as, owner_exists, without_authorization};
use crate::error::OptionsError;
use crate::{OptionsApi, php};

/// Symfony's `Command::FAILURE`.
const FAILURE: u8 = 1;

/// Flush the in-request and persistent option caches.
#[command("options:clear-cache")]
pub async fn clear_cache(console: &mut Console, options: Inject<dyn OptionsApi>) -> laravel::Result<u8> {
    options.flush_cache().await?;
    console.info("Option caches cleared.");
    Ok(0)
}

/// List registered options and their resolved values.
#[command("options:list")]
pub async fn list(
    /// The owner model's morph name.
    #[arg(long)]
    owner: Option<String>,
    /// The owner model's key.
    #[arg(long)]
    owner_id: Option<String>,
    console: &mut Console,
    options: Inject<dyn OptionsApi>,
) -> laravel::Result<u8> {
    let owner = match resolve_owner(&*options, owner.as_deref(), owner_id.as_deref()).await {
        Ok(owner) => owner,
        Err(error) => return failed(console, &error),
    };
    let registered = options.registered();
    if registered.is_empty() {
        console.warn("No options are registered. Register them with OptionsServiceProvider::option::<O>().");
        return Ok(0);
    }
    // Console commands bypass authorization, like options:get / options:set.
    let rows = without_authorization(async {
        let mut rows = Vec::new();
        for (alias, option) in &registered {
            let value = options.get(option, owner.as_ref()).await?;
            rows.push([alias.clone(), option.readable(), stringify(&value, "—")]);
        }
        Ok::<_, OptionsError>(rows)
    })
    .await;
    match rows {
        Ok(rows) => {
            console.table(["Key", "Readable", "Value"], rows);
            Ok(0)
        }
        Err(error) => failed(console, &error),
    }
}

/// Print the resolved value of an option.
#[command("options:get")]
pub async fn get(
    /// Registered alias or option key.
    option: String,
    /// The owner model's morph name.
    #[arg(long)]
    owner: Option<String>,
    /// The owner model's key.
    #[arg(long)]
    owner_id: Option<String>,
    /// Authorize as the actor with this key (default: bypass authorization).
    #[arg(long = "as")]
    actor: Option<String>,
    console: &mut Console,
    options: Inject<dyn OptionsApi>,
) -> laravel::Result<u8> {
    let result = async {
        let owner = resolve_owner(&*options, owner.as_deref(), owner_id.as_deref()).await?;
        let entry = options.resolve(&option)?;
        as_actor(&*options, actor.as_deref(), options.get(&entry, owner.as_ref())).await
    }
    .await;
    match result {
        Ok(value) => {
            console.line(stringify(&value, ""));
            Ok(0)
        }
        Err(error) => failed(console, &error),
    }
}

/// Persist a value for an option.
#[command("options:set")]
pub async fn set(
    /// Registered alias or option key.
    option: String,
    /// The value to store.
    value: String,
    /// The owner model's morph name.
    #[arg(long)]
    owner: Option<String>,
    /// The owner model's key.
    #[arg(long)]
    owner_id: Option<String>,
    /// Decode the value as JSON before storing.
    #[arg(long)]
    json: bool,
    /// Authorize as the actor with this key (default: bypass authorization).
    #[arg(long = "as")]
    actor: Option<String>,
    console: &mut Console,
    options: Inject<dyn OptionsApi>,
) -> laravel::Result<u8> {
    let result = async {
        let owner = resolve_owner(&*options, owner.as_deref(), owner_id.as_deref()).await?;
        let entry = options.resolve(&option)?;
        let value = if json {
            serde_json::from_str::<Value>(&value).map_err(|error| OptionsError::InvalidPayload {
                message: format!("The value is not valid JSON: {error}"),
            })?
        } else {
            Value::String(value.clone())
        };
        as_actor(&*options, actor.as_deref(), options.set(&entry, value, owner.as_ref())).await
    }
    .await;
    match result {
        Ok(()) => {
            console.info(format!("Option [{option}] updated."));
            Ok(0)
        }
        Err(error) => failed(console, &error),
    }
}

/// Export stored options as JSON.
#[command("options:export")]
pub async fn export(
    /// The owner model's morph name.
    #[arg(long)]
    owner: Option<String>,
    /// The owner model's key.
    #[arg(long)]
    owner_id: Option<String>,
    /// Write the JSON export to this file path.
    #[arg(long)]
    path: Option<String>,
    console: &mut Console,
    options: Inject<dyn OptionsApi>,
) -> laravel::Result<u8> {
    let owner = match resolve_owner(&*options, owner.as_deref(), owner_id.as_deref()).await {
        Ok(owner) => owner,
        Err(error) => return failed(console, &error),
    };
    // System code, like the other commands: authorization does not apply.
    let json = match without_authorization(options.export_json(owner.as_ref(), false)).await {
        Ok(json) => json,
        Err(error) => return failed(console, &error),
    };
    if let Some(path) = path {
        tokio::fs::write(&path, json).await?;
        console.info(format!("Options exported to {path}."));
        return Ok(0);
    }
    console.line(json);
    Ok(0)
}

/// Import options from a JSON export file.
#[command("options:import")]
pub async fn import(
    /// Path to a JSON export file.
    path: String,
    console: &mut Console,
    options: Inject<dyn OptionsApi>,
) -> laravel::Result<u8> {
    let Ok(json) = tokio::fs::read_to_string(&path).await else {
        console.error(format!("File not found: {path}"));
        return Ok(FAILURE);
    };
    // System code, like the other commands: authorization does not apply.
    match without_authorization(options.import_json(&json)).await {
        Ok(count) => {
            console.info(format!("Imported {count} option(s)."));
            Ok(0)
        }
        Err(error) => failed(console, &error),
    }
}

/// Prints an option error the way the PHP twin does (every validation message on its own
/// line), or passes a framework failure up.
fn failed(console: &mut Console, error: &OptionsError) -> laravel::Result<u8> {
    match error {
        OptionsError::Invalid(errors) => {
            for message in errors.errors().values().flatten() {
                console.error(message);
            }
        }
        OptionsError::Framework(error) => return Err(laravel::Error::msg(error.to_string())),
        error => console.error(error.to_string()),
    }
    Ok(FAILURE)
}

/// The `--owner` / `--owner-id` pair as an owner (`None` without `--owner`).
async fn resolve_owner(
    options: &dyn OptionsApi,
    owner: Option<&str>,
    owner_id: Option<&str>,
) -> Result<Option<ModelRef>, OptionsError> {
    let Some(morph) = owner else {
        return Ok(None);
    };
    if options.registry().owner_entry(morph).is_none() {
        return Err(OptionsError::InvalidOwner {
            owner: morph.to_owned(),
        });
    }
    let Some(id) = owner_id else {
        return Err(OptionsError::InvalidOwner {
            owner: format!("{morph} (missing --owner-id)"),
        });
    };
    let reference = crate::keys::parse(&RefKey::String(id.to_owned())).map(|key| ModelRef {
        kind: morph.to_owned(),
        id: crate::keys::to_ref(&key),
    });
    match reference {
        Some(reference) if owner_exists(options.registry(), &reference).await? => Ok(Some(reference)),
        _ => Err(OptionsError::InvalidOwner {
            owner: format!("{morph} (no record with --owner-id={id})"),
        }),
    }
}

/// Runs `work` as the `--as` actor, or with authorization bypassed without one.
async fn as_actor<T>(
    options: &dyn OptionsApi,
    actor: Option<&str>,
    work: impl Future<Output = Result<T, OptionsError>>,
) -> Result<T, OptionsError> {
    let Some(key) = actor else {
        return without_authorization(work).await;
    };
    let unknown = || OptionsError::InvalidOwner {
        owner: format!("user [{key}]"),
    };
    let Some(morph) = options.registry().actor_morph() else {
        return Err(unknown());
    };
    let Some(id) = crate::keys::parse(&RefKey::String(key.to_owned())) else {
        return Err(unknown());
    };
    let reference = ModelRef {
        kind: morph.to_owned(),
        id: crate::keys::to_ref(&id),
    };
    if !owner_exists(options.registry(), &reference).await? {
        return Err(unknown());
    }
    acting_as(Some(reference), work).await
}

/// A value as the commands print it: strings as they are, booleans as `true`/`false`, numbers
/// as PHP prints them, arrays as JSON, `null` as `null_as`.
fn stringify(value: &Value, null_as: &str) -> String {
    match value {
        Value::Null => null_as.to_owned(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => if *flag { "true" } else { "false" }.to_owned(),
        Value::Number(number) => match number.as_f64() {
            Some(float) if number.is_f64() => php::float_to_string(float),
            _ => number.to_string(),
        },
        Value::Array(_) | Value::Object(_) => php::json_encode(value),
    }
}

/// Create a new option (an `impl Setting` in `src/options/`).
#[command("make:option")]
pub async fn make_option(
    /// The option's type name (`PascalCase`).
    name: String,
    /// The value cast (string, integer, boolean, float, array, date, datetime …).
    #[arg(long)]
    cast: Option<String>,
    /// An enum to store, as a Rust path (`crate::enums::Status`).
    #[arg(long = "enum")]
    enumeration: Option<String>,
    /// Encrypt the value at rest.
    #[arg(long)]
    encrypted: bool,
    /// The option key (defaults to the type name).
    #[arg(long)]
    key: Option<String>,
    /// Overwrite the file if it exists.
    #[arg(long)]
    force: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let stub = crate::generators::option(
        &name,
        key.as_deref(),
        cast.as_deref(),
        enumeration.as_deref(),
        encrypted,
    );
    write_stub(console, "Option", stub, force).await
}

/// Create a new option group (an `impl OptionGroup` in `src/settings/`).
#[command("make:option-group")]
pub async fn make_option_group(
    /// The group's type name (`PascalCase`).
    name: String,
    /// Comma-separated option paths to pre-fill (`crate::options::Theme`).
    #[arg(long)]
    options: Option<String>,
    /// Overwrite the file if it exists.
    #[arg(long)]
    force: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let stub = crate::generators::group(&name, options.as_deref());
    write_stub(console, "OptionGroup", stub, force).await
}

/// Writes a generated file under the base path, as PHP's `GeneratorCommand`.
async fn write_stub(
    console: &mut Console,
    kind: &str,
    stub: Result<crate::generators::Stub, crate::generators::Refusal>,
    force: bool,
) -> laravel::Result<u8> {
    let stub = match stub {
        Ok(stub) => stub,
        Err(message) => {
            console.error(message);
            return Ok(FAILURE);
        }
    };
    let file = laravel::config().app.base_path.join(&stub.path);
    if !force && tokio::fs::try_exists(&file).await.unwrap_or(false) {
        console.error(format!("{kind} already exists."));
        return Ok(FAILURE);
    }
    if let Some(directory) = file.parent() {
        tokio::fs::create_dir_all(directory).await?;
    }
    tokio::fs::write(&file, stub.source).await?;
    console.line(format!("{kind} [{}] created successfully.", stub.path));
    Ok(0)
}
