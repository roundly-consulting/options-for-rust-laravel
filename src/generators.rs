//! The `make:option` / `make:option-group` stubs: the PHP twin's generators, writing a Rust
//! `impl Setting` / `impl OptionGroup` instead of a PHP class.

/// A generated file: its path under the application's base path, and its source.
pub(crate) struct Stub {
    pub path: String,
    pub source: String,
}

/// A Rust type name: ASCII, `PascalCase` (PHP's class name).
fn type_name(name: &str) -> bool {
    name.chars().next().is_some_and(|first| first.is_ascii_uppercase())
        && name.chars().all(|character| character.is_ascii_alphanumeric())
}

/// A Rust path such as `crate::enums::Status` (PHP's class string).
fn rust_path(path: &str) -> bool {
    let path = path.strip_prefix("::").unwrap_or(path);
    !path.is_empty()
        && path.split("::").all(|segment| {
            segment
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
                && segment
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_')
        })
}

/// `BillingSettings` → `["Billing", "Settings"]`.
fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for character in name.chars() {
        match words.last_mut() {
            Some(word) if !character.is_ascii_uppercase() => word.push(character),
            _ => words.push(character.to_string()),
        }
    }
    words
}

fn joined(name: &str, separator: &str) -> String {
    words(name)
        .iter()
        .map(|word| word.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(separator)
}

/// The Rust casts the PHP `--cast` names map to.
const CASTS: [(&str, &str); 13] = [
    ("string", "String"),
    ("int", "i64"),
    ("integer", "i64"),
    ("bool", "bool"),
    ("boolean", "bool"),
    ("float", "f64"),
    ("double", "f64"),
    ("real", "f64"),
    ("array", "serde_json::Value"),
    ("json", "serde_json::Value"),
    ("collection", "serde_json::Value"),
    ("date", "laravel::time::civil::Date"),
    ("datetime", "laravel::time::civil::DateTime"),
];

/// Why a stub could not be built: the message the command prints.
pub(crate) type Refusal = String;

/// The `make:option` stub (PHP `option.stub` / `option.enum.stub`).
pub(crate) fn option(
    name: &str,
    key: Option<&str>,
    cast: Option<&str>,
    enumeration: Option<&str>,
    encrypted: bool,
) -> Result<Stub, Refusal> {
    if !type_name(name) {
        return Err("The name must be a Rust type name (PascalCase).".to_owned());
    }
    let key = key.filter(|key| !key.is_empty()).unwrap_or(name);
    let (imports, value, note) = if let Some(path) = enumeration.filter(|path| !path.is_empty()) {
        if !rust_path(path) {
            return Err(format!("The enum [{path}] must be a Rust path (crate::enums::Status)."));
        }
        let base = path.rsplit("::").next().unwrap_or(path).to_owned();
        let note = format!(
            "\n/// `{base}` stores its backing value once declared with\n/// `options_for_rust_laravel::option_enum!({base})`."
        );
        (format!("\nuse {path};"), base, note)
    } else {
        let cast = cast.filter(|cast| !cast.is_empty()).unwrap_or("string");
        let Some((_, value)) = CASTS.iter().find(|(name, _)| *name == cast) else {
            let known = CASTS.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ");
            return Err(format!("Unknown cast [{cast}]. Use one of: {known}; or --enum."));
        };
        (String::new(), (*value).to_owned(), String::new())
    };
    let source = OPTION_STUB
        .replace("{{ imports }}", &imports)
        .replace("{{ note }}", &note)
        .replace("{{ class }}", name)
        .replace("{{ value }}", &value)
        .replace("{{ encrypted }}", if encrypted { "true" } else { "false" })
        // Last: the key is the one free text, so a `{{ … }}` inside it stays as written.
        .replace("{{ key }}", &format!("{key:?}"));
    Ok(Stub {
        path: format!("src/options/{}.rs", joined(name, "_")),
        source,
    })
}

/// The `make:option-group` stub (PHP `option-group.stub`).
pub(crate) fn group(name: &str, options: Option<&str>) -> Result<Stub, Refusal> {
    if !type_name(name) {
        return Err("The name must be a Rust type name (PascalCase).".to_owned());
    }
    let mut entries = Vec::new();
    for option in options.unwrap_or_default().split(',') {
        let option = option.trim();
        if option.is_empty() {
            continue;
        }
        if !rust_path(option) {
            return Err(format!(
                "The option [{option}] must be a Rust path (crate::options::Theme)."
            ));
        }
        entries.push(format!("            {option}::entry(),"));
    }
    // `entry()` comes from `Setting`, imported only when an entry calls it.
    let (imports, entries) = if entries.is_empty() {
        (
            "{OptionEntry, OptionGroup}",
            "            // crate::options::ExampleOption::entry(),".to_owned(),
        )
    } else {
        ("{OptionEntry, OptionGroup, Setting}", entries.join("\n"))
    };
    let label = words(name).join(" ");
    let source = GROUP_STUB
        .replace("{{ imports }}", imports)
        .replace("{{ class }}", name)
        .replace("{{ key }}", &format!("{:?}", joined(name, "-")))
        .replace("{{ label }}", &format!("{label:?}"))
        .replace("{{ options }}", &entries);
    Ok(Stub {
        path: format!("src/settings/{}.rs", joined(name, "_")),
        source,
    })
}

const OPTION_STUB: &str = r"use options_for_rust_laravel::Setting;{{ imports }}

/// Register it on the provider: `OptionsServiceProvider::new().option::<{{ class }}>()`.{{ note }}
pub struct {{ class }};

impl Setting for {{ class }} {
    const KEY: &'static str = {{ key }};

    type Value = {{ value }};

    fn default_value() -> Option<Self::Value> {
        None
    }

    fn encrypted() -> bool {
        {{ encrypted }}
    }

    // Override `validate` to check a value before each write (PHP: `rules()`).
}
";

const GROUP_STUB: &str = r"use options_for_rust_laravel::{{ imports }};

/// Register it on the provider: `OptionsServiceProvider::new().group::<{{ class }}>()`.
pub struct {{ class }};

impl OptionGroup for {{ class }} {
    const KEY: &'static str = {{ key }};

    fn label() -> String {
        {{ label }}.to_owned()
    }

    fn description() -> Option<String> {
        None
    }

    fn options() -> Vec<OptionEntry> {
        vec![
{{ options }}
        ]
    }
}
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_paths() {
        assert_eq!(joined("BillingSettings", "-"), "billing-settings");
        assert_eq!(joined("HTMLTheme", "_"), "h_t_m_l_theme");
        assert_eq!(words("BillingSettings").join(" "), "Billing Settings");
        assert!(rust_path("::crate::a::B") && rust_path("Status") && !rust_path("App\\Enums\\Status"));
        assert!(!rust_path("crate::") && !rust_path("") && !rust_path("crate::1a"));
        assert!(type_name("Theme") && !type_name("theme") && !type_name("Th-eme") && !type_name(""));
    }
}
