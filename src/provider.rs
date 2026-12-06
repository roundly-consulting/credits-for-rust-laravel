//! The service provider: config, translations, the API, the parents, the commands and the
//! migrations.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::embed::Embedded;
use laravel::foundation::ServiceProvider;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use package_toolkit_for_rust_laravel::{database, reference, translation};

use crate::NAMESPACE;
use crate::config::CreditsConfig;
use crate::contract::CreditsApi;
use crate::keys::{self, HostKey};
use crate::manager::CreditsManager;
use crate::owner::{CreditParents, ParentResolver};
use crate::traits::HasCreditParent;

static LANG: Embedded = laravel::embed!("resources/lang");

laravel::db::migrations!(fn migrations = "database/migrations");

type OwnersFuture = Pin<Box<dyn Future<Output = laravel::Result<Vec<ModelRef>>> + Send>>;
type OwnerSource = Arc<dyn Fn() -> OwnersFuture + Send + Sync>;

/// The owners `credits:modify` (and `credits:reset --resolvers`) work on: the PHP
/// `credits.modifiable` resolvers.
#[derive(Clone, Default)]
pub(crate) struct Modifiable(Vec<OwnerSource>);

impl Modifiable {
    /// Every owner the registered sources yield, in order.
    pub(crate) async fn owners() -> laravel::Result<Vec<ModelRef>> {
        let sources = laravel::resolve::<Self>().await?;
        let mut owners = Vec::new();
        for source in &sources.0 {
            owners.extend(source().await?);
        }
        Ok(owners)
    }
}

/// Registers the package: its config and translations, the [`CreditsApi`], the credit parents,
/// the `credits:*` commands and the four migrations. Register money's `MoneyServiceProvider`
/// too: money buckets resolve their currencies there. The settings are checked at boot, so a
/// typo stops the boot.
#[derive(Clone, Default)]
pub struct CreditsServiceProvider {
    parents: Vec<(String, ParentResolver)>,
    modifiable: Vec<OwnerSource>,
}

impl fmt::Debug for CreditsServiceProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CreditsServiceProvider")
            .field(
                "parents",
                &self.parents.iter().map(|(kind, _)| kind).collect::<Vec<_>>(),
            )
            .field("modifiable", &self.modifiable.len())
            .finish()
    }
}

impl CreditsServiceProvider {
    /// The provider, with no parents and no `credits:modify` owners.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Owners of model `M` name their credit parent with
    /// [`HasCreditParent::credit_parent`] (the PHP `HasCreditParent` interface).
    #[must_use]
    pub fn parents_of<M>(mut self) -> Self
    where
        M: HasCreditParent<Key = HostKey> + Send + Sync + 'static,
    {
        let resolver: ParentResolver = Arc::new(|owner: ModelRef| {
            Box::pin(async move {
                let Some(id) = keys::parse(&owner.id) else {
                    return Ok(None);
                };
                match database::query::<M>().find(id).await? {
                    Some(model) => model.credit_parent().await,
                    None => Ok(None),
                }
            })
        });
        self.parents.push((M::META.morph.to_owned(), resolver));
        self
    }

    /// Names the credit parent of owners of morph name `kind` with `resolver`.
    #[must_use]
    pub fn parents_using(mut self, kind: impl Into<String>, resolver: ParentResolver) -> Self {
        self.parents.push((kind.into(), resolver));
        self
    }

    /// Adds owners for `credits:modify` and `credits:reset --resolvers` (the PHP
    /// `credits.modifiable` resolvers): `source` yields them when the command runs.
    #[must_use]
    pub fn modifiable<F, Fut>(mut self, source: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Vec<ModelRef>>> + Send + 'static,
    {
        self.modifiable
            .push(Arc::new(move || Box::pin(source()) as OwnersFuture));
        self
    }
}

impl ServiceProvider for CreditsServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        package_toolkit_for_rust_laravel::configure(config, env);
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        translation::register(NAMESPACE, &LANG);
        reference::register_default(app);
        app.instance_as(Arc::new(CreditsManager) as Arc<dyn CreditsApi>);
        let parents = CreditParents::default();
        for (kind, resolver) in &self.parents {
            parents.register(kind.clone(), Arc::clone(resolver));
        }
        app.instance(parents);
        app.instance(Modifiable(self.modifiable.clone()));
        app.discover(env!("CARGO_CRATE_NAME"));
        if app.config().section::<CreditsConfig>().run_migrations {
            app.migrations().add(migrations());
        }
    }

    // The trait's method is async; checking the settings needs no await.
    #[allow(clippy::unused_async_trait_impl)]
    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        app.config().section::<CreditsConfig>().validate()?;
        Ok(())
    }
}
