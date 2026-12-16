<!-- roundly-hero:start -->
<p align="center">
  <a href="https://roundly-consulting.com/open-source/docs/credits-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=credits-for-rust-laravel">
    <img src="https://raw.githubusercontent.com/roundly-consulting/credits-for-rust-laravel/main/art/hero.png" alt="Credits for Rust Laravel — Roundly open source" width="100%">
  </a>
</p>
<!-- roundly-hero:end -->

<!-- roundly-badges:start -->
<p align="center">
  <a href="https://crates.io/crates/credits-for-rust-laravel"><img src="https://img.shields.io/crates/v/credits-for-rust-laravel?style=flat-square&label=release" alt="Latest release"></a>
  <a href="https://docs.rs/credits-for-rust-laravel"><img src="https://img.shields.io/docsrs/credits-for-rust-laravel?style=flat-square&label=docs.rs" alt="docs.rs"></a>
  <a href="https://github.com/roundly-consulting/credits-for-rust-laravel/actions/workflows/run-tests.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/credits-for-rust-laravel/run-tests.yml?branch=main&style=flat-square&label=tests" alt="Tests"></a>
  <a href="https://github.com/roundly-consulting/credits-for-rust-laravel/actions/workflows/lint.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/credits-for-rust-laravel/lint.yml?branch=main&style=flat-square&label=lint" alt="Lint"></a>
  <a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/donate-support%20our%20open%20source-F24E29?style=flat-square&logo=stripe&logoColor=white" alt="Donate"></a>
  <a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/patreon-become%20a%20patron-F96854?style=flat-square&logo=patreon&logoColor=white" alt="Patreon"></a>
  <a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=credits-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=flat-square&logo=bitcoin&logoColor=white" alt="Crypto"></a>
</p>
<!-- roundly-badges:end -->

# Credits for Rust Laravel

Credits and wallet balances for Laravel Rust: an append-only signed ledger with named buckets, a
row-locked overdraft guard that holds under concurrency, holds, idempotent periodic resets,
currency buckets and nested budgets. The twin of `credits-for-laravel`, sharing its tables and
wire formats.

## Installation

Requires Rust 1.99 and Laravel Rust 0.3.

```bash
cargo add credits-for-rust-laravel
cargo add money-for-rust-laravel
```

The crate's `sqlite`, `postgres` and `mysql` features are for its standalone builds, tests and
docs.rs only: your app's own `laravel-rust` driver feature (`database-postgres`, `database-mysql` or
`database-sqlite`) completes the build. Owners keyed by UUID or ULID (`CREDITS_KEY_TYPE`), or a
ledger keyed by them (`CREDITS_PRIMARY_KEY_TYPE`), enable a feature in `Cargo.toml`:

```toml
credits-for-rust-laravel = { version = "0.1", features = ["uuid-keys"] } # or "ulid-keys"; "uuid-ids" / "ulid-ids" for the ledger
```

## Usage

Register the providers and let a model own credits:

```rust
use credits_for_rust_laravel::{CreditsError, CreditsServiceProvider, HasCredits, ModelRef, ResetPeriod, credits_for};
use laravel::Application;
use money_for_rust_laravel::MoneyServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(MoneyServiceProvider);
    providers.add(CreditsServiceProvider::new());
});

impl HasCredits for User {}
```

Grant, spend, reserve and reset:

```rust
let wallet = credits_for(ModelRef::of(&ada));
wallet.add(100, Some("Welcome bonus"), None).await?;
wallet.deduct(30, Some("Report export"), None).await?;   // row-locked, never below the minimum
ada.credits_balance(None, None).await?;                   // 70

let refused = wallet.deduct(500, None, None).await;       // Err(CreditsError::InsufficientCredits)

wallet.bucket("promo").reset(ResetPeriod::Monthly, 50, None, None).await?; // once a month
ada.total_credits_balance(None).await?;                   // 120
```

<!-- roundly-docs:start -->
## Documentation

The full documentation (configuration, every feature and its API, and testing) lives on our
website: **[roundly-consulting.com/open-source/docs/credits-for-rust-laravel](https://roundly-consulting.com/open-source/docs/credits-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=credits-for-rust-laravel)**

Release notes are in [CHANGELOG.md](CHANGELOG.md). To contribute, see the
[contributing guide](https://github.com/roundly-consulting/.github/blob/main/CONTRIBUTING.md).
<!-- roundly-docs:end -->

<!-- roundly-support:start -->
## Support our work

This crate is free and open source, built and maintained by
[Roundly Consulting](https://roundly-consulting.com/open-source?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=credits-for-rust-laravel).
If it saves you time, please consider supporting our open-source work — a one-time donation, a
monthly pledge on Patreon or a crypto donation helps fund maintenance, new features and new
packages.

<a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/Donate-Support%20Roundly%20open%20source-F24E29?style=for-the-badge&logo=stripe&logoColor=white" alt="Donate to Roundly open source"></a>
<a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/Patreon-Become%20a%20patron-F96854?style=for-the-badge&logo=patreon&logoColor=white" alt="Become a patron on Patreon"></a>
<a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=credits-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/Crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=for-the-badge&logo=bitcoin&logoColor=white" alt="Donate crypto: BTC, ETH, BNB or SOL"></a>
<!-- roundly-support:end -->

## License

The MIT License (MIT). See [LICENSE.md](LICENSE.md).
