# Changelog

All notable changes to `options-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## 0.2.0 - 2026-12-17

### Changed

- Builds on Laravel Rust 0.4 (`laravel-rust = "0.4"`) and package-toolkit 0.2.
- **Breaking:** with `ulid-keys`, `OwnerKey` is `laravel::str::Ulid` (the toolkit's `LowerUlid` is
  gone). It still stores and prints lower case, as PHP's `HasUlids`.

## 0.1.0 - 2026-12-16

### Changed

- Builds on Laravel Rust 0.3 (`laravel-rust = "0.3"`); migrations take 0.3's `Transaction`.
- With `ulid-keys`, owner keys are the toolkit's `LowerUlid`: `owner_id` is bound and stored lower
  case, as PHP's `HasUlids` writes it, so rows the PHP twin wrote match on PostgreSQL and SQLite.
- `.owner::<M>()` / `.actor::<M>()` take an `M: SoftDeletable` (re-exported from the toolkit). A
  trashed owner or actor is no record for the commands and the import's authorization, as PHP's
  `query()->find()` under `SoftDeletes`.

### Added

- The Rust twin of `options-for-laravel`: typed options (`Setting`) stored globally or per
  owner model in the PHP twin's `options` table, with its column formats, owner scopes and
  cache fingerprints.
- PHP-compatible casts for strings, booleans, integers, floats, dates, JSON values and enums,
  and encryption at rest with the application key.
- An in-request memo over a generation-keyed persistent cache, setting groups with
  definitions, per-option observers, `OptionSet` / `OptionForgotten` / `OptionResolved` events,
  opt-in authorization with an `OptionGate`, and JSON import/export.
- The `options:list`, `options:get`, `options:set`, `options:export`, `options:import` and
  `options:clear-cache` commands, and `OptionsFake` for tests.
- `PendingOptions::reset` / `remember` and `OptionHandle::reset`, as on the PHP twin's
  `PendingOptions`.
- UUID and ULID owner keys (`OPTIONS_KEY_TYPE=uuid|ulid`) with the `uuid-keys` / `ulid-keys`
  feature; `OwnerKey` and `key_type()` name the build's key type.
- `ModelRef`, `RefKey` and `async_trait` are re-exported, so hosts need no toolkit line.
- `make:option` (`--cast`, `--enum`, `--encrypted`, `--key`, `--force`) and `make:option-group`
  (`--options`, `--force`), the PHP twin's generators, writing an `impl Setting` /
  `impl OptionGroup` into `src/options/` / `src/settings/`.

### Fixed

- Owner keys must be canonical: `"05"`, `"+5"` and `" 5"` are refused (`InvalidOwner`) instead
  of sharing owner 5's scope, so one owner never answers to several spellings.
- `options()` fails with the toolkit's `NoApplication` outside a running application.

- A stored value an option can't read fails with `UnreadableValue` (500) and never echoes the
  value, which could be a decrypted secret.
- Maps and structs read PHP's empty array `[]`; a `Vec` reads a PHP array that lost list keys.
- An `OPTIONS_CACHE_TTL` past ten years no longer panics on every cached read and write.
- An import adopts a row a concurrent first write inserted instead of failing.
- Owner keys like `"05"` and `"+5"` share the owner's scope and cache entries.
- `OptionsFake` lists in write order and refuses non-integer owners, like the manager.
- Error messages name Rust items instead of PHP classes.
- A write the option's type can't hold fails with `InvalidValue` instead of storing `null` or a
  clamped number: no enum case, a string for a list, an integer out of an `i32`/`u32` range, NaN
  or ±infinity. A stored infinity reads as `UnreadableValue`, not `null`; reads still clamp integers.
- `OptionsFake::set_if_absent` checks the write first and never the read, as `WriteOptionIfAbsent`,
  and a forgotten option set again keeps its place in `all()` and `export()`.
