use laravel::db::{self, Builder, col};
use laravel::numeric::Decimal;
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::config::CreditsConfig;
use crate::error::Result;
use crate::ledger;
use crate::models::Credit;
use crate::owner::owner_key;

/// One bucket's balance (the configured default unless named), optionally as of an instant.
/// Sums across buckets are [`GetCreditsTotal`](super::GetCreditsTotal).
#[derive(Debug, Clone, Copy, Default)]
pub struct GetCreditsBalance;

impl GetCreditsBalance {
    /// The balance of `owner` in `bucket`, counting rows recorded up to `at` when given.
    ///
    /// # Errors
    ///
    /// [`CreditsError::Overflow`](crate::CreditsError::Overflow) when the sum does not fit an
    /// `i64` (rows written out of `created_at` order can sum past it at `at`), a non-integer
    /// key, or a database error.
    pub async fn execute(&self, owner: &ModelRef, bucket: Option<&str>, at: Option<Timestamp>) -> Result<i64> {
        let bucket = CreditsConfig::current().resolve(bucket);
        let mut query = ledger_rows(owner)?.filter(col("bucket").eq(bucket.clone()));
        if let Some(at) = at {
            query = query.filter(col("created_at").le(at));
        }
        let exact = exact_sum(query.sum::<Decimal>("amount").await)?;
        match exact {
            Some(exact) => Ok(ledger::balance(exact, &bucket)?),
            None => Err(ledger::balance_overflow(&bucket, None).into()),
        }
    }

    /// The balance read under row locks: the read every change decides on. The amounts are
    /// selected under the lock (`FOR UPDATE` refuses an aggregate) and added exactly.
    pub(crate) async fn locked(&self, owner: &ModelRef, bucket: &str) -> Result<i64> {
        let amounts: Vec<i64> = Credit::of(owner)?
            .filter(Credit::bucket.eq(bucket.to_owned()))
            .lock_for_update()
            .pluck(Credit::amount)
            .await?;
        Ok(ledger::balance(ledger::sum(amounts), bucket)?)
    }
}

/// The live ledger rows of `owner`, for an aggregate: the driver's own type for the sum (a
/// `numeric` on PostgreSQL and MySQL), so a sum past `i64` is read exactly.
pub(crate) fn ledger_rows(owner: &ModelRef) -> Result<Builder> {
    let id = owner_key(owner)?;
    Ok(db::table("credits")
        .filter(col("creditable_type").eq(owner.kind.clone()))
        .filter(col("creditable_id").eq(id))
        .filter(col("deleted_at").is_null()))
}

/// A driver's exact sum: `Some(0)` for no rows, `None` when SQLite refused the sum itself
/// ("integer overflow").
pub(crate) fn exact_sum(sum: laravel::Result<Option<Decimal>>) -> Result<Option<i128>> {
    match sum {
        Ok(Some(sum)) => Ok(ledger::parse_exact(&sum.to_string()).or(Some(0))),
        Ok(None) => Ok(Some(0)),
        Err(error) if error.to_string().contains("integer overflow") => Ok(None),
        Err(error) => Err(error.into()),
    }
}
