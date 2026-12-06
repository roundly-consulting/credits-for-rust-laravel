//! The ledger: grants, debits, the overdraft guard and its minimum, exact balances, point-in-time
//! reads, totals, soft-deleted rows, events and the host trait.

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
    Credit, CreditChange, CreditsError, CreditsModified, HasCredits, InvalidArgument, SetCredits, credits, credits_for,
};
use laravel::event;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

use common::{owner, user};

fn create_minimum() -> Application {
    common::configure_with(&[("CREDITS_MINIMUM_BALANCE", "20")]).create()
}

fn create_overdraft() -> Application {
    common::configure_with(&[("CREDITS_ALLOW_OVERDRAFT", "true")]).create()
}

fn create_money() -> Application {
    common::configure_with(&[("CREDITS_SCALE", "2"), ("CREDITS_CURRENCIES", "store_credit:EUR")]).create()
}

#[laravel::test(app = common::create)]
async fn grants_and_debits_move_the_balance(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = user("Ada").await?;
    let scope = credits_for(owner(&ada));
    let grant = scope
        .add(100, Some("Welcome"), Some(json!({ "source": "signup" })))
        .await?;
    assert_eq!((grant.amount, grant.bucket.as_str()), (100, "default"));
    assert_eq!(grant.meta, Some(json!({ "source": "signup" })));
    assert_eq!(grant.creditable(), owner(&ada));
    scope.deduct(30, None, None).await?;
    assert_eq!(ada.credits_balance(None, None).await?, 70);
    assert!(ada.has_credits(70, None, None).await?);
    assert!(!ada.has_credits(71, None, None).await?);
    assert_eq!(ada.credit_rows()?.count().await?, 2);
    assert_eq!(Credit::query().filter(Credit::grants()).count().await?, 1);
    assert_eq!(Credit::query().filter(Credit::deductions()).count().await?, 1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_debit_below_the_floor_is_refused_with_its_numbers(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = owner(&user("Ada").await?);
    credits_for(ada.clone()).add(100, None, None).await?;
    let refused = credits_for(ada.clone()).deduct(150, None, None).await;
    let Err(error) = refused else {
        panic!("the debit should be refused")
    };
    assert!(error.is_insufficient() && !error.blocked_by_parent() && !error.blocked_by_ceiling());
    assert_eq!(
        error.to_string(),
        "Insufficient credits: tried to deduct 150 but only 100 are available."
    );
    assert_eq!(credits().await?.balance(&ada, None, None).await?, 100);
    // One call may opt in.
    credits_for(ada.clone())
        .allow_overdraft(true)
        .deduct(150, None, None)
        .await?;
    assert_eq!(credits().await?.balance(&ada, None, None).await?, -50);
    // A grant is never guarded.
    credits_for(ada.clone()).add(10, None, None).await?;
    Ok(())
}

#[laravel::test(app = create_minimum)]
async fn the_minimum_balance_is_the_floor(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = owner(&user("Ada").await?);
    credits_for(ada.clone()).add(100, None, None).await?;
    credits_for(ada.clone()).deduct(80, None, None).await?;
    let refused = credits_for(ada.clone()).deduct(1, None, None).await;
    assert_eq!(
        refused.map(|_| ()).map_err(|error| error.to_string()),
        Err(
            "Insufficient credits: tried to deduct 1 but only 0 can be spent above the minimum balance of 20."
                .to_owned()
        )
    );
    Ok(())
}

#[laravel::test(app = create_overdraft)]
async fn the_overdraft_setting_lets_every_debit_through(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = owner(&user("Ada").await?);
    credits_for(ada.clone()).deduct(40, None, None).await?;
    assert_eq!(credits().await?.balance(&ada, None, None).await?, -40);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn amounts_are_checked(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = owner(&user("Ada").await?);
    let scope = credits_for(ada.clone());
    for (result, verb) in [
        (scope.add(-1, None, None).await, "add"),
        (scope.deduct(-1, None, None).await, "deduct"),
    ] {
        assert!(matches!(
            result,
            Err(CreditsError::InvalidArgument(InvalidArgument::Unsigned { verb: v, amount: -1 })) if v == verb
        ));
    }
    let max = scope.add(i64::MAX, None, None).await?;
    assert_eq!(max.amount, i64::MAX);
    let overflow = scope.add(1, None, None).await;
    assert!(matches!(overflow, Err(CreditsError::Overflow(_))));
    let zero = scope.modify(0, None, None).await?;
    assert_eq!(zero.amount, 0);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn set_to_writes_the_delta_or_nothing(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = user("Ada").await?;
    let delta = ada
        .set_credits_to(200, Some("Top up"), false, None)
        .await?
        .map(|credit| credit.amount);
    assert_eq!(delta, Some(200));
    assert!(ada.set_credits_to(200, None, false, None).await?.is_none());
    let down = credits()
        .await?
        .set_to(&owner(&ada), SetCredits::new(50).description("Down"))
        .await?;
    assert_eq!(down.map(|credit| credit.amount), Some(-150));
    // Lowering past the floor is guarded, unless allowed.
    assert!(ada.set_credits_to(-10, None, false, None).await.is_err());
    assert!(ada.set_credits_to(-10, None, true, None).await?.is_some());
    Ok(())
}

#[laravel::test(app = common::create)]
async fn buckets_and_totals_are_separate(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = user("Ada").await?;
    ada.modify_credits(100, None, false, None).await?;
    ada.modify_credits(50, None, false, Some("promo")).await?;
    ada.modify_credits(7, None, false, Some("gift")).await?;
    assert_eq!(ada.credits_balance(None, Some("promo")).await?, 50);
    assert_eq!(ada.total_credits_balance(None).await?, 157);
    assert_eq!(
        ada.credits_balance_for_buckets(&["promo", "gift", "promo"], None)
            .await?,
        57
    );
    assert_eq!(ada.credits_balance_for_buckets(&[], None).await?, 0);
    let view = ada.credit_scope().buckets(["promo", "default"]);
    assert!(view.has(150, None).await? && !view.has(151, None).await?);
    // Another owner's rows never count.
    let lin = user("Lin").await?;
    assert_eq!(lin.total_credits_balance(None).await?, 0);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_balance_can_be_read_at_a_point_in_time(app: Application) -> laravel::Result<()> {
    let start = laravel::now().timestamp();
    app.travel_to(start);
    let ada = user("Ada").await?;
    ada.modify_credits(100, None, false, None).await?;
    app.travel_to(start + 1.hours());
    ada.modify_credits(-30, None, false, None).await?;
    assert_eq!(ada.credits_balance(Some(start + 30.minutes()), None).await?, 100);
    assert_eq!(ada.credits_balance(Some(start - 1.minutes()), None).await?, 0);
    assert_eq!(ada.total_credits_balance(Some(start + 30.minutes())).await?, 100);
    assert_eq!(ada.credits_balance(None, None).await?, 70);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn soft_deleted_rows_no_longer_count(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = user("Ada").await?;
    let mut grant = ada.modify_credits(100, None, false, None).await?;
    ada.modify_credits(5, None, false, None).await?;
    update!(grant {
        deleted_at: Some(laravel::now().timestamp())
    })
    .await?;
    assert_eq!(ada.credits_balance(None, None).await?, 5);
    assert_eq!(ada.credit_rows()?.count().await?, 1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn every_change_dispatches_credits_modified(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let events = event::fake();
    let ada = owner(&user("Ada").await?);
    credits()
        .await?
        .modify(&ada, CreditChange::new(25).bucket("promo").meta(json!({ "a": 1 })))
        .await?;
    events.assert_dispatched_where::<CreditsModified>(|event| event.creditable == ada && event.balance == 25);
    // A refused change dispatches nothing more.
    let _ = credits_for(ada.clone()).deduct(100, None, None).await;
    events.assert_dispatched_times::<CreditsModified>(1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn display_helpers_format_minor_units(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = user("Ada").await?;
    ada.modify_credits(150, None, false, None).await?;
    // Stored at CREDITS_SCALE (0), shown with two places.
    assert_eq!(ada.display_credits(150, Some(2), None).await?, "150.00");
    assert_eq!(ada.display_credits_balance(None, None, None, None).await?, "150");
    assert!(ada.credits_currency(None).await?.is_none());
    assert!(matches!(
        ada.credits_balance_money(None, None).await,
        Err(CreditsError::NotDenominated { .. })
    ));
    Ok(())
}

#[laravel::test(app = create_money)]
async fn money_buckets_take_and_give_money(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = user("Ada").await?;
    assert_eq!(ada.display_credits_balance(None, None, None, None).await?, "0.00");
    let scope = ada.credit_scope().bucket("store_credit");
    let eur = |minor| money_for_rust_laravel::Money::of_minor(minor, "EUR");
    scope.add_money(&eur(1000)?, None, None).await?;
    scope.deduct_money(&eur(250)?, None, None).await?;
    assert!(scope.deduct_money(&eur(-1)?, None, None).await.is_err());
    assert_eq!(scope.money(None).await?.minor_i64()?, 750);
    assert_eq!(scope.format_money(Some("en")).await?, "€7.50");
    assert_eq!(
        ada.credits_currency(Some("store_credit"))
            .await?
            .map(|c| c.code().to_owned()),
        Some("EUR".to_owned())
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_factory_makes_ledger_rows(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = owner(&user("Ada").await?);
    let credit = Credit::factory()
        .for_owner(&ada)
        .bucket("promo")
        .amount(42)
        .create()
        .await?;
    assert_eq!((credit.amount, credit.bucket.as_str()), (42, "promo"));
    assert_eq!(credits().await?.balance(&ada, Some("promo"), None).await?, 42);
    let random = Credit::factory().for_owner(&ada).create().await?;
    assert!((-1000..=1000).contains(&random.amount));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_non_integer_owner_key_is_refused(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let odd = package_toolkit_for_rust_laravel::reference::ModelRef::new("user", "abc");
    assert!(matches!(
        credits_for(odd.clone()).add(1, None, None).await,
        Err(CreditsError::UnsupportedKey(_))
    ));
    assert!(matches!(
        credits().await?.balance(&odd, None, None).await,
        Err(CreditsError::UnsupportedKey(_))
    ));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn only_canonical_integer_spellings_name_an_owner(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = common::user("Ada").await?;
    let id = common::owner(&ada).int_key().unwrap_or_default();
    credits_for(common::owner(&ada)).add(7, None, None).await?;
    let spelled = credits_for_rust_laravel::ModelRef::new(common::owner(&ada).kind, id.to_string());
    assert_eq!(credits_for(spelled).balance(None).await?, 7);
    for odd in [format!("0{id}"), format!("+{id}"), format!(" {id}")] {
        let owner = credits_for_rust_laravel::ModelRef::new("user", odd);
        assert!(matches!(
            credits_for(owner).balance(None).await,
            Err(CreditsError::UnsupportedKey(_))
        ));
    }
    Ok(())
}
