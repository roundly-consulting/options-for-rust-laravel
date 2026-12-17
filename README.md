<!-- roundly-hero:start -->
<p align="center">
  <a href="https://roundly-consulting.com/open-source/docs/options-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=options-for-rust-laravel">
    <img src="https://raw.githubusercontent.com/roundly-consulting/options-for-rust-laravel/main/art/hero.png" alt="Options for Rust Laravel — Roundly open source" width="100%">
  </a>
</p>
<!-- roundly-hero:end -->

<!-- roundly-badges:start -->
<p align="center">
  <a href="https://crates.io/crates/options-for-rust-laravel"><img src="https://img.shields.io/crates/v/options-for-rust-laravel?style=flat-square&label=release" alt="Latest release"></a>
  <a href="https://docs.rs/options-for-rust-laravel"><img src="https://img.shields.io/docsrs/options-for-rust-laravel?style=flat-square&label=docs.rs" alt="docs.rs"></a>
  <a href="https://github.com/roundly-consulting/options-for-rust-laravel/actions/workflows/run-tests.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/options-for-rust-laravel/run-tests.yml?branch=main&style=flat-square&label=tests" alt="Tests"></a>
  <a href="https://github.com/roundly-consulting/options-for-rust-laravel/actions/workflows/lint.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/options-for-rust-laravel/lint.yml?branch=main&style=flat-square&label=lint" alt="Lint"></a>
  <a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/donate-support%20our%20open%20source-F24E29?style=flat-square&logo=stripe&logoColor=white" alt="Donate"></a>
  <a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/patreon-become%20a%20patron-F96854?style=flat-square&logo=patreon&logoColor=white" alt="Patreon"></a>
  <a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=options-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=flat-square&logo=bitcoin&logoColor=white" alt="Crypto"></a>
</p>
<!-- roundly-badges:end -->

# Options for Rust Laravel

Typed global and per-model settings for Laravel Rust: one `options` table, PHP-compatible values,
encryption at rest, two-level caching, setting groups, observers, opt-in authorization and
import/export. The Rust twin of `options-for-laravel`, reading and writing the same rows.

## Installation

Requires Rust 1.99 and Laravel Rust 0.4.

```bash
cargo add options-for-rust-laravel
```

The crate's `sqlite`, `postgres` and `mysql` features are for its standalone builds, tests and
docs.rs only: your app's own `laravel-rust` driver feature (`database-postgres`, `database-mysql`
or `database-sqlite`) completes the build. Owners keyed by UUID or ULID take the `uuid-keys` /
`ulid-keys` feature in your `Cargo.toml`.

## Usage

Declare an option, register the provider, then read and write it globally or per model:

```rust
use laravel::Application;
use options_for_rust_laravel::{HasOptions, OptionsServiceProvider, Setting, SoftDeletable};

pub struct Theme;

impl Setting for Theme {
    const KEY: &'static str = "theme";
    type Value = String;

    fn default_value() -> Option<String> {
        Some("light".into())
    }
}

impl HasOptions for Team {}
impl SoftDeletable for Team {} // or `const DELETED_AT` for a soft-deleted model

Application::configure().with_providers(|providers| {
    providers.add(OptionsServiceProvider::new().option::<Theme>().owner::<Team>());
});

Theme::global().get().await?;              // Some("light"): the default
Theme::global().set("dark").await?;
team.option::<Theme>().set("blue").await?;  // only this team
team.option::<Theme>().get().await?;        // Some("blue")
team.option::<Theme>().forget().await?;     // back to the default
```

Tests swap in the fake:

```rust
let fake = Arc::new(OptionsFake::replacing(&*options().await?));
app.swap_as(fake.clone() as Arc<dyn OptionsApi>);
// … run the code under test …
fake.assert_set(&Theme::entry(), Some(&json!("dark")), None);
```

<!-- roundly-docs:start -->
## Documentation

The full documentation (configuration, every feature and its API, and testing) lives on our
website: **[roundly-consulting.com/open-source/docs/options-for-rust-laravel](https://roundly-consulting.com/open-source/docs/options-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=options-for-rust-laravel)**

Release notes are in [CHANGELOG.md](CHANGELOG.md). To contribute, see the
[contributing guide](https://github.com/roundly-consulting/.github/blob/main/CONTRIBUTING.md).
<!-- roundly-docs:end -->

<!-- roundly-support:start -->
## Support our work

This crate is free and open source, built and maintained by
[Roundly Consulting](https://roundly-consulting.com/open-source?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=options-for-rust-laravel).
If it saves you time, please consider supporting our open-source work — a one-time donation, a
monthly pledge on Patreon or a crypto donation helps fund maintenance, new features and new
packages.

<a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/Donate-Support%20Roundly%20open%20source-F24E29?style=for-the-badge&logo=stripe&logoColor=white" alt="Donate to Roundly open source"></a>
<a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/Patreon-Become%20a%20patron-F96854?style=for-the-badge&logo=patreon&logoColor=white" alt="Become a patron on Patreon"></a>
<a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=options-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/Crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=for-the-badge&logo=bitcoin&logoColor=white" alt="Donate crypto: BTC, ETH, BNB or SOL"></a>
<!-- roundly-support:end -->

## License

The MIT License (MIT). See [LICENSE.md](LICENSE.md).
