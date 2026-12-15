//! The fake: records every change, keeps an in-memory ledger on top of the real rows, guards and
//! resolves holds like the real ledger, and writes nothing.

// Integer owners and ids; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` /
// `uuid-ids` / `ulid-ids` builds.
#![cfg(not(any(
    feature = "uuid-keys",
    feature = "ulid-keys",
    feature = "uuid-ids",
    feature = "ulid-ids"
)))]

mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use credits_for_rust_laravel::{
    CaptureHold, Credit, CreditHold, CreditHoldStatus, CreditsApi, CreditsError, CreditsFake, HasCredits, ModelRef,
    Recorded, ResetPeriod, credits, credits_for,
};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

use common::{budget, owner, user};

fn fake(app: &Application) -> Arc<CreditsFake> {
    let fake = Arc::new(CreditsFake::default());
    app.swap_as(fake.clone() as Arc<dyn CreditsApi>);
    fake
}

fn panics(check: impl FnOnce()) -> String {
    match catch_unwind(AssertUnwindSafe(check)) {
        Ok(()) => panic!("the assertion should fail"),
        Err(payload) => payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|text| (*text).to_owned()))
            .unwrap_or_default(),
    }
}

#[laravel::test(app = common::create)]
async fn the_fake_records_changes_on_an_in_memory_ledger(app: Application) -> laravel::Result<()> {
    let fake = fake(&app);
    let ada = user("Ada").await?;
    let who = owner(&ada);
    // A saved row still counts.
    Credit::factory().for_owner(&who).amount(10).create().await?;
    fake.assert_nothing_modified();

    let grant = ada.modify_credits(100, None, false, None).await?;
    assert!(grant.id < 0);
    ada.modify_credits(-30, None, false, Some("default")).await?;
    ada.set_credits_to(50, None, false, None).await?;
    assert_eq!(ada.credits_balance(None, None).await?, 50);
    assert_eq!(ada.total_credits_balance(None).await?, 50);
    assert_eq!(ada.credits_balance_for_buckets(&[], None).await?, 0);
    assert_eq!(
        ada.credits_balance(Some(laravel::now().timestamp() - 1.hours()), None)
            .await?,
        0
    );
    assert!(
        credits_for(who.clone())
            .deduct(500, None, None)
            .await
            .is_err_and(|error| error.is_insufficient())
    );
    assert!(ada.set_credits_to(50, None, false, None).await?.is_none());

    fake.assert_added(&who, Some(100), Some("default"));
    fake.assert_deducted(&who, Some(30), None);
    fake.assert_set(&who, Some(50), None);
    fake.assert_nothing_held();
    fake.assert_nothing_captured();
    fake.assert_nothing_released();
    fake.assert_nothing_reset();
    assert_eq!(fake.recorded().first().map(|entry| entry.0), Some(Recorded::Added));
    // Nothing was written.
    assert_eq!(Credit::query().count().await?, 1);

    let message = panics(|| fake.assert_added(&who, Some(7), None));
    assert_eq!(
        message,
        format!(
            "Expected credits to be added for user #{}, amount 7, but none were.",
            who.id
        )
    );
    let message = panics(|| fake.assert_nothing_added());
    assert_eq!(message, "Expected no credits to be added, but some were.");
    let message = panics(|| fake.assert_nothing_modified());
    assert_eq!(message, "Expected no credits to be modified, but some were.");
    Ok(())
}

#[laravel::test(app = common::create_holds)]
async fn the_fake_holds_captures_and_releases(app: Application) -> laravel::Result<()> {
    let fake = fake(&app);
    let ada = user("Ada").await?;
    let who = owner(&ada);
    ada.modify_credits(100, None, false, None).await?;
    let api = credits().await?;
    let mut hold = ada.hold_credits(40, None, Some("Order"), None).await?;
    assert!(hold.id < 0);
    assert_eq!(
        (ada.held_credits(None).await?, ada.available_credits(None).await?),
        (40, 60)
    );
    assert!(ada.hold_credits(61, None, None, None).await.is_err());
    let credit = api.capture(&mut hold, CaptureHold::amount(25)).await?;
    assert_eq!((credit.amount, hold.status), (-25, CreditHoldStatus::Captured));
    assert!(matches!(
        api.release(&mut hold).await,
        Err(CreditsError::HoldNotActive { .. })
    ));
    let mut second = ada
        .hold_credits(5, Some(laravel::now().timestamp() + 1.minutes()), None, None)
        .await?;
    credits_for(who.clone()).release(&mut second).await?;
    let _third = ada
        .hold_credits(5, Some(laravel::now().timestamp() + 1.minutes()), None, None)
        .await?;
    app.travel(2.minutes());
    assert_eq!(api.expire_holds(None).await?, 1);
    assert_eq!(ada.held_credits(None).await?, 0);

    fake.assert_held(&who, Some(40), None);
    fake.assert_captured(&who, Some(25), None);
    fake.assert_released(&who, Some(5), None);
    assert_eq!(CreditHold::query().count().await?, 0);
    let message = panics(|| fake.assert_nothing_held());
    assert_eq!(message, "Expected no credits to be held, but some were.");
    Ok(())
}

#[laravel::test(app = common::create_holds)]
async fn the_fake_resolves_a_saved_hold(app: Application) -> laravel::Result<()> {
    let ada = owner(&user("Ada").await?);
    credits_for(ada.clone()).add(50, None, None).await?;
    let mut saved = credits_for(ada.clone()).hold(20, None, None, None).await?;
    let fake = fake(&app);
    assert_eq!(credits().await?.held(&ada, None).await?, 20);
    credits().await?.release(&mut saved).await?;
    assert_eq!(credits().await?.held(&ada, None).await?, 0);
    fake.assert_released(&ada, Some(20), None);
    // The row still reads as held: the fake wrote nothing.
    let row = CreditHold::query().find(saved.id).await?.map(|hold| hold.status);
    assert_eq!(row, Some(CreditHoldStatus::Held));
    Ok(())
}

#[laravel::test(app = common::create_nested)]
async fn the_fake_walks_credit_parents(app: Application) -> laravel::Result<()> {
    let team = budget(None, "Team", 30).await?;
    let person = owner(&budget(Some(&team), "Ada", 100).await?);
    let team = owner(&team);
    let fake = fake(&app);
    assert!(
        credits_for(person.clone())
            .deduct(50, None, None)
            .await
            .is_err_and(|error| error.blocked_by_parent())
    );
    credits_for(person.clone()).deduct(20, None, None).await?;
    fake.assert_deducted(&team, Some(20), None);
    let within = credits_for(person.clone()).available_within().await?;
    assert_eq!((within.available, within.limited_by), (10, team.clone()));
    let mut hold = credits_for(person.clone()).hold(5, None, None, None).await?;
    assert_eq!(credits().await?.held(&team, None).await?, 5);
    credits().await?.capture(&mut hold, CaptureHold::all()).await?;
    assert_eq!(credits().await?.balance(&team, None, None).await?, 5);
    fake.assert_captured(&team, Some(5), None);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_fake_resets_once_per_period(app: Application) -> laravel::Result<()> {
    let fake = fake(&app);
    let ada = user("Ada").await?;
    let who = owner(&ada);
    let first = ada.reset_credits(ResetPeriod::Yearly, 100, Some("promo")).await?;
    assert!(first.reset && first.credit.is_some());
    assert!(!ada.reset_credits(ResetPeriod::Yearly, 5, Some("promo")).await?.reset);
    fake.assert_reset(&who, Some("promo"), Some(&first.period));
    let message = panics(|| fake.assert_reset(&who, Some("default"), None));
    assert_eq!(
        message,
        format!(
            "Expected a reset for user #{}, bucket \"default\", but none was.",
            who.id
        )
    );
    assert_eq!(ada.credits_balance(None, Some("promo")).await?, 100);
    let message = panics(|| fake.assert_nothing_reset());
    assert_eq!(message, "Expected no reset, but one was.");
    assert_eq!(fake.format(150, Some(2), None, Some(2))?, "1.50");
    assert!(fake.currency(None)?.is_none());
    Ok(())
}

#[laravel::test(app = common::create_holds)]
async fn the_fake_matches_an_owner_by_its_canonical_key(app: Application) -> laravel::Result<()> {
    let fake = fake(&app);
    let ada = user("Ada").await?;
    let by_int = owner(&ada);
    let by_text = ModelRef::new(by_int.kind.clone(), by_int.id.to_string());

    credits_for(by_int.clone()).add(100, None, None).await?;
    assert_eq!(credits_for(by_text.clone()).balance(None).await?, 100);
    credits_for(by_text.clone()).deduct(10, None, None).await?;
    let hold = credits_for(by_text.clone()).hold(5, None, None, None).await?;
    assert_eq!(credits_for(by_int.clone()).held().await?, 5);
    assert_eq!(credits_for(by_int.clone()).balance(None).await?, 90);
    assert!(hold.is_owned_by(&by_int));

    fake.assert_added(&by_text, Some(100), None);
    fake.assert_deducted(&by_int, Some(10), None);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_fake_reads_a_balance_at_the_stored_precision(app: Application) -> laravel::Result<()> {
    let second: laravel::time::Timestamp = "2026-01-01T00:00:00Z".parse()?;
    app.travel_to(second + 200.milliseconds());
    let real = user("Real").await?;
    real.modify_credits(100, None, false, None).await?;
    let before = Some(second + 100.milliseconds());
    let after = Some(second + 300.milliseconds());
    assert_eq!(real.credits_balance(before, None).await?, 0);
    assert_eq!(real.credits_balance(after, None).await?, 100);

    fake(&app);
    let faked = user("Faked").await?;
    faked.modify_credits(100, None, false, None).await?;
    assert_eq!(faked.credits_balance(before, None).await?, 0);
    assert_eq!(faked.credits_balance(after, None).await?, 100);
    Ok(())
}
