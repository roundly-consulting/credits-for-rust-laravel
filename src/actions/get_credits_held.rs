use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::config::CreditsConfig;
use crate::error::Result;
use crate::holds;
use crate::ledger;
use crate::models::CreditHold;

/// The credits one bucket (the default unless named) has reserved by active holds: held and not
/// past their expiry. Zero, without a query, while holds are off.
#[derive(Debug, Clone, Copy, Default)]
pub struct GetCreditsHeld;

impl GetCreditsHeld {
    /// The held credits of `owner` in `bucket`.
    ///
    /// # Errors
    ///
    /// [`CreditsError::Overflow`](crate::CreditsError::Overflow) when the held amounts do not
    /// add up to an `i64`, a non-integer key, or a database error.
    pub async fn execute(&self, owner: &ModelRef, bucket: Option<&str>) -> Result<i64> {
        self.read(owner, bucket, false).await
    }

    /// The held credits read under row locks: the read a debit or a new hold decides on.
    pub(crate) async fn locked(&self, owner: &ModelRef, bucket: &str) -> Result<i64> {
        self.read(owner, Some(bucket), true).await
    }

    async fn read(&self, owner: &ModelRef, bucket: Option<&str>, lock: bool) -> Result<i64> {
        let config = CreditsConfig::current();
        if !config.holds_enabled {
            return Ok(0);
        }
        let bucket = config.resolve(bucket);
        // Amounts, not a SUM: `FOR UPDATE` refuses an aggregate, and an owner has few active holds.
        let mut query = CreditHold::of(owner)?
            .filter(CreditHold::bucket.eq(bucket.clone()))
            .filter(CreditHold::active(holds::now()));
        if lock {
            query = query.lock_for_update();
        }
        let amounts: Vec<i64> = query.pluck(CreditHold::amount).await?;
        Ok(ledger::held(ledger::sum(amounts), &bucket)?)
    }
}
