//! The per-period markers that make a bucket reset idempotent (the PHP `CreditResets`): one
//! `credit_resets` row per owner, bucket and period key. Never read for a balance.

use laravel::db::{self, Builder, col, values};
use laravel::time::ZonedDateTime;

use crate::data::Period;
use crate::error::{InvalidArgument, Result};
use crate::keys::CreditId;
use crate::owner::owner_key;
use package_toolkit_for_rust_laravel::reference::ModelRef;

const TABLE: &str = "credit_resets";

/// The longest period key.
pub const MAX_KEY_LENGTH: usize = 64;

/// The period key: a [`ResetPeriod`](crate::ResetPeriod)'s key for `now`, or an explicit key,
/// trimmed.
///
/// # Errors
///
/// A key that is blank or longer than 64 characters.
pub fn key(period: &Period, now: &ZonedDateTime) -> Result<String> {
    let key = match period {
        Period::Every(period) => period.key(now),
        Period::Key(key) => key.trim().to_owned(),
    };
    if key.is_empty() || key.chars().count() > MAX_KEY_LENGTH {
        return Err(InvalidArgument::PeriodKey { key }.into());
    }
    Ok(key)
}

/// Records the period's reset; `false` when it was recorded already. Run under the owner lock.
pub(crate) async fn claim(owner: &ModelRef, bucket: &str, key: &str, to: i64) -> Result<bool> {
    let inserted = db::table(TABLE)
        .insert_or_ignore(values! {
            creditable_type: owner.kind.clone(),
            creditable_id: owner_key(owner)?,
            bucket: bucket.to_owned(),
            period: key.to_owned(),
            reset_to: to,
            created_at: laravel::now().timestamp(),
        })
        .await?;
    Ok(inserted > 0)
}

/// Whether the period's reset was recorded.
pub(crate) async fn claimed(owner: &ModelRef, bucket: &str, key: &str) -> Result<bool> {
    Ok(row(owner, bucket, key)?.exists().await?)
}

/// Points the marker at the delta row the reset wrote.
pub(crate) async fn link(owner: &ModelRef, bucket: &str, key: &str, credit: CreditId) -> Result<()> {
    row(owner, bucket, key)?.update(values! { credit_id: credit }).await?;
    Ok(())
}

fn row(owner: &ModelRef, bucket: &str, key: &str) -> Result<Builder> {
    Ok(db::table(TABLE)
        .filter(col("creditable_type").eq(owner.kind.clone()))
        .filter(col("creditable_id").eq(owner_key(owner)?))
        .filter(col("bucket").eq(bucket.to_owned()))
        .filter(col("period").eq(key.to_owned())))
}
