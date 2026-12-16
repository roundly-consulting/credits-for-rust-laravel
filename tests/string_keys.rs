//! The key-type builds: owners keyed by UUID or ULID (`CREDITS_KEY_TYPE`, the `uuid-keys` /
//! `ulid-keys` feature) and ledger rows and holds keyed by UUID or ULID
//! (`CREDITS_PRIMARY_KEY_TYPE`, the `uuid-ids` / `ulid-ids` feature), each on its own or both:
//! `cargo test --features sqlite,uuid-keys,uuid-ids --test string_keys`. The PHP twin's
//! `credits.key_type` and `credits.primary_key_type`.

#![cfg(any(
    feature = "uuid-keys",
    feature = "ulid-keys",
    feature = "uuid-ids",
    feature = "ulid-ids"
))]

use std::sync::Arc;

use credits_for_rust_laravel::{
    Credit, CreditHold, CreditHoldStatus, CreditId, CreditsApi, CreditsError, CreditsFake, CreditsServiceProvider,
    HasCreditParent, HasCredits, HostKey, ModelRef, RefKey, credits, credits_for, host_key_type, primary_key_type,
};
use laravel::db::{self, col};
use laravel::model::{create, model};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use money_for_rust_laravel::MoneyServiceProvider;

laravel::db::migrations!(fn string_migrations = "tests/string_migrations");

/// A credit owner keyed by this build's owner key type.
#[model(table = "members", morph = "member")]
pub struct Member {
    /// The key.
    pub id: HostKey,
    /// The name.
    #[default]
    pub name: String,
    /// When it was created.
    pub created_at: Option<Timestamp>,
    /// When it last changed.
    pub updated_at: Option<Timestamp>,
}

impl HasCredits for Member {}

/// A budget nested in another by `parent_id`.
#[model(table = "teams", morph = "team")]
pub struct Team {
    /// The key.
    pub id: HostKey,
    /// The parent budget.
    pub parent_id: Option<HostKey>,
    /// The name.
    #[default]
    pub name: String,
    /// When it was created.
    pub created_at: Option<Timestamp>,
    /// When it last changed.
    pub updated_at: Option<Timestamp>,
}

impl HasCredits for Team {}

impl HasCreditParent for Team {
    fn credit_parent(&self) -> impl Future<Output = laravel::Result<Option<ModelRef>>> + Send {
        std::future::ready(Ok(self.parent_id.map(|id| ModelRef::new("team", id))))
    }
}

#[derive(Debug, db::FromRow)]
struct Marker {
    credit_id: Option<CreditId>,
}

fn configure(key_type: &str, primary_key_type: &str) -> laravel::foundation::ApplicationBuilder {
    let connection = std::env::var("DB_CONNECTION").unwrap_or_else(|_| "sqlite".to_owned());
    let url = std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_owned());
    testing_for_rust_laravel::app::configure(
        env!("CARGO_MANIFEST_DIR"),
        CreditsServiceProvider::new().parents_of::<Team>(),
    )
    .with_providers(|providers| {
        providers.add(MoneyServiceProvider);
    })
    .with_envs([
        ("DB_CONNECTION".to_owned(), connection),
        ("DATABASE_URL".to_owned(), url),
        ("CREDITS_KEY_TYPE".to_owned(), key_type.to_owned()),
        ("CREDITS_PRIMARY_KEY_TYPE".to_owned(), primary_key_type.to_owned()),
        ("CREDITS_HOLDS".to_owned(), "true".to_owned()),
        ("CREDITS_PARENTS".to_owned(), "true".to_owned()),
    ])
    .with_migrations(string_migrations())
    .refresh_database()
}

fn keyed() -> Application {
    configure(host_key_type(), primary_key_type()).create()
}

async fn member(name: &str) -> laravel::Result<Member> {
    create!(Member { name: name }).await
}

async fn team(parent: Option<&Team>, name: &str) -> laravel::Result<Team> {
    create!(Team {
        name: name,
        parent_id: parent.map(|parent| parent.id),
    })
    .await
}

/// `id` spelled the way this build stores the package's own keys.
fn assert_stored_id(id: CreditId) {
    let text = id.to_string();
    match primary_key_type() {
        "uuid" => assert_eq!((text.len(), text.to_lowercase()), (36, text.clone()), "{text}"),
        "ulid" => assert_eq!((text.len(), text.to_lowercase()), (26, text.clone()), "{text}"),
        _ => assert!(text.parse::<i64>().is_ok_and(|id| id > 0), "{text}"),
    }
}

#[laravel::test(app = keyed)]
async fn the_ledger_runs_on_the_build_key_types(app: Application) -> laravel::Result<()> {
    let ada = member("ada").await?;
    let who = ModelRef::of(&ada);
    assert_eq!(matches!(who.id, RefKey::String(_)), host_key_type() != "bigint");

    let grant = ada.modify_credits(100, None, false, None).await?;
    assert_stored_id(grant.id);
    assert_eq!(grant.creditable(), who);
    let debit = credits_for(who.clone()).deduct(30, Some("Lunch"), None).await?;
    assert_ne!(debit.id, grant.id);
    assert_eq!(ada.credits_balance(None, None).await?, 70);
    assert_eq!(ada.credit_rows()?.count().await?, 2);
    assert_eq!(Credit::find(grant.id).await?.map(|row| row.amount), Some(100));

    // A hold, captured: the ledger row it wrote is linked by the package's own key.
    let mut hold = ada.hold_credits(20, None, None, None).await?;
    assert_stored_id(hold.id);
    assert_eq!(hold.creditable(), who);
    let captured = credits_for(who.clone()).capture(&mut hold, None, None, None).await?;
    assert_eq!(hold.status, CreditHoldStatus::Captured);
    assert_eq!(hold.credit_id, Some(captured.id));
    let stored = CreditHold::find(hold.id).await?.map(|row| row.credit_id);
    assert_eq!(stored, Some(Some(captured.id)));
    assert_eq!(ada.credits_balance(None, None).await?, 50);

    // A reset links its marker to the delta row.
    let result = credits_for(who.clone())
        .bucket("promo")
        .reset("2026-Q4", 5, None, None)
        .await?;
    let delta = result.credit.map(|credit| credit.id);
    assert!(delta.is_some());
    let markers: Vec<Marker> = db::table("credit_resets").select(["credit_id"]).get().await?;
    assert_eq!(
        markers.into_iter().map(|row| row.credit_id).collect::<Vec<_>>(),
        vec![delta]
    );

    // The reset command finds every holder by its stored key.
    let lin = member("lin").await?;
    lin.modify_credits(9, None, false, Some("promo")).await?;
    app.command("credits:reset promo promo --to=1")
        .await
        .assert_successful()
        .assert_error_output_contains("Reset 2");
    assert_eq!(
        (
            ada.credits_balance(None, Some("promo")).await?,
            lin.credits_balance(None, Some("promo")).await?
        ),
        (1, 1)
    );
    Ok(())
}

#[laravel::test(app = keyed)]
async fn nested_budgets_link_their_holds_by_key(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let company = team(None, "Acme").await?;
    let research = team(Some(&company), "Research").await?;
    company.modify_credits(100, None, false, None).await?;
    research.modify_credits(500, None, false, None).await?;

    // The parent caps the child: the resolver found the parent by its stored key.
    let refused = research.modify_credits(-150, None, false, None).await;
    assert!(
        matches!(&refused, Err(CreditsError::InsufficientCredits { creditable, .. }) if *creditable == ModelRef::of(&company)),
        "{refused:?}"
    );

    let mut origin = research.hold_credits(40, None, None, None).await?;
    let linked: Vec<CreditHold> = CreditHold::query()
        .filter(CreditHold::origin_hold_id.eq(Some(origin.id)))
        .get()
        .await?;
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0].creditable(), ModelRef::of(&company));
    assert_eq!(company.held_credits(None).await?, 40);

    // A linked level is resolved only through its origin.
    let mut level = linked[0].clone();
    let error = credits().await?.release(&mut level).await.unwrap_err();
    assert!(
        matches!(error, CreditsError::LinkedHold { hold, origin: named } if hold == level.id && named == origin.id),
        "{error:?}"
    );
    credits_for(ModelRef::of(&research)).release(&mut origin).await?;
    assert_eq!(company.held_credits(None).await?, 0);
    Ok(())
}

#[laravel::test(app = keyed)]
async fn keys_this_build_does_not_store_are_refused(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = member("ada").await?;
    let id = ada.id.to_string();
    let others: Vec<ModelRef> = match host_key_type() {
        "uuid" => vec![
            ModelRef::new("member", 5_i64),
            ModelRef::new("member", id.to_uppercase()),
        ],
        "ulid" => vec![
            ModelRef::new("member", 5_i64),
            ModelRef::new("member", format!("{}{}", &id[..13], id[13..].to_uppercase())),
        ],
        _ => vec![
            ModelRef::new("member", format!("0{id}")),
            ModelRef::new("member", "abc"),
        ],
    };
    let described = match host_key_type() {
        "uuid" => "UUID",
        "ulid" => "ULID",
        _ => "integer",
    };
    for other in others {
        let error = credits_for(other.clone()).add(5, None, None).await.unwrap_err();
        assert!(matches!(error, CreditsError::UnsupportedKey(_)), "{error:?}");
        assert!(
            error.to_string().starts_with(&format!("Only {described} model keys")),
            "{error}"
        );
        assert!(credits_for(other.clone()).balance(None).await.is_err());
        assert!(Credit::of(&other).is_err());
    }
    assert_eq!(Credit::query().count().await?, 0);

    // The factory takes the build's keys; an owner it can't store keeps its placeholder.
    let made = Credit::factory()
        .for_owner(&ModelRef::of(&ada))
        .amount(7)
        .create()
        .await?;
    assert_eq!(made.creditable(), ModelRef::of(&ada));
    assert_stored_id(made.id);
    let placeholder = CreditHold::factory().amount(3).create().await?;
    assert_eq!(placeholder.creditable().kind, "user");
    assert_eq!(ada.credits_balance(None, None).await?, 7);
    Ok(())
}

#[laravel::test(app = keyed)]
async fn the_fake_keys_its_unsaved_rows_by_the_build_type(app: Application) -> laravel::Result<()> {
    let fake = Arc::new(CreditsFake::default());
    app.swap_as(fake.clone() as Arc<dyn CreditsApi>);
    let ada = member("ada").await?;
    let who = ModelRef::of(&ada);

    let grant = ada.modify_credits(100, None, false, None).await?;
    let second = ada.modify_credits(5, None, false, None).await?;
    assert_ne!(grant.id, second.id);
    assert!(Credit::find(grant.id).await?.is_none());
    let mut hold = ada.hold_credits(10, None, None, None).await?;
    assert_eq!(hold.creditable(), who);
    credits_for(who.clone()).capture(&mut hold, Some(4), None, None).await?;
    assert_eq!(hold.status, CreditHoldStatus::Captured);
    assert_eq!(ada.credits_balance(None, None).await?, 101);
    fake.assert_added(&who, Some(100), None);
    fake.assert_captured(&who, Some(4), None);
    assert_eq!(Credit::query().count().await?, 0);
    Ok(())
}

async fn boot_error(key_type: &str, primary: &str) -> String {
    configure(key_type, primary)
        .create()
        .boot()
        .await
        .err()
        .map_or_default(|error| error.to_string())
}

#[laravel::test]
async fn a_key_type_other_than_the_build_stores_stops_the_boot() {
    let other = |compiled: &str| if compiled == "bigint" { "uuid" } else { "bigint" };

    let error = boot_error(other(host_key_type()), primary_key_type()).await;
    assert!(error.contains("credits.key_type"), "{error}");
    assert!(error.contains(host_key_type()), "{error}");

    let error = boot_error(host_key_type(), other(primary_key_type())).await;
    assert!(error.contains("credits.primary_key_type"), "{error}");
    assert!(error.contains(primary_key_type()), "{error}");

    // Any case, and blank as bigint, as PHP reads them.
    let upper = boot_error(&host_key_type().to_uppercase(), &primary_key_type().to_uppercase()).await;
    assert_eq!(upper, "");
    let junk = boot_error("int", primary_key_type()).await;
    assert!(junk.contains("credits.key_type"), "{junk}");
}

#[laravel::test(app = keyed)]
async fn the_owner_columns_and_ids_follow_the_build(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = member("ada").await?;
    ada.modify_credits(3, None, false, None).await?;
    // The owner lock row is keyed by the owner's stored key.
    let locks: i64 = db::table("credit_locks")
        .filter(col("creditable_type").eq("member"))
        .filter(col("creditable_id").eq(ada.id))
        .count()
        .await?
        .try_into()
        .unwrap_or_default();
    assert_eq!(locks, 1);
    Ok(())
}

// The expiry sweep pages on the hold's own key, so UUID and ULID ids expire like integer ones.
#[laravel::test(app = keyed)]
async fn the_expiry_sweep_pages_on_the_build_ids(app: Application) -> laravel::Result<()> {
    let start = laravel::now().timestamp();
    app.travel_to(start);
    let ada = member("ada").await?;
    ada.modify_credits(100, None, false, None).await?;
    let past = start + laravel::time::ToSpan::minutes(5);
    for _ in 0..3 {
        ada.hold_credits(10, Some(past), None, None).await?;
    }
    let kept = ada.hold_credits(10, None, None, None).await?;
    assert_eq!(credits().await?.expire_holds(Some(past)).await?, 3);
    let held: Vec<CreditHold> = CreditHold::query()
        .filter(CreditHold::status.eq(CreditHoldStatus::Held))
        .get()
        .await?;
    assert_eq!(held.iter().map(|hold| hold.id).collect::<Vec<_>>(), vec![kept.id]);
    Ok(())
}

// Q28: ULID ids bind and store lower case, as PHP's `HasUlids` writes them, so the sweep's keyset
// walks the holds PHP wrote: the cursor moves past each lower-case id.
#[cfg(feature = "ulid-ids")]
#[laravel::test(app = keyed)]
async fn sweeping_lower_case_ulid_holds_walks_every_hold(app: Application) -> laravel::Result<()> {
    let start = laravel::now().timestamp();
    app.travel_to(start);
    let ada = member("ada").await?;
    ada.modify_credits(100, None, false, None).await?;
    let past = start + laravel::time::ToSpan::minutes(5);
    for _ in 0..3 {
        ada.hold_credits(10, Some(past), None, None).await?;
    }
    let ids: Vec<String> = db::table("credit_holds").select(["id"]).pluck("id").await?;
    assert!(ids.iter().all(|id| *id == id.to_lowercase()), "{ids:?}");
    let swept = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        credits().await?.expire_holds(Some(past)).await
    })
    .await;
    let Ok(swept) = swept else {
        panic!("it repeated a page forever");
    };
    assert_eq!(swept?, 3);
    Ok(())
}

// Q28: a ULID owner key is bound and stored lower case, as PHP's `HasUlids` writes it, so the PHP
// twin's ledger rows count on PostgreSQL and SQLite; an upper-case spelling is the same owner.
#[cfg(feature = "ulid-keys")]
#[laravel::test(app = keyed)]
async fn ulid_owner_keys_are_stored_lower_case_and_read_in_either_case(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let ada = member("ada").await?;
    let lower = ada.id.to_string();
    assert_eq!(lower, lower.to_lowercase());
    let upper = ModelRef::new("member", lower.to_uppercase());

    credits_for(upper.clone()).add(5, None, None).await?;

    let stored: Vec<String> = db::table("credits")
        .select(["creditable_id"])
        .pluck("creditable_id")
        .await?;
    assert_eq!(stored, vec![lower]);
    assert_eq!(credits_for(ModelRef::of(&ada)).balance(None).await?, 5);
    assert_eq!(credits_for(upper).balance(None).await?, 5);
    Ok(())
}
