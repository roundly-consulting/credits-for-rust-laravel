use laravel::db::col;
use laravel::numeric::Decimal;
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use super::get_credits_balance::{exact_sum, ledger_rows};
use crate::error::Result;
use crate::ledger;

/// An owner's balance summed across several named buckets, or across every bucket it owns.
#[derive(Debug, Clone, Copy, Default)]
pub struct GetCreditsTotal;

impl GetCreditsTotal {
    /// `buckets` `None` sums every bucket; a list sums those (names de-duplicated, an empty list
    /// is zero). `at` limits the sum to rows recorded up to that instant.
    ///
    /// # Errors
    ///
    /// [`CreditsError::Overflow`](crate::CreditsError::Overflow) when the sum of several
    /// buckets does not fit an `i64`, a non-integer key, or a database error.
    pub async fn execute(&self, owner: &ModelRef, buckets: Option<&[String]>, at: Option<Timestamp>) -> Result<i64> {
        let mut query = ledger_rows(owner)?;
        let buckets = buckets.map(unique);
        if let Some(buckets) = &buckets {
            if buckets.is_empty() {
                return Ok(0);
            }
            query = query.filter(col("bucket").is_in(buckets.clone()));
        }
        if let Some(at) = at {
            query = query.filter(col("created_at").le(at));
        }
        match exact_sum(query.sum::<Decimal>("amount").await)? {
            Some(exact) => Ok(ledger::total(exact, buckets.as_deref())?),
            None => Err(ledger::total_overflow(buckets.as_deref(), None).into()),
        }
    }
}

/// `buckets` in first-seen order, each once.
pub(crate) fn unique(buckets: &[String]) -> Vec<String> {
    let mut seen = Vec::with_capacity(buckets.len());
    for bucket in buckets {
        if !seen.contains(bucket) {
            seen.push(bucket.clone());
        }
    }
    seen
}
