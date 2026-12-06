//! The PHP twin's contract fixtures, replayed: the SQLite schema of the four tables, the ledger
//! math (display formatting, period keys, every `i64` refusal and overdraft message), and the
//! stored rows, owner-lock versions and event sequence of the PHP scenario
//! (`ContractFixturesTest.php`). The fixtures come from SQLite, so the database checks run there.

// Integer owners and ids; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` /
// `uuid-ids` / `ulid-ids` builds.
#![cfg(not(any(
    feature = "uuid-keys",
    feature = "ulid-keys",
    feature = "uuid-ids",
    feature = "ulid-ids"
)))]

mod common;

use std::str::FromStr;
use std::sync::Mutex;

use credits_for_rust_laravel::{
    CaptureHold, Credit, CreditHold, CreditHoldCaptured, CreditHoldExpired, CreditHoldReleased, CreditsAvailability,
    CreditsError, CreditsHeld, CreditsModified, HasCredits, Period, ResetPeriod, Result, credits, credits_for, ledger,
    period_key,
};
use laravel::db::{self, FromRow};
use laravel::event::Event;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan, ZonedDateTime};
use money_for_rust_laravel::{Money, MoneyError, RoundingMode};
use package_toolkit_for_rust_laravel::locale;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde::Serialize;
use serde_json::{Value, json};
use testing_for_rust_laravel::goldens;

use common::{DIR, budget, owner, user};

const TABLES: &[&str] = &["credits", "credit_locks", "credit_holds", "credit_resets"];

/// The PHP class basename of what a call threw.
fn php_name(error: &CreditsError) -> &'static str {
    match error {
        CreditsError::InsufficientCredits { .. } => "InsufficientCreditsException",
        CreditsError::HoldNotActive { .. } => "CreditHoldNotActiveException",
        CreditsError::HoldsDisabled => "CreditHoldsDisabledException",
        CreditsError::ForeignHold { .. } => "ForeignCreditHoldException",
        CreditsError::LinkedHold { .. } => "LinkedCreditHoldException",
        CreditsError::ParentCycle { .. } | CreditsError::ParentTooDeep { .. } => "InvalidCreditParentException",
        CreditsError::NotDenominated { .. } => "BucketNotDenominatedException",
        CreditsError::Overflow(_) => "AmountOverflow",
        CreditsError::InvalidArgument(_) => "InvalidArgumentException",
        CreditsError::Money(MoneyError::CurrencyMismatch(_)) => "CurrencyMismatch",
        _ => "Unexpected",
    }
}

fn outcome<T: Serialize>(result: Result<T>) -> Value {
    match result {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": php_name(&error), "message": error.to_string() }),
    }
}

fn instant(at: Option<Timestamp>) -> Value {
    at.map_or(Value::Null, |at| json!(at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()))
}

#[allow(clippy::needless_pass_by_value, reason = "used with Result::map")]
fn within(availability: CreditsAvailability) -> Value {
    let availability = &availability;
    json!({
        "available": availability.available,
        "limited_by": availability.limited_by,
        "levels": availability.levels,
        "limited_by_ceiling": availability.limited_by_ceiling,
    })
}

fn id(credit: Option<Credit>) -> Option<i64> {
    credit.map(|credit| credit.id)
}

fn create_contract() -> Application {
    common::configure_with(&[
        ("CREDITS_HOLDS", "true"),
        ("CREDITS_PARENTS", "true"),
        ("CREDITS_CURRENCIES", "store_credit:EUR,points:PTS"),
    ])
    .with_events(|events, _config| {
        events.listen(async |event: Event<CreditsModified>| {
            record(json!({ "event": "CreditsModified", "creditable": event.creditable, "credit": event.credit.id, "balance": event.balance }));
        });
        events.listen(async |event: Event<CreditsHeld>| {
            record(json!({ "event": "CreditsHeld", "creditable": event.creditable, "hold": event.hold.id, "available": event.available }));
        });
        events.listen(async |event: Event<CreditHoldCaptured>| {
            record(json!({ "event": "CreditHoldCaptured", "creditable": event.creditable, "hold": event.hold.id, "credit": event.credit.id, "released": event.released }));
        });
        events.listen(async |event: Event<CreditHoldReleased>| {
            record(json!({ "event": "CreditHoldReleased", "hold": event.hold.id }));
        });
        events.listen(async |event: Event<CreditHoldExpired>| {
            record(json!({ "event": "CreditHoldExpired", "hold": event.hold.id }));
        });
    })
    .create()
}

static EVENTS: Mutex<Vec<Value>> = Mutex::new(Vec::new());

fn record(event: Value) {
    if let Ok(mut events) = EVENTS.lock() {
        events.push(event);
    }
}

#[laravel::test(app = common::create)]
async fn the_schema_matches_the_php_fixture(app: Application) -> laravel::Result<()> {
    let _ = &app;
    if !common::is_sqlite() {
        return Ok(());
    }
    testing_for_rust_laravel::schema::assert_matches_golden(DIR, "contract/schema.sqlite.json", TABLES).await
}

#[laravel::test(app = common::create)]
async fn the_ledger_math_matches_the_php_fixture(app: Application) -> laravel::Result<()> {
    let _ = &app;
    locale::set("en");
    let golden = goldens::json(DIR, "contract/ledger.json");
    let api = credits().await?;

    let mut format = Vec::new();
    for case in golden["format"].as_array().into_iter().flatten() {
        let amount = case["amount"].as_i64().unwrap_or_default();
        let scale = case["scale"].as_i64();
        let rounding = case["rounding"]
            .as_str()
            .map(RoundingMode::from_str)
            .transpose()
            .map_err(|error| laravel::Error::msg(error.to_string()))?;
        let stored = case["stored_scale"]
            .as_u64()
            .map(|stored| u32::try_from(stored).unwrap_or_default());
        format.push(json!({
            "amount": amount,
            "scale": scale,
            "rounding": case["rounding"],
            "stored_scale": stored,
            "formatted": api.format(amount, scale, rounding, stored)?,
        }));
    }

    let mut periods = Vec::new();
    for case in golden["periods"].as_array().into_iter().flatten() {
        let text = case["at"].as_str().unwrap_or_default();
        let at: Timestamp = text
            .parse::<Timestamp>()
            .map_err(|error| laravel::Error::msg(error.to_string()))?;
        let at: ZonedDateTime = at
            .in_tz("UTC")
            .map_err(|error| laravel::Error::msg(error.to_string()))?;
        let keys: serde_json::Map<String, Value> = ResetPeriod::ALL
            .iter()
            .map(|period| (period.as_str().to_owned(), json!(period.key(&at))))
            .collect();
        periods.push(json!({ "at": text, "keys": keys }));
    }

    let mut keys = Vec::new();
    for case in golden["period_keys"].as_array().into_iter().flatten() {
        let key = case["key"].as_str().unwrap_or_default();
        keys.push(json!({ "key": key, "outcome": outcome(period_key(&Period::Key(key.to_owned()), &laravel::now())) }));
    }

    let bounds = json!({
        "balance_after": outcome(ledger::balance_after(i64::MAX, 1, "default").map_err(CreditsError::from)),
        "balance_after_low": outcome(ledger::balance_after(i64::MIN, -1, "promo").map_err(CreditsError::from)),
        "balance_after_fits": outcome(ledger::balance_after(i64::MAX, -1, "default").map_err(CreditsError::from)),
        "available": outcome(ledger::available(i64::MIN, 1, "default").map_err(CreditsError::from)),
        "delta": outcome(ledger::delta(i64::MAX, -1, "default").map_err(CreditsError::from)),
        "delta_low": outcome(ledger::delta(i64::MIN, 1, "promo").map_err(CreditsError::from)),
        "balance_refused": ledger::balance_overflow("default", None).to_string(),
        "balance": outcome(ledger::balance(9_223_372_036_854_775_808, "default").map_err(CreditsError::from)),
        "balance_negative": outcome(ledger::balance(-9_223_372_036_854_775_809, "promo").map_err(CreditsError::from)),
        "total_refused": ledger::total_overflow(None, None).to_string(),
        "total": outcome(ledger::total(18_446_744_073_709_551_614, None).map_err(CreditsError::from)),
        "total_buckets": outcome(ledger::total(18_446_744_073_709_551_614, Some(&["default".to_owned(), "promo".to_owned()])).map_err(CreditsError::from)),
        "total_buckets_refused": ledger::total_overflow(Some(&["default".to_owned(), "promo".to_owned()]), None).to_string(),
    });

    let ada = ModelRef::new("user", 1);
    let acme = ModelRef::new("budget", 1);
    let refusal =
        |creditable: &ModelRef, requested: i64, available: i64, minimum: i64, by: Option<&ModelRef>, ceiling: bool| {
            CreditsError::InsufficientCredits {
                creditable: creditable.clone(),
                requested,
                available,
                minimum,
                requested_by: by.cloned(),
                ceiling,
            }
            .to_string()
        };
    let insufficient = json!({
        "plain": refusal(&ada, -150, 100, 0, None, false),
        "above_minimum": refusal(&ada, -150, 100, 20, None, false),
        "negative_minimum": refusal(&ada, -150, 100, -50, None, false),
        "within_parent": refusal(&acme, -150, 100, 20, Some(&ada), false),
        "ceiling": refusal(&acme, -150, 100, 0, Some(&ada), true),
        "ceiling_self": refusal(&ada, -150, 100, 0, Some(&ada), true),
        "not_parent": refusal(&ada, -150, 100, 0, Some(&ada), false),
        "min_int": refusal(&ada, i64::MIN, i64::MIN, i64::MAX, None, false),
    });

    goldens::assert_json_matches(
        DIR,
        "contract/ledger.json",
        &json!({ "format": format, "periods": periods, "period_keys": keys, "bounds": bounds, "insufficient": insufficient }),
    );
    Ok(())
}

#[derive(FromRow)]
struct ResetRow {
    creditable_type: String,
    creditable_id: i64,
    bucket: String,
    period: String,
    reset_to: i64,
    credit_id: Option<i64>,
}

#[derive(FromRow)]
struct LockRow {
    creditable_type: String,
    creditable_id: i64,
    version: i64,
}

#[laravel::test(app = create_contract)]
#[allow(clippy::too_many_lines, reason = "the PHP scenario, step by step")]
async fn the_wire_matches_the_php_fixture(app: Application) -> laravel::Result<()> {
    if !common::is_sqlite() {
        return Ok(());
    }
    locale::set("en");
    let start: Timestamp = "2026-11-09T10:00:00Z"
        .parse::<Timestamp>()
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    app.travel_to(start);
    if let Ok(mut events) = EVENTS.lock() {
        events.clear();
    }

    let api = credits().await?;
    let ada_user = user("Ada").await?;
    let lin_user = user("Lin").await?;
    let (ada, lin) = (owner(&ada_user), owner(&lin_user));
    let now = || laravel::now().timestamp();
    let mut steps: Vec<Value> = Vec::new();
    let mut step = |name: &str, result: Value| {
        let mut entry = json!({ "step": name });
        if let (Some(entry), Some(result)) = (entry.as_object_mut(), result.as_object()) {
            entry.extend(result.clone());
        }
        steps.push(entry);
    };

    // Plain buckets.
    step(
        "grant",
        outcome(
            credits_for(ada.clone())
                .add(100, Some("Welcome"), Some(json!({ "source": "signup" })))
                .await
                .map(|c| c.id),
        ),
    );
    step(
        "grant promo",
        outcome(
            credits_for(ada.clone())
                .bucket("promo")
                .add(50, None, None)
                .await
                .map(|c| c.id),
        ),
    );
    step(
        "deduct",
        outcome(
            credits_for(ada.clone())
                .deduct(30, Some("Report"), None)
                .await
                .map(|c| c.id),
        ),
    );
    step(
        "deduct too much",
        outcome(credits_for(ada.clone()).deduct(1000, None, None).await.map(|c| c.id)),
    );
    step(
        "deduct negative",
        outcome(credits_for(ada.clone()).deduct(-5, None, None).await.map(|c| c.id)),
    );
    step(
        "add negative",
        outcome(credits_for(ada.clone()).add(-5, None, None).await.map(|c| c.id)),
    );
    step(
        "modify zero",
        outcome(credits_for(ada.clone()).modify(0, None, None).await.map(|c| c.id)),
    );
    step(
        "overdraft",
        outcome(
            credits_for(lin.clone())
                .allow_overdraft(true)
                .deduct(25, None, None)
                .await
                .map(|c| c.id),
        ),
    );
    step(
        "set to",
        outcome(credits_for(ada.clone()).set_to(200, Some("Top up"), None).await.map(id)),
    );
    step(
        "set to again",
        outcome(credits_for(ada.clone()).set_to(200, None, None).await.map(id)),
    );
    step("balance", outcome(api.balance(&ada, None, None).await));
    step("balance promo", outcome(api.balance(&ada, Some("promo"), None).await));
    step("total", outcome(api.total(&ada, None, None).await));
    let of = ["promo".to_owned(), "promo".to_owned(), "missing".to_owned()];
    step("total of", outcome(api.total(&ada, Some(&of), None).await));
    step("total of none", outcome(api.total(&ada, Some(&[]), None).await));
    step("lin balance", outcome(lin_user.credits_balance(None, None).await));
    step(
        "has",
        outcome(
            async {
                Ok(vec![
                    ada_user.has_credits(200, None, None).await?,
                    ada_user.has_credits(201, None, None).await?,
                ])
            }
            .await,
        ),
    );
    step(
        "display",
        outcome(ada_user.display_credits_balance(None, Some(2), None, None).await),
    );

    // Holds.
    let mut hold = credits_for(ada.clone())
        .hold(
            40,
            Some(now() + 1.hours()),
            Some("Order 7"),
            Some(json!({ "order": 7 })),
        )
        .await?;
    step("hold", json!({ "ok": hold.id }));
    step(
        "held",
        outcome(
            async {
                Ok(json!([
                    api.held(&ada, None).await?,
                    api.available(&ada, None).await?,
                    ada_user.has_available_credits(160, None).await?,
                    ada_user.has_available_credits(161, None).await?,
                ]))
            }
            .await,
        ),
    );
    step(
        "deduct over available",
        outcome(credits_for(ada.clone()).deduct(161, None, None).await.map(|c| c.id)),
    );
    step(
        "hold too much",
        outcome(credits_for(ada.clone()).hold(161, None, None, None).await.map(|h| h.id)),
    );
    step(
        "hold zero",
        outcome(credits_for(ada.clone()).hold(0, None, None, None).await.map(|h| h.id)),
    );
    step(
        "hold in the past",
        outcome(
            credits_for(ada.clone())
                .hold(1, Some(now() - 1.minutes()), None, None)
                .await
                .map(|h| h.id),
        ),
    );
    step(
        "capture foreign",
        outcome(
            credits_for(lin.clone())
                .capture(&mut hold, None, None, None)
                .await
                .map(|c| c.id),
        ),
    );
    step(
        "capture too much",
        outcome(api.capture(&mut hold, CaptureHold::amount(41)).await.map(|c| c.id)),
    );
    step(
        "capture",
        outcome(
            api.capture(&mut hold, CaptureHold::amount(25).description("Order 7 shipped"))
                .await
                .map(|c| c.id),
        ),
    );
    step(
        "capture again",
        outcome(api.capture(&mut hold, CaptureHold::all()).await.map(|c| c.id)),
    );
    step(
        "release captured",
        outcome(api.release(&mut hold).await.map(|()| hold.id)),
    );
    let mut second = credits_for(ada.clone())
        .bucket("promo")
        .hold(10, None, None, None)
        .await?;
    step("hold second", json!({ "ok": second.id }));
    step(
        "release",
        outcome(credits_for(ada.clone()).release(&mut second).await.map(|()| second.id)),
    );
    step(
        "hold expiring",
        outcome(
            credits_for(ada.clone())
                .hold(5, Some(now() + 1.minutes()), None, None)
                .await
                .map(|h| h.id),
        ),
    );
    step(
        "hold overdrawn",
        outcome(
            credits_for(lin.clone())
                .allow_overdraft(true)
                .hold(15, None, None, None)
                .await
                .map(|h| h.id),
        ),
    );
    let mut overdrawn = latest_hold(None).await?;
    step(
        "capture over hold",
        outcome(
            api.capture(&mut overdrawn, CaptureHold::amount(20).allow_overdraft(true))
                .await
                .map(|c| c.id),
        ),
    );
    app.travel_to(start + 2.minutes());
    step("expire holds", outcome(api.expire_holds(None).await));
    step("expire holds again", outcome(api.expire_holds(None).await));

    // Periodic resets.
    let reset = |result: Result<credits_for_rust_laravel::CreditResetResult>| {
        outcome(result.map(
            |result| json!({ "reset": result.reset, "period": result.period, "credit": result.credit.map(|c| c.id) }),
        ))
    };
    step(
        "reset",
        reset(
            credits_for(ada.clone())
                .reset(ResetPeriod::Monthly, 500, None, None)
                .await,
        ),
    );
    step(
        "reset again",
        reset(
            credits_for(ada.clone())
                .reset(ResetPeriod::Monthly, 900, None, None)
                .await,
        ),
    );
    step(
        "reset key",
        reset(
            credits_for(ada.clone())
                .bucket("promo")
                .reset("promo-week", 0, Some("Promo over"), None)
                .await,
        ),
    );
    step(
        "reset bad key",
        reset(credits_for(ada.clone()).reset("  ", 0, None, None).await),
    );

    // Money buckets.
    let money = |minor: i64, code: &str| Money::of_minor(minor, code);
    step(
        "money add",
        outcome(
            ada_user
                .modify_credits_money(money(1050, "EUR")?, Some("Refund"), false, Some("store_credit"))
                .await
                .map(|c| c.id),
        ),
    );
    step(
        "money mismatch",
        outcome(
            ada_user
                .modify_credits_money(money(100, "USD")?, None, false, Some("store_credit"))
                .await
                .map(|c| c.id),
        ),
    );
    step(
        "money plain bucket",
        outcome(
            ada_user
                .modify_credits_money(money(100, "EUR")?, None, false, None)
                .await
                .map(|c| c.id),
        ),
    );
    step(
        "money points",
        outcome(
            credits_for(ada.clone())
                .bucket("points")
                .add_money(&money(7, "PTS")?, None, None)
                .await
                .map(|c| c.id),
        ),
    );
    step(
        "money balance",
        outcome(
            ada_user
                .credits_balance_money(Some("store_credit"), None)
                .await
                .map(|m| m.minor()),
        ),
    );
    step(
        "money display",
        outcome(
            async {
                Ok(json!([
                    ada_user
                        .display_credits_balance(Some("store_credit"), None, None, None)
                        .await?,
                    ada_user
                        .display_credits_balance(Some("store_credit"), Some(0), None, None)
                        .await?,
                    ada_user
                        .display_credits_balance(Some("points"), Some(2), None, None)
                        .await?,
                ]))
            }
            .await,
        ),
    );
    step(
        "money format en",
        outcome(ada_user.format_credits_balance(Some("store_credit"), Some("en")).await),
    );
    step(
        "money format sk",
        outcome(ada_user.format_credits_balance(Some("store_credit"), Some("sk")).await),
    );
    step(
        "currency",
        outcome(
            async {
                #[allow(clippy::result_large_err, reason = "the package error")]
                let code = |bucket: Option<&str>| {
                    api.currency(bucket)
                        .map(|currency| currency.map(|currency| currency.code().to_owned()))
                };
                Ok(json!([code(Some("store_credit"))?, code(Some("points"))?, code(None)?]))
            }
            .await,
        ),
    );

    // Nested budgets.
    let company = budget(None, "Acme", 1000).await?;
    let team = budget(Some(&company), "Research", 300).await?;
    let person = budget(Some(&team), "Ada", 100).await?;
    let agent = budget(None, "Agent", 10).await?;
    let (company, team, person, agent) = (owner(&company), owner(&team), owner(&person), owner(&agent));

    step(
        "chain debit",
        outcome(
            credits_for(person.clone())
                .deduct(50, Some("Lunch"), None)
                .await
                .map(|c| c.id),
        ),
    );
    step(
        "within",
        outcome(api.available_within(&person, None, &[]).await.map(within)),
    );
    step(
        "blocked by self",
        outcome(credits_for(person.clone()).deduct(60, None, None).await.map(|c| c.id)),
    );
    step(
        "grant person",
        outcome(credits_for(person.clone()).add(1000, None, None).await.map(|c| c.id)),
    );
    step(
        "blocked by team",
        outcome(credits_for(person.clone()).deduct(400, None, None).await.map(|c| c.id)),
    );
    step(
        "within after grant",
        outcome(api.available_within(&person, None, &[]).await.map(within)),
    );
    step(
        "chain hold",
        outcome(
            credits_for(person.clone())
                .hold(20, None, Some("Taxi"), None)
                .await
                .map(|h| h.id),
        ),
    );
    let mut origin = latest_hold(Some(false)).await?;
    let mut linked = latest_hold(Some(true)).await?;
    step(
        "capture linked",
        outcome(api.capture(&mut linked, CaptureHold::all()).await.map(|c| c.id)),
    );
    step(
        "chain capture",
        outcome(api.capture(&mut origin, CaptureHold::amount(15)).await.map(|c| c.id)),
    );
    let ceiling = || credits_for(person.clone()).also_within([agent.clone()]);
    step(
        "ceiling blocks",
        outcome(ceiling().deduct(20, None, None).await.map(|c| c.id)),
    );
    step(
        "within ceiling",
        outcome(
            api.available_within(&person, None, std::slice::from_ref(&agent))
                .await
                .map(within),
        ),
    );
    step(
        "ceiling debit",
        outcome(ceiling().deduct(5, None, None).await.map(|c| c.id)),
    );
    step(
        "chain set lower",
        outcome(credits_for(person.clone()).set_to(900, None, None).await.map(id)),
    );
    step(
        "chain reset",
        reset(credits_for(team.clone()).reset("2026-Q4", 50, None, None).await),
    );
    let mut levels = Vec::new();
    for level in [&company, &team, &person, &agent] {
        levels.push(json!([
            api.balance(level, None, None).await?,
            api.held(level, None).await?
        ]));
    }
    step("levels", json!({ "ok": levels }));

    let credits_rows: Vec<Value> = Credit::query()
        .order_by(Credit::id)
        .get()
        .await?
        .into_iter()
        .map(|credit| {
            json!({
                "id": credit.id,
                "creditable": credit.creditable(),
                "bucket": credit.bucket,
                "amount": credit.amount,
                "description": credit.description,
                "meta": credit.meta,
                "created_at": instant(credit.created_at),
            })
        })
        .collect();
    let holds: Vec<Value> = CreditHold::query()
        .order_by(CreditHold::id)
        .get()
        .await?
        .into_iter()
        .map(|hold| {
            json!({
                "id": hold.id,
                "creditable": hold.creditable(),
                "bucket": hold.bucket,
                "amount": hold.amount,
                "status": hold.status.as_str(),
                "captured_amount": hold.captured_amount,
                "credit_id": hold.credit_id,
                "description": hold.description,
                "meta": hold.meta,
                "expires_at": instant(hold.expires_at),
                "resolved_at": instant(hold.resolved_at),
                "origin_hold_id": hold.origin_hold_id,
                "chain_depth": hold.chain_depth,
            })
        })
        .collect();
    let resets: Vec<ResetRow> = db::table("credit_resets")
        .order_by("creditable_type")
        .order_by("creditable_id")
        .order_by("bucket")
        .order_by("period")
        .get()
        .await?;
    let resets: Vec<Value> = resets
        .into_iter()
        .map(|row| {
            json!({
                "creditable": ModelRef::new(row.creditable_type, row.creditable_id),
                "bucket": row.bucket,
                "period": row.period,
                "reset_to": row.reset_to,
                "credit_id": row.credit_id,
            })
        })
        .collect();
    let locks: Vec<LockRow> = db::table("credit_locks")
        .order_by("creditable_type")
        .order_by("creditable_id")
        .get()
        .await?;
    let locks: Vec<Value> = locks
        .into_iter()
        .map(|row| json!({ "creditable": ModelRef::new(row.creditable_type, row.creditable_id), "version": row.version }))
        .collect();
    let events = EVENTS.lock().map_or_else(|_| Vec::new(), |events| events.clone());

    let actual = json!({ "steps": steps, "credits": credits_rows, "holds": holds, "resets": resets, "locks": locks, "events": events });
    goldens::assert_json_matches(DIR, "contract/wire.json", &actual);
    Ok(())
}

/// The latest hold: any, an origin (`Some(false)`) or a linked level (`Some(true)`).
async fn latest_hold(linked: Option<bool>) -> laravel::Result<CreditHold> {
    let mut query = CreditHold::query().order_by(CreditHold::id.desc());
    query = match linked {
        Some(true) => query.filter(CreditHold::origin_hold_id.is_not_null()),
        Some(false) => query.filter(CreditHold::origin_hold_id.is_null()),
        None => query,
    };
    query.first().await?.ok_or_else(|| laravel::Error::msg("no hold"))
}
