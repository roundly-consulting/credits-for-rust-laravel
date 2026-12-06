//! Concurrent writes never break the ledger: every balance-changing write first bumps the owner's
//! `credit_locks` row (and every level's, in one order), so racing debits, holds and nested-budget
//! debits serialise. A row lock on PostgreSQL and MySQL, the write lock on SQLite (whose busy
//! refusals are retried here, as a host would).

// Integer owners and ids; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` /
// `uuid-ids` / `ulid-ids` builds.
#![cfg(not(any(
    feature = "uuid-keys",
    feature = "ulid-keys",
    feature = "uuid-ids",
    feature = "ulid-ids"
)))]

mod common;

use std::future::Future;

use credits_for_rust_laravel::{CaptureHold, CreditHold, CreditsError, credits, credits_for};
use laravel::testing::prelude::*;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use common::{budget, owner, user};

/// A real database the tasks share (no per-test transaction): a file on SQLite, a database of
/// its own on PostgreSQL.
fn create_shared(name: &str) -> Application {
    let url = if common::is_sqlite() {
        let path = std::env::temp_dir().join(format!("credits-{name}-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        format!("sqlite://{}?mode=rwc&busy_timeout=5000", path.display())
    } else {
        let url = std::env::var("DATABASE_URL").unwrap_or_default();
        match url.rfind('/') {
            Some(slash) => format!("{}/credits_{name}", &url[..slash]),
            None => url,
        }
    };
    let connection = std::env::var("DB_CONNECTION").unwrap_or_else(|_| "sqlite".to_owned());
    common::with_points(
        common::bare(&[
            ("DB_CONNECTION", connection.as_str()),
            ("DATABASE_URL", url.as_str()),
            ("CREDITS_HOLDS", "true"),
            ("CREDITS_PARENTS", "true"),
        ])
        .with_migrations(common::fixture_migrations()),
    )
    .create()
}

fn create_debits() -> Application {
    create_shared("debits")
}

fn create_holds() -> Application {
    create_shared("holds")
}

fn create_nested() -> Application {
    create_shared("nested")
}

fn create_captures() -> Application {
    create_shared("captures")
}

/// One write, retried while the database is too busy to take it (SQLite's busy refusal).
#[allow(clippy::result_large_err, reason = "the package's error, as the API returns it")]
async fn retried<T, F, Fut>(write: F) -> Result<T, CreditsError>
where
    F: Fn() -> Fut,
    Fut: Future<Output = Result<T, CreditsError>>,
{
    let mut attempts = 0;
    loop {
        attempts += 1;
        match write().await {
            Err(CreditsError::Framework(_)) if attempts < 100 => tokio::task::yield_now().await,
            outcome => return outcome,
        }
    }
}

/// Spawns `count` racers and counts (succeeded, refused for insufficient credits).
async fn race<F, Fut>(count: usize, racer: F) -> laravel::Result<(usize, usize)>
where
    F: Fn(usize) -> Fut,
    Fut: Future<Output = Result<(), CreditsError>> + Send + 'static,
{
    let tasks: Vec<_> = (0..count).map(|round| laravel::task::spawn(racer(round))).collect();
    let (mut done, mut refused) = (0, 0);
    for task in tasks {
        match task.await? {
            Ok(()) => done += 1,
            Err(error) if error.is_insufficient() => refused += 1,
            Err(error) => return Err(error.into()),
        }
    }
    Ok((done, refused))
}

#[laravel::test(app = create_debits)]
async fn concurrent_debits_never_overdraw_or_double_spend(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let ada = owner(&user("Ada").await?);
    credits_for(ada.clone()).add(100, None, None).await?;

    let racer = ada.clone();
    let (done, refused) = race(16, move |_| {
        let ada = racer.clone();
        async move {
            retried(|| {
                let scope = credits_for(ada.clone());
                async move { scope.deduct(15, None, None).await }
            })
            .await
            .map(|_| ())
        }
    })
    .await?;

    // 100 covers six debits of 15; every other one is refused, and nothing goes negative.
    assert_eq!((done, refused), (6, 10));
    assert_eq!(credits().await?.balance(&ada, None, None).await?, 10);
    Ok(())
}

#[laravel::test(app = create_holds)]
async fn concurrent_holds_and_debits_never_spend_reserved_credits(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let ada = owner(&user("Ada").await?);
    credits_for(ada.clone()).add(100, None, None).await?;

    let racer = ada.clone();
    let (done, refused) = race(20, move |round| {
        let ada = racer.clone();
        async move {
            if round % 2 == 0 {
                retried(|| {
                    let scope = credits_for(ada.clone());
                    async move { scope.hold(10, None, None, None).await }
                })
                .await
                .map(|_| ())
            } else {
                retried(|| {
                    let scope = credits_for(ada.clone());
                    async move { scope.deduct(10, None, None).await }
                })
                .await
                .map(|_| ())
            }
        }
    })
    .await?;

    assert_eq!((done, refused), (10, 10));
    let api = credits().await?;
    let (balance, held) = (api.balance(&ada, None, None).await?, api.held(&ada, None).await?);
    assert_eq!(balance - held, 0);
    assert_eq!(api.available(&ada, None).await?, 0);
    assert_eq!(
        held,
        10 * i64::try_from(CreditHold::query().count().await?).unwrap_or_default()
    );
    Ok(())
}

#[laravel::test(app = create_nested)]
async fn concurrent_debits_across_a_budget_tree_respect_every_level(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    // The team holds 100 for two people with 100 each: together they can spend 100, not 200.
    let team = budget(None, "Team", 100).await?;
    let ada = owner(&budget(Some(&team), "Ada", 100).await?);
    let lin = owner(&budget(Some(&team), "Lin", 100).await?);
    let team = owner(&team);

    let people = [ada.clone(), lin.clone()];
    let (done, refused) = race(20, move |round| {
        let person: ModelRef = people[round % 2].clone();
        async move {
            retried(|| {
                let scope = credits_for(person.clone());
                async move { scope.deduct(10, None, None).await }
            })
            .await
            .map(|_| ())
        }
    })
    .await?;

    assert_eq!((done, refused), (10, 10));
    let api = credits().await?;
    assert_eq!(api.balance(&team, None, None).await?, 0);
    let spent = 200 - api.balance(&ada, None, None).await? - api.balance(&lin, None, None).await?;
    assert_eq!(spent, 100);
    Ok(())
}

#[laravel::test(app = create_captures)]
async fn concurrent_captures_of_one_hold_capture_once(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let ada = owner(&user("Ada").await?);
    credits_for(ada.clone()).add(100, None, None).await?;
    let hold = credits_for(ada.clone()).hold(40, None, None, None).await?;

    let tasks: Vec<_> = (0..8)
        .map(|_| {
            let hold = hold.clone();
            laravel::task::spawn(async move {
                retried(|| {
                    let mut hold = hold.clone();
                    async move {
                        credits()
                            .await?
                            .capture(&mut hold, CaptureHold::default())
                            .await
                            .map(|_| ())
                    }
                })
                .await
            })
        })
        .collect();
    let (mut captured, mut refused) = (0, 0);
    for task in tasks {
        match task.await? {
            Ok(()) => captured += 1,
            Err(CreditsError::HoldNotActive { .. }) => refused += 1,
            Err(error) => return Err(error.into()),
        }
    }

    assert_eq!((captured, refused), (1, 7));
    assert_eq!(credits().await?.balance(&ada, None, None).await?, 60);
    assert_eq!(credits().await?.held(&ada, None).await?, 0);
    Ok(())
}
