//! `make:option` and `make:option-group`: the PHP twin's generators, writing Rust. One test, so
//! nothing else writes to its scratch directory meanwhile.

#![allow(missing_docs)]

mod common;

use std::path::PathBuf;

use laravel::testing::prelude::*;

fn scratch() -> PathBuf {
    std::env::temp_dir().join(format!("options-make-{}", std::process::id()))
}

fn create_scratch() -> Application {
    common::configure()
        .with_envs([("APP_BASE_PATH".to_owned(), scratch().display().to_string())])
        .create()
}

fn read(relative: &str) -> String {
    std::fs::read_to_string(scratch().join(relative)).unwrap_or_default()
}

#[laravel::test(app = create_scratch)]
async fn the_generators_write_rust(app: Application) -> laravel::Result<()> {
    app.command("make:option ThemeOption --cast string")
        .await
        .assert_successful()
        .assert_output_contains("Option [src/options/theme_option.rs] created successfully.");
    let source = read("src/options/theme_option.rs");
    assert!(source.contains("pub struct ThemeOption;"), "{source}");
    assert!(source.contains("impl Setting for ThemeOption {"), "{source}");
    // PHP: the key defaults to the class name.
    assert!(
        source.contains("const KEY: &'static str = \"ThemeOption\";"),
        "{source}"
    );
    assert!(source.contains("type Value = String;"), "{source}");
    assert!(source.contains("false"), "{source}");

    app.command("make:option ThemeOption")
        .await
        .assert_failed()
        .assert_error_output_contains("Option already exists.");
    app.command("make:option ThemeOption --key theme --cast integer --force")
        .await
        .assert_successful();
    let source = read("src/options/theme_option.rs");
    assert!(source.contains("const KEY: &'static str = \"theme\";"), "{source}");
    assert!(source.contains("type Value = i64;"), "{source}");

    app.command("make:option SecretOption --encrypted")
        .await
        .assert_successful();
    assert!(read("src/options/secret_option.rs").contains("true"));

    app.command("make:option StatusOption --enum crate::enums::Status")
        .await
        .assert_successful();
    let source = read("src/options/status_option.rs");
    assert!(source.contains("use crate::enums::Status;"), "{source}");
    assert!(source.contains("type Value = Status;"), "{source}");
    assert!(source.contains("option_enum!(Status)"), "{source}");

    app.command("make:option not-a-name").await.assert_failed();
    app.command("make:option Other --cast decimal:2")
        .await
        .assert_failed()
        .assert_error_output_contains("Unknown cast [decimal:2]");
    app.command("make:option Other --enum crate::enums::9Status")
        .await
        .assert_failed();

    // PHP's chat-review C-14: a quote in the key must not break the generated source.
    app.command("make:option QuotedOption --key \"user's \\\"theme\\\"\"")
        .await
        .assert_successful();
    let source = read("src/options/quoted_option.rs");
    assert!(
        source.contains(r#"const KEY: &'static str = "user's \"theme\"";"#),
        "{source}"
    );

    app.command("make:option-group BillingSettings")
        .await
        .assert_successful()
        .assert_output_contains("OptionGroup [src/settings/billing_settings.rs] created successfully.");
    let source = read("src/settings/billing_settings.rs");
    assert!(source.contains("impl OptionGroup for BillingSettings {"), "{source}");
    // PHP: the key is the kebab-cased class name, the label its headline.
    assert!(
        source.contains("const KEY: &'static str = \"billing-settings\";"),
        "{source}"
    );
    assert!(source.contains("\"Billing Settings\""), "{source}");
    assert!(
        source.contains("// crate::options::ExampleOption::entry(),"),
        "{source}"
    );

    app.command("make:option-group BillingSettings")
        .await
        .assert_failed()
        .assert_error_output_contains("OptionGroup already exists.");

    app.command("make:option-group PlanSettings --options \"crate::options::Plan, crate::options::Seats\"")
        .await
        .assert_successful();
    let source = read("src/settings/plan_settings.rs");
    assert!(source.contains("crate::options::Plan::entry(),"), "{source}");
    assert!(source.contains("{OptionEntry, OptionGroup, Setting}"), "{source}");
    assert!(source.contains("crate::options::Seats::entry(),"), "{source}");

    app.command("make:option-group Bad --options \"crate::options::Plan, crate::\"")
        .await
        .assert_failed();
    let _ = std::fs::remove_dir_all(scratch());
    Ok(())
}
