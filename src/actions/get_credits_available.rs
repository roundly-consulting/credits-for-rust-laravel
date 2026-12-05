use package_toolkit_for_rust_laravel::reference::ModelRef;

use super::{GetCreditsBalance, GetCreditsHeld};
use crate::config::CreditsConfig;
use crate::error::Result;
use crate::ledger;

/// What one bucket can spend now: its balance minus the credits active holds reserve. Equal to
/// the balance while holds are off. The minimum balance is not subtracted.
#[derive(Debug, Clone, Copy, Default)]
pub struct GetCreditsAvailable;

impl GetCreditsAvailable {
    /// The available balance of `owner` in `bucket`.
    ///
    /// # Errors
    ///
    /// [`CreditsError::Overflow`](crate::CreditsError::Overflow) when it does not fit an `i64`,
    /// a non-integer key, or a database error.
    pub async fn execute(&self, owner: &ModelRef, bucket: Option<&str>) -> Result<i64> {
        let bucket = CreditsConfig::current().resolve(bucket);
        let balance = GetCreditsBalance.execute(owner, Some(&bucket), None).await?;
        let held = GetCreditsHeld.execute(owner, Some(&bucket)).await?;
        Ok(ledger::available(balance, held, &bucket)?)
    }

    /// The available balance read under row locks.
    pub(crate) async fn locked(&self, owner: &ModelRef, bucket: &str) -> Result<i64> {
        let balance = GetCreditsBalance.locked(owner, bucket).await?;
        let held = GetCreditsHeld.locked(owner, bucket).await?;
        Ok(ledger::available(balance, held, bucket)?)
    }
}
