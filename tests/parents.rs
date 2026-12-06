//! Nested budgets: credit parents cap and carry a debit, holds land on every level, extra
//! ceilings, cycles and depth limits.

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

use credits_for_rust_laravel::{
    CaptureHold, CreditChange, CreditHold, CreditsError, CreditsServiceProvider, HoldCredits, ParentResolver, credits,
    credits_for,
};
use laravel::testing::prelude::*;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use common::{budget, owner};

fn create_shallow() -> Application {
    common::configure_with(&[
        ("CREDITS_HOLDS", "true"),
        ("CREDITS_PARENTS", "true"),
        ("CREDITS_PARENTS_MAX_DEPTH", "1"),
    ])
    .create()
}

/// Teams whose parent is the team with the next key: a chain that loops at 3 → 1.
fn looping() -> CreditsServiceProvider {
    let resolver: ParentResolver = Arc::new(|owner: ModelRef| {
        Box::pin(async move {
            let id = owner.id.to_string().parse::<i64>().unwrap_or_default();
            Ok(Some(ModelRef::new("team", if id >= 3 { 1 } else { id + 1 })))
        })
    });
    CreditsServiceProvider::new().parents_using("team", resolver)
}

fn create_looping() -> Application {
    common::with_points(
        testing_for_rust_laravel::app::configure(common::DIR, looping())
            .with_providers(|providers| {
                providers.add(money_for_rust_laravel::MoneyServiceProvider);
            })
            .with_envs(common::database())
            .with_envs([("CREDITS_PARENTS".to_owned(), "true".to_owned())])
            .with_migrations(common::fixture_migrations())
            .refresh_database(),
    )
    .create()
}

#[laravel::test(app = common::create_nested)]
async fn a_debit_is_capped_and_carried_by_every_ancestor(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let company = budget(None, "Acme", 100).await?;
    let team = budget(Some(&company), "Research", 500).await?;
    let person = owner(&budget(Some(&team), "Ada", 500).await?);
    let (company, team) = (owner(&company), owner(&team));

    let refused = credits_for(person.clone()).deduct(150, None, None).await;
    let Err(error) = refused else {
        panic!("the company caps it")
    };
    assert!(error.blocked_by_parent());
    assert_eq!(
        error.to_string(),
        format!(
            "Insufficient credits in the budget of [budget#{}]: tried to deduct 150 but only 100 are available there.",
            company.id
        )
    );
    credits_for(person.clone()).deduct(60, None, None).await?;
    let api = credits().await?;
    for (level, balance) in [(&company, 40), (&team, 440), (&person, 440)] {
        assert_eq!(api.balance(level, None, None).await?, balance);
    }
    let within = credits_for(person.clone()).available_within().await?;
    assert_eq!((within.available, within.levels), (40, 3));
    assert!(within.limited_by_parent(&person) && within.limited_by == company);
    // Grants stay with the owner.
    credits_for(person.clone()).add(10, None, None).await?;
    assert_eq!(api.balance(&company, None, None).await?, 40);
    Ok(())
}

#[laravel::test(app = common::create_nested)]
async fn holds_land_on_every_level_and_resolve_together(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let team = budget(None, "Team", 100).await?;
    let person = owner(&budget(Some(&team), "Ada", 100).await?);
    let team = owner(&team);
    let api = credits().await?;

    let mut hold = api.hold(&person, HoldCredits::new(30)).await?;
    assert_eq!((api.held(&team, None).await?, api.held(&person, None).await?), (30, 30));
    let mut linked = CreditHold::query()
        .filter(CreditHold::origin_hold_id.eq(Some(hold.id)))
        .first()
        .await?
        .expect("the team's level");
    assert!(linked.is_linked() && linked.chain_depth == 1);
    assert!(matches!(
        api.release(&mut linked).await,
        Err(CreditsError::LinkedHold { .. })
    ));
    api.release(&mut hold).await?;
    assert_eq!((api.held(&team, None).await?, api.held(&person, None).await?), (0, 0));

    let mut hold = api.hold(&person, HoldCredits::new(30)).await?;
    api.capture(&mut hold, CaptureHold::all()).await?;
    assert_eq!(
        (
            api.balance(&team, None, None).await?,
            api.balance(&person, None, None).await?
        ),
        (70, 70)
    );
    assert_eq!(api.held(&team, None).await?, 0);
    Ok(())
}

#[laravel::test(app = common::create_nested)]
async fn extra_ceilings_cap_and_carry_a_debit(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let person = owner(&budget(None, "Ada", 100).await?);
    let agent = owner(&budget(None, "Agent", 10).await?);
    let api = credits().await?;
    let refused = api
        .modify(&person, CreditChange::new(-20).also_within([agent.clone()]))
        .await;
    assert!(refused.is_err_and(|error| error.blocked_by_ceiling()));
    api.modify(&person, CreditChange::new(-5).also_within([agent.clone()]))
        .await?;
    assert_eq!(
        (
            api.balance(&person, None, None).await?,
            api.balance(&agent, None, None).await?
        ),
        (95, 5)
    );
    let within = api
        .available_within(&person, None, std::slice::from_ref(&agent))
        .await?;
    assert!(within.limited_by_ceiling && !within.limited_by_parent(&person));
    Ok(())
}

#[laravel::test(app = create_shallow)]
async fn a_chain_deeper_than_the_limit_is_refused(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let company = budget(None, "Acme", 0).await?;
    let team = budget(Some(&company), "Research", 0).await?;
    let person = owner(&budget(Some(&team), "Ada", 0).await?);
    let refused = credits_for(person).deduct(1, None, None).await;
    assert!(matches!(refused, Err(CreditsError::ParentTooDeep { max: 1, .. })));
    Ok(())
}

#[laravel::test(app = create_looping)]
async fn a_cycle_is_refused(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let refused = credits_for(ModelRef::new("team", 1)).deduct(1, None, None).await;
    let Err(error) = refused else {
        panic!("the cycle should be refused")
    };
    assert!(matches!(error, CreditsError::ParentCycle { .. }));
    assert_eq!(error.to_string(), "The credit parents of [team#1] form a cycle.");
    Ok(())
}

#[laravel::test(app = common::create_nested)]
async fn a_runtime_resolver_replaces_the_registered_ones(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let wallet = owner(&common::user("Wallet").await?);
    let person = owner(&budget(None, "Ada", 100).await?);
    credits_for(wallet.clone()).add(10, None, None).await?;
    let parent = wallet.clone();
    let api = credits().await?;
    api.resolve_parents_using(Some(Arc::new(move |owner: ModelRef| {
        let parent = parent.clone();
        Box::pin(async move { Ok((owner.kind == "budget").then_some(parent)) })
    })))
    .await;
    assert!(
        credits_for(person.clone())
            .deduct(20, None, None)
            .await
            .is_err_and(|error| error.blocked_by_parent())
    );
    api.resolve_parents_using(None).await;
    credits_for(person.clone()).deduct(20, None, None).await?;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn parents_are_ignored_while_disabled(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let team = budget(None, "Team", 0).await?;
    let person = owner(&budget(Some(&team), "Ada", 50).await?);
    credits_for(person.clone()).deduct(50, None, None).await?;
    assert_eq!(credits().await?.balance(&owner(&team), None, None).await?, 0);
    assert_eq!(credits_for(person).available_within().await?.levels, 1);
    Ok(())
}
