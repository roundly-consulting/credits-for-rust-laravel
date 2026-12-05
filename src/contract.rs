//! The package's API as a contract, so a test can swap in [`CreditsFake`](crate::CreditsFake).

use laravel::time::Timestamp;
use money_for_rust_laravel::{Currency, RoundingMode};
use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::data::{
    CaptureHold, CreditChange, CreditResetResult, CreditsAvailability, HoldCredits, ResetCredits, SetCredits,
};
use crate::error::Result;
use crate::models::{Credit, CreditHold};
use crate::owner::ParentResolver;

/// Everything the package offers an application (the PHP `Credits` facade). The
/// [`credits_for`](crate::credits_for) scope and the [`HasCredits`](crate::HasCredits) trait go
/// through it, so a fake sees every call. Owners are `{type, id}` references with integer keys.
#[async_trait]
pub trait CreditsApi: Send + Sync {
    /// Formats an integer minor-unit amount as a locale-free plain decimal string, read at
    /// `stored_scale` (`CREDITS_SCALE` unless given) and rendered at `scale`.
    ///
    /// # Errors
    ///
    /// As [`FormatCredits`](crate::actions::FormatCredits::execute).
    fn format(
        &self,
        amount: i64,
        scale: Option<i64>,
        rounding: Option<RoundingMode>,
        stored_scale: Option<u32>,
    ) -> Result<String>;

    /// The currency a bucket is denominated in (`CREDITS_CURRENCIES`), or `None` for plain
    /// credits.
    ///
    /// # Errors
    ///
    /// As [`ResolveBucketCurrency`](crate::actions::ResolveBucketCurrency::execute).
    fn currency(&self, bucket: Option<&str>) -> Result<Option<Currency>>;

    /// One bucket's balance (the default unless named), optionally as of `at`.
    ///
    /// # Errors
    ///
    /// As [`GetCreditsBalance`](crate::actions::GetCreditsBalance::execute).
    async fn balance(&self, owner: &ModelRef, bucket: Option<&str>, at: Option<Timestamp>) -> Result<i64>;

    /// The balance summed across `buckets`, or across every bucket when `None`.
    ///
    /// # Errors
    ///
    /// As [`GetCreditsTotal`](crate::actions::GetCreditsTotal::execute).
    async fn total(&self, owner: &ModelRef, buckets: Option<&[String]>, at: Option<Timestamp>) -> Result<i64>;

    /// Appends one signed ledger row and dispatches `CreditsModified`.
    ///
    /// # Errors
    ///
    /// As [`ModifyCredits`](crate::actions::ModifyCredits::execute).
    async fn modify(&self, owner: &ModelRef, change: CreditChange) -> Result<Credit>;

    /// Adjusts a bucket to an exact balance with one delta row; `None` when it already matches.
    ///
    /// # Errors
    ///
    /// As [`SetCredits`](crate::actions::SetCredits::execute).
    async fn set_to(&self, owner: &ModelRef, set: SetCredits) -> Result<Option<Credit>>;

    /// The credits one bucket's active holds reserve; 0 while holds are off.
    ///
    /// # Errors
    ///
    /// As [`GetCreditsHeld`](crate::actions::GetCreditsHeld::execute).
    async fn held(&self, owner: &ModelRef, bucket: Option<&str>) -> Result<i64>;

    /// What one bucket can spend now: its balance minus its held credits.
    ///
    /// # Errors
    ///
    /// As [`GetCreditsAvailable`](crate::actions::GetCreditsAvailable::execute).
    async fn available(&self, owner: &ModelRef, bucket: Option<&str>) -> Result<i64>;

    /// What the owner can spend within its credit parents (and `also_within`): the smallest
    /// available balance along its chain, and the owner that has it.
    ///
    /// # Errors
    ///
    /// As [`GetCreditsAvailableWithin`](crate::actions::GetCreditsAvailableWithin::execute).
    async fn available_within(
        &self,
        owner: &ModelRef,
        bucket: Option<&str>,
        also_within: &[ModelRef],
    ) -> Result<CreditsAvailability>;

    /// Names every owner's credit parent with one resolver, ahead of the per-type ones the
    /// provider registered; `None` removes it. Only read while `CREDITS_PARENTS` is on.
    async fn resolve_parents_using(&self, resolver: Option<ParentResolver>);

    /// Reserves credits: lowers the available balance until the hold is captured, released or
    /// expires.
    ///
    /// # Errors
    ///
    /// As [`HoldCredits`](crate::actions::HoldCredits::execute).
    async fn hold(&self, owner: &ModelRef, hold: HoldCredits) -> Result<CreditHold>;

    /// Debits a hold (all of it, part of it with the rest released, or more than was held with
    /// an overdraft) and returns the ledger row; `hold` is updated in place.
    ///
    /// # Errors
    ///
    /// As [`CaptureCreditHold`](crate::actions::CaptureCreditHold::execute).
    async fn capture(&self, hold: &mut CreditHold, capture: CaptureHold) -> Result<Credit>;

    /// Frees a hold without writing to the ledger; `hold` is updated in place.
    ///
    /// # Errors
    ///
    /// As [`ReleaseCreditHold`](crate::actions::ReleaseCreditHold::execute).
    async fn release(&self, hold: &mut CreditHold) -> Result<()>;

    /// Marks every hold past its expiry at `now` (the current instant when `None`) as expired;
    /// returns how many.
    ///
    /// # Errors
    ///
    /// As [`ExpireCreditHolds`](crate::actions::ExpireCreditHolds::execute).
    async fn expire_holds(&self, now: Option<Timestamp>) -> Result<u64>;

    /// Resets a bucket once per period; a second call in the same period writes nothing.
    ///
    /// # Errors
    ///
    /// As [`ResetCredits`](crate::actions::ResetCredits::execute).
    async fn reset(&self, owner: &ModelRef, reset: ResetCredits) -> Result<CreditResetResult>;
}
