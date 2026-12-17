# Changelog

All notable changes to `credits-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## 0.2.0 - 2026-12-17

### Changed

- Builds on Laravel Rust 0.4 (`laravel-rust = "0.4"`) and the 0.2 roundly crates.
- **Breaking:** with `ulid-keys` / `ulid-ids`, `HostKey` / `CreditId` are `laravel::str::Ulid` (lower case, as
  PHP's `HasUlids` stores them) instead of the toolkit's removed `LowerUlid`. Owner keys still read all lower or
  all upper case, never mixed.

## 0.1.0 - 2026-12-16

### Added

- The Laravel Rust twin of `credits-for-laravel` 2.3.0: the append-only signed 64-bit ledger
  with named buckets, the row-locked overdraft guard (minimum balance, per-call and global
  overdraft), exact balances, totals and point-in-time reads, `set_to`, holds with capture,
  release and expiry (`credits:expire-holds`, `ExpireCreditHoldsJob`), idempotent periodic
  resets (`credits:reset`), `credits:modify`, currency-denominated buckets on
  `money-for-rust-laravel`, nested budgets (credit parents and extra ceilings), the
  `HasCredits` / `HasCreditParent` host traits, the five events, the `CreditsFake`, English and
  Slovak messages, and the PHP twin's schema and contract fixtures.
- `ModelRef`, `RefKey` and `async_trait` are re-exported at the crate root, so the app doesn't
  add the toolkit for them.
- CI runs the doctests (`cargo test --doc`), which `llvm-cov` skips.
- UUID and ULID keys, PHP's `credits.key_type` and `credits.primary_key_type`, as build features:
  `uuid-keys` / `ulid-keys` key the owners (`HostKey`), `uuid-ids` / `ulid-ids` key the ledger
  rows and holds (`CreditId`). `CREDITS_KEY_TYPE` and `CREDITS_PRIMARY_KEY_TYPE` must name the
  type the build stores, or the boot stops. CI runs the key builds on SQLite and PostgreSQL.

### Changed

- `credits()` resolves through the toolkit's `app::resolve`, and every `CreditsManager` method
  that reads the database returns `CreditsError::Framework` outside a running application,
  never a panic.
- A string owner key counts only in its canonical spelling: `"5"` names owner 5, while `"05"`,
  `"+5"` and `" 5"` are `UnsupportedKey`.
- Builds on Laravel Rust 0.3 (`laravel-rust = "0.3"`); migrations take 0.3's `Transaction`.
- With `ulid-keys` / `ulid-ids`, `HostKey` / `CreditId` are the toolkit's `LowerUlid`: owner keys and
  the ledger's own ids are bound and stored lower case, as PHP's `HasUlids` writes them, so rows the
  PHP twin wrote match on PostgreSQL and SQLite and the hold expiry sweep walks them. A ULID owner key
  now reads in lower or upper case (mixed case is still `UnsupportedKey`); both name the same owner.

### Fixed

- `CreditsFake` reads a point-in-time balance at the stored precision: it truncates the row time
  and `at` to the default connection's `DB_TIME_PRECISION`, as the real ledger does, instead of
  rounding both to the nearest second.
- A scope named by the owner's canonical text key (`"5"`) captures and releases that owner's
  holds instead of refusing them as `ForeignHold`.
- The hold expiry sweep pages on the hold's own key, so UUID and ULID ids (`uuid-ids` / `ulid-ids`)
  expire instead of failing; lower-case ULIDs stop the sweep with an error instead of looping.
