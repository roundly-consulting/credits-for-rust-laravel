//! The README's usage example, run as written.

// Integer owners and ids; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` /
// `uuid-ids` / `ulid-ids` builds.
#![cfg(not(any(
    feature = "uuid-keys",
    feature = "ulid-keys",
    feature = "uuid-ids",
    feature = "ulid-ids"
)))]

mod common;

use std::sync::Arc;

use credits_for_rust_laravel::{CreditsApi, CreditsError, CreditsFake, HasCredits, ResetPeriod, credits_for};
use laravel::testing::prelude::*;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use common::user;

#[laravel::test(app = common::create)]
async fn the_readme_example_works(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = user("Ada").await?;

    let wallet = credits_for(ModelRef::of(&ada));
    wallet.add(100, Some("Welcome bonus"), None).await?;
    wallet.deduct(30, Some("Report export"), None).await?;
    assert_eq!(ada.credits_balance(None, None).await?, 70);

    let refused = wallet.deduct(500, None, None).await;
    assert!(matches!(refused, Err(CreditsError::InsufficientCredits { .. })));

    wallet
        .bucket("promo")
        .reset(ResetPeriod::Monthly, 50, None, None)
        .await?;
    assert_eq!(ada.total_credits_balance(None).await?, 120);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_fake_records_changes(app: Application) -> laravel::Result<()> {
    let fake = Arc::new(CreditsFake::default());
    app.swap_as(fake.clone() as Arc<dyn CreditsApi>);
    let ada = user("Ada").await?;
    let who = ModelRef::of(&ada);

    credits_for(who.clone()).add(100, None, None).await?;
    credits_for(who.clone()).deduct(30, None, None).await?;

    fake.assert_added(&who, Some(100), None);
    fake.assert_deducted(&who, Some(30), None);
    assert_eq!(ada.credits_balance(None, None).await?, 70);
    assert_eq!(credits_for_rust_laravel::Credit::query().count().await?, 0);
    Ok(())
}
