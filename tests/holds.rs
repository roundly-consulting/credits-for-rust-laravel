//! Holds: reservations, their expiry, capture and release, and the guard that counts them.

// Integer owners and ids; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` /
// `uuid-ids` / `ulid-ids` builds.
#![cfg(not(any(
    feature = "uuid-keys",
    feature = "ulid-keys",
    feature = "uuid-ids",
    feature = "ulid-ids"
)))]

mod common;

use credits_for_rust_laravel::{
    CaptureHold, CreditHold, CreditHoldCaptured, CreditHoldExpired, CreditHoldReleased, CreditHoldStatus, CreditsError,
    CreditsHeld, ExpireCreditHoldsJob, HasCredits, HoldCredits, InvalidArgument, credits, credits_for,
};
use laravel::event;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use common::{owner, user};

fn create_lifetime() -> Application {
    common::configure_with(&[("CREDITS_HOLDS", "true"), ("CREDITS_HOLD_EXPIRE_AFTER_MINUTES", "15")]).create()
}

#[laravel::test(app = common::create)]
async fn holds_are_refused_while_disabled(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = user("Ada").await?;
    assert!(matches!(
        ada.hold_credits(1, None, None, None).await,
        Err(CreditsError::HoldsDisabled)
    ));
    assert_eq!(ada.held_credits(None).await?, 0);
    assert_eq!(ada.available_credits(None).await?, 0);
    app.command("credits:expire-holds")
        .await
        .assert_successful()
        .assert_error_output_contains("Credit holds are disabled; nothing to expire.");
    Ok(())
}

#[laravel::test(app = common::create_holds)]
async fn a_hold_reserves_credits_until_resolved(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let events = event::fake();
    let ada = user("Ada").await?;
    ada.modify_credits(100, None, false, None).await?;
    let mut hold = ada.hold_credits(40, None, Some("Order"), None).await?;
    assert!(hold.is_active(laravel::now().timestamp()) && !hold.is_linked() && hold.is_owned_by(&owner(&ada)));
    assert_eq!(
        (ada.held_credits(None).await?, ada.available_credits(None).await?),
        (40, 60)
    );
    assert!(ada.has_available_credits(60, None).await? && !ada.has_available_credits(61, None).await?);
    events.assert_dispatched_where::<CreditsHeld>(|event| event.available == 60);

    let credit = credits()
        .await?
        .capture(&mut hold, CaptureHold::amount(25).meta(serde_json::json!({ "x": 1 })))
        .await?;
    assert_eq!((credit.amount, credit.description.as_deref()), (-25, Some("Order")));
    assert_eq!(
        (hold.status, hold.captured_amount, hold.credit_id),
        (CreditHoldStatus::Captured, Some(25), Some(credit.id))
    );
    events.assert_dispatched_where::<CreditHoldCaptured>(|event| event.released == 15);
    assert_eq!(
        (ada.credits_balance(None, None).await?, ada.held_credits(None).await?),
        (75, 0)
    );

    let again = credits().await?.release(&mut hold).await;
    assert!(matches!(again, Err(CreditsError::HoldNotActive { status, .. }) if status == "captured"));
    Ok(())
}

#[laravel::test(app = common::create_holds)]
async fn holds_check_their_arguments(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = owner(&user("Ada").await?);
    credits_for(ada.clone()).add(10, None, None).await?;
    let api = credits().await?;
    assert!(matches!(
        api.hold(&ada, HoldCredits::new(0)).await,
        Err(CreditsError::InvalidArgument(InvalidArgument::HoldAmount { .. }))
    ));
    let past = laravel::now().timestamp() - 1.seconds();
    assert!(matches!(
        api.hold(&ada, HoldCredits::new(1).expires_at(past)).await,
        Err(CreditsError::InvalidArgument(InvalidArgument::HoldExpiry { .. }))
    ));
    assert!(
        api.hold(&ada, HoldCredits::new(11))
            .await
            .is_err_and(|error| error.is_insufficient())
    );
    let mut hold = api
        .hold(
            &ada,
            HoldCredits::new(10)
                .bucket("default")
                .description("d")
                .meta(serde_json::json!({})),
        )
        .await?;
    assert!(matches!(
        api.capture(&mut hold, CaptureHold::amount(0)).await,
        Err(CreditsError::InvalidArgument(InvalidArgument::CaptureAmount { .. }))
    ));
    assert!(matches!(
        api.capture(&mut hold, CaptureHold::amount(11)).await,
        Err(CreditsError::InvalidArgument(InvalidArgument::CaptureAmount { .. }))
    ));
    // Over the hold, when allowed and the balance covers it.
    credits_for(ada.clone()).add(5, None, None).await?;
    let credit = api
        .capture(
            &mut hold,
            CaptureHold::amount(12).allow_overdraft(true).description("more"),
        )
        .await?;
    assert_eq!(credit.amount, -12);
    Ok(())
}

#[laravel::test(app = common::create_holds)]
async fn a_scope_only_resolves_its_own_holds(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let events = event::fake();
    let (ada, lin) = (owner(&user("Ada").await?), owner(&user("Lin").await?));
    credits_for(ada.clone()).add(10, None, None).await?;
    let mut hold = credits_for(ada.clone()).hold(5, None, None, None).await?;
    assert!(matches!(
        credits_for(lin.clone()).release(&mut hold).await,
        Err(CreditsError::ForeignHold { .. })
    ));
    assert!(matches!(
        credits_for(lin).capture(&mut hold, None, None, None).await,
        Err(CreditsError::ForeignHold { .. })
    ));
    credits_for(ada.clone()).release(&mut hold).await?;
    assert_eq!(hold.status, CreditHoldStatus::Released);
    events.assert_dispatched::<CreditHoldReleased>();
    let mut gone = hold.clone();
    gone.id = 999_999;
    assert!(
        matches!(credits().await?.release(&mut gone).await, Err(CreditsError::HoldNotActive { status, .. }) if status == "deleted")
    );
    Ok(())
}

#[laravel::test(app = common::create_holds)]
async fn a_scope_named_by_the_canonical_text_key_resolves_its_own_hold(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = user("Ada").await?;
    // `"5"` names owner 5 everywhere else in the ledger: the hold made under one spelling is the
    // owner's under the other.
    let spelled = ModelRef::new("user", ada.id.to_string());
    credits_for(owner(&ada)).add(10, None, None).await?;
    let mut hold = credits_for(owner(&ada)).hold(5, None, None, None).await?;
    credits_for(spelled.clone())
        .capture(&mut hold, None, None, None)
        .await?;
    assert_eq!(hold.status, CreditHoldStatus::Captured);
    let mut second = credits_for(spelled.clone()).hold(2, None, None, None).await?;
    credits_for(owner(&ada)).release(&mut second).await?;
    assert_eq!(second.status, CreditHoldStatus::Released);
    // A non-canonical spelling is still another owner.
    let mut third = credits_for(owner(&ada)).hold(1, None, None, None).await?;
    assert!(matches!(
        credits_for(ModelRef::new("user", format!("0{}", ada.id)))
            .release(&mut third)
            .await,
        Err(CreditsError::ForeignHold { .. })
    ));
    Ok(())
}

#[laravel::test(app = create_lifetime)]
async fn holds_expire_after_the_configured_lifetime(app: Application) -> laravel::Result<()> {
    let start = laravel::now().timestamp();
    app.travel_to(start);
    let events = event::fake();
    let ada = user("Ada").await?;
    ada.modify_credits(100, None, false, None).await?;
    let hold = ada.hold_credits(30, None, None, None).await?;
    assert!(hold.expires_at.is_some());
    let lasting = ada.hold_credits(10, Some(start + 2.hours()), None, None).await?;

    app.travel_to(start + 16.minutes());
    assert_eq!(ada.held_credits(None).await?, 10);
    assert_eq!(
        CreditHold::query()
            .filter(CreditHold::stale(laravel::now().timestamp()))
            .count()
            .await?,
        1
    );
    app.command("credits:expire-holds")
        .await
        .assert_successful()
        .assert_error_output_contains("Expired 1 hold.");
    events.assert_dispatched_times::<CreditHoldExpired>(1);
    let fresh = CreditHold::query().find(hold.id).await?.map(|hold| hold.status);
    assert_eq!(fresh, Some(CreditHoldStatus::Expired));

    app.travel_to(start + 3.hours());
    ExpireCreditHoldsJob.dispatch().await?;
    let fresh = CreditHold::query().find(lasting.id).await?.map(|hold| hold.status);
    assert_eq!(fresh, Some(CreditHoldStatus::Expired));
    app.command("credits:expire-holds")
        .await
        .assert_successful()
        .assert_error_output_contains("Expired 0 holds.");
    assert_eq!(credits().await?.expire_holds(Some(start + 4.hours())).await?, 0);
    Ok(())
}

#[laravel::test(app = common::create_holds)]
async fn the_hold_factory_makes_active_holds(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = owner(&user("Ada").await?);
    let at = laravel::now().timestamp() + 1.hours();
    let hold = CreditHold::factory()
        .for_owner(&ada)
        .amount(7)
        .expires_at(at)
        .create()
        .await?;
    assert_eq!((hold.amount, hold.status), (7, CreditHoldStatus::Held));
    assert_eq!(credits().await?.held(&ada, None).await?, 7);
    assert_eq!(CreditHold::of(&ada)?.count().await?, 1);
    Ok(())
}
