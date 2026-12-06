//! Periodic resets: once per period and bucket, the default meta, and the commands.

// Integer owners and ids; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` /
// `uuid-ids` / `ulid-ids` builds.
#![cfg(not(any(
    feature = "uuid-keys",
    feature = "ulid-keys",
    feature = "uuid-ids",
    feature = "ulid-ids"
)))]

mod common;

use credits_for_rust_laravel::{CreditsServiceProvider, HasCredits, ResetCredits, ResetPeriod, credits, credits_for};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::json;

use common::{owner, user};

fn create_with_resolvers() -> Application {
    let provider = CreditsServiceProvider::new()
        .parents_of::<common::Budget>()
        // Every user, as a host's resolver would yield them (never assumed keys).
        .modifiable(|| async {
            Ok(common::User::query()
                .order_by(common::User::id)
                .get()
                .await?
                .iter()
                .map(ModelRef::of)
                .collect())
        });
    common::with_points(
        testing_for_rust_laravel::app::configure(common::DIR, provider)
            .with_providers(|providers| {
                providers.add(money_for_rust_laravel::MoneyServiceProvider);
            })
            .with_envs(common::database())
            .with_migrations(common::fixture_migrations())
            .refresh_database(),
    )
    .create()
}

#[laravel::test(app = common::create)]
async fn a_reset_runs_once_per_period(app: Application) -> laravel::Result<()> {
    let start: laravel::time::Timestamp = "2026-11-09T10:00:00Z"
        .parse()
        .map_err(|error: laravel::time::Error| laravel::Error::msg(error.to_string()))?;
    app.travel_to(start);
    let ada = user("Ada").await?;
    ada.modify_credits(40, None, false, None).await?;
    let first = ada.reset_credits(ResetPeriod::Monthly, 100, None).await?;
    assert!(first.reset && first.period == "2026-11");
    let credit = first.credit.expect("the delta row");
    assert_eq!(
        (credit.amount, credit.meta),
        (60, Some(json!({ "reset_period": "2026-11" })))
    );
    let again = ada.reset_credits(ResetPeriod::Monthly, 500, None).await?;
    assert!(!again.reset && again.credit.is_none());
    // A reset that matches writes no row but still claims the period.
    let daily = ada.reset_credits(ResetPeriod::Daily, 100, None).await?;
    assert!(daily.reset && daily.credit.is_none());
    // Another bucket has its own periods.
    assert!(ada.reset_credits(ResetPeriod::Monthly, 5, Some("promo")).await?.reset);
    app.travel_to(start + (31 * 24).hours());
    let next = credits()
        .await?
        .reset(
            &owner(&ada),
            ResetCredits::new(ResetPeriod::Monthly, 0)
                .description("Month")
                .meta(json!({ "m": 12 })),
        )
        .await?;
    assert!(next.reset && next.period == "2026-12");
    assert_eq!(next.credit.map(|credit| credit.meta), Some(Some(json!({ "m": 12 }))));
    assert_eq!(ada.credits_balance(None, None).await?, 0);
    Ok(())
}

#[laravel::test(app = common::create_holds)]
async fn a_reset_below_the_held_credits_is_guarded(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = owner(&user("Ada").await?);
    credits_for(ada.clone()).add(100, None, None).await?;
    credits_for(ada.clone()).hold(80, None, None, None).await?;
    assert!(
        credits_for(ada.clone())
            .reset("p1", 50, None, None)
            .await
            .is_err_and(|error| error.is_insufficient())
    );
    let forced = credits_for(ada.clone())
        .allow_overdraft(true)
        .reset("p1", 50, None, None)
        .await?;
    assert!(forced.reset);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_reset_command_resets_every_holder(app: Application) -> laravel::Result<()> {
    let start: laravel::time::Timestamp = "2026-11-09T10:00:00Z"
        .parse()
        .map_err(|error: laravel::time::Error| laravel::Error::msg(error.to_string()))?;
    app.travel_to(start);
    let (ada, lin) = (user("Ada").await?, user("Lin").await?);
    ada.modify_credits(10, None, false, Some("promo")).await?;
    lin.modify_credits(20, None, false, Some("promo")).await?;
    lin.modify_credits(20, None, false, None).await?;

    app.command("credits:reset promo promo --to=5 --description=Monthly")
        .await
        .assert_successful()
        .assert_error_output_contains("Reset 2, already reset in period [2026-11] 0.");
    assert_eq!(
        (
            ada.credits_balance(None, Some("promo")).await?,
            lin.credits_balance(None, Some("promo")).await?
        ),
        (5, 5)
    );
    app.command("credits:reset promo")
        .await
        .assert_successful()
        .assert_error_output_contains("Reset 0, already reset in period [2026-11] 2.");
    app.command("credits:reset promo --period=weekly --timezone=Pacific/Kiritimati")
        .await
        .assert_successful()
        .assert_error_output_contains("[2026-W46]");
    app.command("credits:reset default --key=2026-Q4 --to=-5")
        .await
        .assert_failed()
        .assert_error_output_contains("Refused 1 with insufficient credits.");
    app.command("credits:reset default --key=2026-Q4 --to=-5 --allow-overdraft")
        .await
        .assert_successful();
    assert_eq!(lin.credits_balance(None, None).await?, -5);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_reset_command_checks_its_options(app: Application) -> laravel::Result<()> {
    let _ = &app;
    app.command("credits:reset promo --period=hourly")
        .await
        .assert_failed()
        .assert_error_output_contains("The --period option must be one of: daily, weekly, monthly, yearly.");
    app.command("credits:reset promo --to=1.5")
        .await
        .assert_failed()
        .assert_error_output_contains("The --to option must be an integer.");
    app.command("credits:reset promo --timezone=Mars/Base")
        .await
        .assert_failed();
    let long = "k".repeat(65);
    app.command(&format!("credits:reset promo --key={long}"))
        .await
        .assert_failed()
        .assert_error_output_contains("A reset period key must be 1 to 64 characters");
    Ok(())
}

#[laravel::test(app = create_with_resolvers)]
async fn the_commands_use_the_registered_owners(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let (ada, lin) = (user("Ada").await?, user("Lin").await?);
    app.command("credits:modify --amount=50 --description=Bonus --bucket=promo")
        .await
        .assert_successful()
        .assert_error_output_contains("Modified credits on 2 entities.");
    assert_eq!(ada.credits_balance(None, Some("promo")).await?, 50);
    lin.modify_credits(-40, None, false, Some("promo")).await?;
    app.command("credits:modify --amount=-20 --bucket=promo")
        .await
        .assert_failed()
        .assert_error_output_contains("Modified credits on 1 entity.")
        .assert_error_output_contains("Refused 1 entity with insufficient credits.");
    app.command("credits:modify --amount=-20 --bucket=promo --allow-overdraft")
        .await
        .assert_successful();
    assert_eq!(lin.credits_balance(None, Some("promo")).await?, -10);
    app.command("credits:reset promo --resolvers --key=k --to=1")
        .await
        .assert_successful()
        .assert_error_output_contains("Reset 2, already reset in period [k] 0.");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_modify_command_checks_its_amount(app: Application) -> laravel::Result<()> {
    let _ = &app;
    app.command("credits:modify")
        .await
        .assert_failed()
        .assert_error_output_contains("The --amount option is required.");
    app.command("credits:modify --amount=abc")
        .await
        .assert_failed()
        .assert_error_output_contains("The --amount option must be an integer.");
    app.command("credits:modify --amount=0")
        .await
        .assert_failed()
        .assert_error_output_contains("The --amount option must not be 0.");
    app.command("credits:modify --amount=5")
        .await
        .assert_successful()
        .assert_error_output_contains("Modified credits on 0 entities.");
    Ok(())
}
