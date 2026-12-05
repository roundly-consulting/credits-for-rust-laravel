//! The use cases, one struct each with one `execute`. The manager calls them; so may hosts that
//! want the raw use case.

mod capture_credit_hold;
mod expire_credit_holds;
mod format_credits;
mod get_credits_available;
mod get_credits_available_within;
mod get_credits_balance;
mod get_credits_held;
mod get_credits_total;
mod hold_credits;
mod modify_credits;
mod release_credit_hold;
mod reset_credits;
mod resolve_bucket_currency;
mod set_credits;

pub use capture_credit_hold::CaptureCreditHold;
pub use expire_credit_holds::ExpireCreditHolds;
pub use format_credits::FormatCredits;
pub use get_credits_available::GetCreditsAvailable;
pub use get_credits_available_within::GetCreditsAvailableWithin;
pub use get_credits_balance::GetCreditsBalance;
pub use get_credits_held::GetCreditsHeld;
pub use get_credits_total::GetCreditsTotal;
pub use hold_credits::HoldCredits;
pub use modify_credits::ModifyCredits;
pub use release_credit_hold::ReleaseCreditHold;
pub use reset_credits::ResetCredits;
pub use resolve_bucket_currency::ResolveBucketCurrency;
pub use set_credits::SetCredits;

pub(crate) use get_credits_total::unique as unique_buckets;

use crate::error::{CreditsError, Result, framework};
use crate::lock;

/// Runs `work` in a transaction on the default connection, attempted up to
/// [`lock::ATTEMPTS`] times on a serialisation failure or deadlock. Inside a host's open
/// transaction it runs once, in a savepoint: only the host can retry its own snapshot.
pub(crate) async fn transaction<T, F>(work: F) -> Result<T>
where
    F: AsyncFnOnce() -> Result<T> + Clone,
{
    laravel::db::transaction_with_attempts(lock::ATTEMPTS, async move |_tx| work().await.map_err(framework))
        .await
        .map_err(CreditsError::lift)
}
