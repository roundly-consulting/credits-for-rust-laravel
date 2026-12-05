//! The host fixtures (a `User`, and a `Budget` nested in another by `parent_id`, under the morph
//! names the PHP contract scenario maps) and the test application.

#![allow(dead_code)]

use credits_for_rust_laravel::{CreditsServiceProvider, HasCreditParent, HasCredits, credits_for};
use laravel::foundation::ApplicationBuilder;
use laravel::model::{create, model};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use money_for_rust_laravel::{Currency, CurrencyRegistry, MoneyServiceProvider};
use package_toolkit_for_rust_laravel::reference::ModelRef;

laravel::db::migrations!(pub fn fixture_migrations = "tests/migrations");

pub const DIR: &str = env!("CARGO_MANIFEST_DIR");

#[model(table = "users", morph = "user")]
pub struct User {
    pub id: i64,
    #[default]
    pub name: String,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl HasCredits for User {}

#[model(table = "budgets", morph = "budget")]
pub struct Budget {
    pub id: i64,
    #[default]
    pub name: String,
    pub parent_id: Option<i64>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl HasCredits for Budget {}

impl HasCreditParent for Budget {
    fn credit_parent(&self) -> impl Future<Output = laravel::Result<Option<ModelRef>>> + Send {
        std::future::ready(Ok(self.parent_id.map(|id| ModelRef::new("budget", id))))
    }
}

pub fn owner<M: HasCredits>(model: &M) -> ModelRef {
    ModelRef::of(model)
}

pub async fn user(name: &str) -> laravel::Result<User> {
    create!(User { name: name.to_owned() }).await
}

/// A budget under `parent`, granted `credits` when not zero (a grant stays with the budget).
pub async fn budget(parent: Option<&Budget>, name: &str, credits: i64) -> laravel::Result<Budget> {
    let budget = create!(Budget {
        name: name.to_owned(),
        parent_id: parent.map(|parent| parent.id),
    })
    .await?;
    if credits != 0 {
        credits_for(owner(&budget)).modify(credits, None, None).await?;
    }
    Ok(budget)
}

/// The provider the tests register: budgets name their parents.
pub fn provider() -> CreditsServiceProvider {
    CreditsServiceProvider::new().parents_of::<Budget>()
}

/// The database the tests run on: `DB_CONNECTION` / `DATABASE_URL`, in-memory SQLite otherwise.
pub fn database() -> Vec<(String, String)> {
    vec![
        (
            "DB_CONNECTION".to_owned(),
            std::env::var("DB_CONNECTION").unwrap_or_else(|_| "sqlite".to_owned()),
        ),
        (
            "DATABASE_URL".to_owned(),
            std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_owned()),
        ),
    ]
}

fn envs(extra: &[(&str, &str)]) -> Vec<(String, String)> {
    extra
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

/// Loyalty points (`PTS`, exponent 0), as the PHP suite registers them.
pub fn with_points(builder: ApplicationBuilder) -> ApplicationBuilder {
    builder.with_config(|config, _env| {
        if let Ok(points) = Currency::custom("PTS", 0, Some("Loyalty points"), Some("pts")) {
            let _ = config.section_mut::<CurrencyRegistry>().register(points, false);
        }
    })
}

/// The application without a database.
pub fn bare(extra: &[(&str, &str)]) -> ApplicationBuilder {
    testing_for_rust_laravel::app::configure(DIR, provider())
        .with_providers(|providers| {
            providers.add(MoneyServiceProvider);
        })
        .with_envs(envs(extra))
}

pub fn create_bare() -> Application {
    bare(&[]).create()
}

/// The test application with extra environment.
pub fn configure_with(extra: &[(&str, &str)]) -> ApplicationBuilder {
    let mut all = database();
    all.extend(envs(extra));
    with_points(
        testing_for_rust_laravel::app::configure(DIR, provider())
            .with_providers(|providers| {
                providers.add(MoneyServiceProvider);
            })
            .with_envs(all)
            .with_migrations(fixture_migrations())
            .refresh_database(),
    )
}

pub fn create() -> Application {
    configure_with(&[]).create()
}

/// Holds on.
pub fn create_holds() -> Application {
    configure_with(&[("CREDITS_HOLDS", "true")]).create()
}

/// Holds and parents on.
pub fn create_nested() -> Application {
    configure_with(&[("CREDITS_HOLDS", "true"), ("CREDITS_PARENTS", "true")]).create()
}

pub fn is_sqlite() -> bool {
    std::env::var("DB_CONNECTION").map_or(true, |connection| connection == "sqlite")
}
