# Changelog

All notable changes to `options-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## Unreleased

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

### Fixed

- A stored value an option can't read fails with `UnreadableValue` (500) and never echoes the
  value, which could be a decrypted secret.
- Maps and structs read PHP's empty array `[]`; a `Vec` reads a PHP array that lost list keys.
- An `OPTIONS_CACHE_TTL` past ten years no longer panics on every cached read and write.
- An import adopts a row a concurrent first write inserted instead of failing.
- Owner keys like `"05"` and `"+5"` share the owner's scope and cache entries.
- `OptionsFake` lists in write order and refuses non-integer owners, like the manager.
- Error messages name Rust items instead of PHP classes.
