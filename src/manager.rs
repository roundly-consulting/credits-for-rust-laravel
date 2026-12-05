//! The manager: the real [`CreditsApi`], one action per method.

use laravel::time::Timestamp;
use money_for_rust_laravel::{Currency, RoundingMode};
use package_toolkit_for_rust_laravel::reference::ModelRef;
use package_toolkit_for_rust_laravel::{app, async_trait};

use crate::actions::{
    CaptureCreditHold, ExpireCreditHolds, FormatCredits, GetCreditsAvailable, GetCreditsAvailableWithin,
    GetCreditsBalance, GetCreditsHeld, GetCreditsTotal, HoldCredits, ModifyCredits, ReleaseCreditHold, ResetCredits,
    ResolveBucketCurrency, SetCredits,
};
use crate::contract::CreditsApi;
use crate::data::{self, CaptureHold, CreditChange, CreditResetResult, CreditsAvailability};
use crate::error::Result;
use crate::models::{Credit, CreditHold};
use crate::owner::{CreditParents, ParentResolver};

/// The real credits API (the PHP `CreditsManager`): each method runs one action.
#[derive(Debug, Clone, Copy, Default)]
pub struct CreditsManager;

#[async_trait]
impl CreditsApi for CreditsManager {
    fn format(
        &self,
        amount: i64,
        scale: Option<i64>,
        rounding: Option<RoundingMode>,
        stored_scale: Option<u32>,
    ) -> Result<String> {
        FormatCredits.execute(amount, scale, rounding, stored_scale)
    }

    fn currency(&self, bucket: Option<&str>) -> Result<Option<Currency>> {
        ResolveBucketCurrency.execute(bucket)
    }

    async fn balance(&self, owner: &ModelRef, bucket: Option<&str>, at: Option<Timestamp>) -> Result<i64> {
        running()?;
        GetCreditsBalance.execute(owner, bucket, at).await
    }

    async fn total(&self, owner: &ModelRef, buckets: Option<&[String]>, at: Option<Timestamp>) -> Result<i64> {
        running()?;
        GetCreditsTotal.execute(owner, buckets, at).await
    }

    async fn modify(&self, owner: &ModelRef, change: CreditChange) -> Result<Credit> {
        running()?;
        ModifyCredits.execute(owner, change).await
    }

    async fn set_to(&self, owner: &ModelRef, set: data::SetCredits) -> Result<Option<Credit>> {
        running()?;
        SetCredits.execute(owner, set).await
    }

    async fn held(&self, owner: &ModelRef, bucket: Option<&str>) -> Result<i64> {
        running()?;
        GetCreditsHeld.execute(owner, bucket).await
    }

    async fn available(&self, owner: &ModelRef, bucket: Option<&str>) -> Result<i64> {
        running()?;
        GetCreditsAvailable.execute(owner, bucket).await
    }

    async fn available_within(
        &self,
        owner: &ModelRef,
        bucket: Option<&str>,
        also_within: &[ModelRef],
    ) -> Result<CreditsAvailability> {
        running()?;
        GetCreditsAvailableWithin.execute(owner, bucket, also_within).await
    }

    async fn resolve_parents_using(&self, resolver: Option<ParentResolver>) {
        CreditParents::current().await.resolve_using(resolver);
    }

    async fn hold(&self, owner: &ModelRef, hold: data::HoldCredits) -> Result<CreditHold> {
        running()?;
        HoldCredits.execute(owner, hold).await
    }

    async fn capture(&self, hold: &mut CreditHold, capture: CaptureHold) -> Result<Credit> {
        running()?;
        CaptureCreditHold.execute(hold, capture).await
    }

    async fn release(&self, hold: &mut CreditHold) -> Result<()> {
        running()?;
        ReleaseCreditHold.execute(hold).await
    }

    async fn expire_holds(&self, now: Option<Timestamp>) -> Result<u64> {
        running()?;
        ExpireCreditHolds.execute(now).await
    }

    async fn reset(&self, owner: &ModelRef, reset: data::ResetCredits) -> Result<CreditResetResult> {
        running()?;
        Box::pin(ResetCredits.execute(owner, reset)).await
    }
}

/// `Ok` inside a running application: the actions read the database, which panics outside one.
fn running() -> Result<()> {
    Ok(app::ensure_running("CreditsManager")?)
}
