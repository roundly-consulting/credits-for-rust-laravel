# Changelog

All notable changes to `credits-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## Unreleased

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

### Changed

- `credits()` resolves through the toolkit's `app::resolve`, and every `CreditsManager` method
  that reads the database returns `CreditsError::Framework` outside a running application,
  never a panic.
- A string owner key counts only in its canonical spelling: `"5"` names owner 5, while `"05"`,
  `"+5"` and `" 5"` are `UnsupportedKey`.
