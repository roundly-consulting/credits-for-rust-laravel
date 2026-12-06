//! Settings: defaults, env values, typos that stop the boot, and reads outside an application.

// Integer owners and ids; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` /
// `uuid-ids` / `ulid-ids` builds.
#![cfg(not(any(
    feature = "uuid-keys",
    feature = "ulid-keys",
    feature = "uuid-ids",
    feature = "ulid-ids"
)))]

mod common;

use credits_for_rust_laravel::{CreditsConfig, CreditsError, credits_for};
use laravel::testing::prelude::*;

fn create_unmigrated() -> Application {
    common::configure_with(&[("CREDITS_RUN_MIGRATIONS", "false")]).create()
}

#[laravel::test]
async fn the_test_application_boots_with_the_defaults() {
    let app = common::create();
    app.boot().await.unwrap_or_else(|error| panic!("{error}"));
    let config = app.config().section::<CreditsConfig>().clone();
    assert!(config.run_migrations && !config.allow_overdraft && !config.holds_enabled && !config.parents_enabled);
    assert_eq!(
        (config.bucket(), config.minimum_balance, config.scale.get()),
        ("default".to_owned(), 0, 0)
    );
    assert_eq!(config.hold_lifetime(), None);
    assert_eq!(config.describe_parents(), "DISABLED");
}

#[laravel::test]
async fn env_values_are_read() {
    let app = common::configure_with(&[
        ("CREDITS_DEFAULT_BUCKET", "main"),
        ("CREDITS_MINIMUM_BALANCE", "-50"),
        ("CREDITS_SCALE", "2"),
        ("CREDITS_ROUNDING", "half_even"),
        ("CREDITS_CURRENCIES", " store_credit : EUR ,, points:PTS, plain:"),
        ("CREDITS_HOLD_EXPIRE_AFTER_MINUTES", "0"),
        ("CREDITS_PARENTS", "true"),
        ("CREDITS_PARENTS_MAX_DEPTH", "3"),
        ("CREDITS_KEY_TYPE", " BIGINT "),
        ("CREDITS_PRIMARY_KEY_TYPE", ""),
    ])
    .create();
    app.boot().await.unwrap_or_else(|error| panic!("{error}"));
    let config = app.config().section::<CreditsConfig>().clone();
    assert_eq!(config.resolve(None), "main");
    assert_eq!(config.resolve(Some("promo")), "promo");
    assert_eq!(config.minimum_balance, -50);
    assert_eq!(config.hold_lifetime(), None);
    assert_eq!(config.describe_parents(), "ENABLED (max depth 3)");
    assert_eq!(
        config.currency_code("store_credit").ok().flatten().as_deref(),
        Some("EUR")
    );
    assert_eq!(config.currency_code("plain").ok().flatten(), None);
    assert_eq!(
        config
            .currency("store_credit")
            .ok()
            .flatten()
            .map(|currency| currency.exponent()),
        Some(2)
    );
    assert_eq!(config.currency("other").ok().flatten(), None);
}

#[laravel::test]
async fn a_blank_default_bucket_reads_as_default() {
    let app = common::configure_with(&[("CREDITS_DEFAULT_BUCKET", "  ")]).create();
    app.boot().await.unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(app.config().section::<CreditsConfig>().bucket(), "default");
}

#[laravel::test]
async fn an_unusable_setting_stops_the_boot() {
    for (key, value, message) in [
        ("CREDITS_KEY_TYPE", "uuid", "credits.key_type"),
        ("CREDITS_PRIMARY_KEY_TYPE", "ulid", "credits.primary_key_type"),
        ("CREDITS_CURRENCIES", "store_credit", "credits.currencies"),
        (
            "CREDITS_CURRENCIES",
            "store_credit:XXQ",
            "credits.currencies.store_credit",
        ),
    ] {
        let app = common::configure_with(&[(key, value)]).create();
        let error = app.boot().await.expect_err("the boot should fail");
        assert!(error.to_string().contains(message), "{key}={value}: {error}");
    }
}

#[laravel::test]
async fn an_out_of_range_or_mistyped_setting_refuses_the_app() {
    for (key, value) in [
        ("CREDITS_SCALE", "37"),
        ("CREDITS_PARENTS_MAX_DEPTH", "0"),
        ("CREDITS_MINIMUM_BALANCE", "ten"),
        ("CREDITS_HOLDS", "maybe"),
        ("CREDITS_ROUNDING", "sideways"),
    ] {
        let built = std::panic::catch_unwind(|| common::configure_with(&[(key, value)]).create());
        let refused = match built {
            Err(_) => true,
            Ok(app) => app.boot().await.is_err(),
        };
        assert!(refused, "{key}={value} should be refused");
    }
}

#[test]
fn a_malformed_currency_entry_is_reported_on_read() {
    let config = CreditsConfig {
        currencies: vec!["broken".to_owned()],
        ..CreditsConfig::default()
    };
    assert!(matches!(
        config.currency_code("x"),
        Err(CreditsError::InvalidConfiguration(_))
    ));
    assert!(config.validate().is_err());
}

#[test]
fn settings_read_outside_an_application_are_the_defaults() {
    let config = CreditsConfig::current();
    assert_eq!(config.bucket(), "default");
    assert!(!config.holds_enabled);
}

#[tokio::test]
async fn the_api_outside_an_application_fails_without_panicking() {
    let outcome = credits_for(package_toolkit_for_rust_laravel::reference::ModelRef::new("user", 1))
        .balance(None)
        .await;
    assert!(
        matches!(outcome, Err(CreditsError::Framework(ref error)) if error.to_string().contains("needs a running Laravel Rust application"))
    );
    assert!(credits_for_rust_laravel::credits().await.is_err());
    let manager = credits_for_rust_laravel::CreditsManager;
    let owner = credits_for_rust_laravel::ModelRef::new("user", 1);
    assert!(matches!(
        credits_for_rust_laravel::CreditsApi::balance(&manager, &owner, None, None).await,
        Err(CreditsError::Framework(_))
    ));
}

#[laravel::test(app = create_unmigrated)]
async fn the_migrations_can_be_left_to_the_host(app: Application) -> laravel::Result<()> {
    assert!(!app.config().section::<CreditsConfig>().run_migrations);
    let user = common::user("Ada").await?;
    let outcome = credits_for(common::owner(&user)).balance(None).await;
    assert!(
        matches!(outcome, Err(CreditsError::Framework(_))),
        "no credits table: {outcome:?}"
    );
    Ok(())
}
