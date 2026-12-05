use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::json;

use super::{SetCredits, transaction};
use crate::config::CreditsConfig;
use crate::data::{CreditResetResult, ResetCredits as ResetCreditsData, SetCredits as SetCreditsData};
use crate::error::Result;
use crate::lock;
use crate::owner::owner_key;
use crate::resets;

/// Resets one bucket to an exact balance once per period. The period's marker row and the
/// delta row are written in one transaction under the owner lock, so a second run in the same
/// period (a double-scheduled command, two servers, a retried job) finds the marker and writes
/// nothing, and a reset the guard refuses leaves no marker (the next run retries it). A reset is
/// per owner: lowering an owner with credit parents does not debit them.
#[derive(Debug, Clone, Copy, Default)]
pub struct ResetCredits;

impl ResetCredits {
    /// Resets `owner`'s bucket as `reset` says.
    ///
    /// # Errors
    ///
    /// [`CreditsError::InvalidArgument`](crate::CreditsError::InvalidArgument) for a blank or
    /// too long period key,
    /// [`CreditsError::InsufficientCredits`](crate::CreditsError::InsufficientCredits) when
    /// lowering it would breach the minimum, or a database error.
    pub async fn execute(&self, owner: &ModelRef, reset: ResetCreditsData) -> Result<CreditResetResult> {
        let key = resets::key(&reset.period, &laravel::now())?;
        let id = owner_key(owner)?;
        let bucket = CreditsConfig::current().resolve(reset.bucket.as_deref());
        transaction(async || {
            lock::acquire_for(&owner.kind, id).await?;
            if !resets::claim(owner, &bucket, &key, reset.to).await? {
                return Ok(CreditResetResult {
                    reset: false,
                    period: key.clone(),
                    credit: None,
                });
            }
            let set = SetCreditsData {
                amount: reset.to,
                description: reset.description.clone(),
                meta: Some(reset.meta.clone().unwrap_or_else(|| json!({ "reset_period": key }))),
                allow_overdraft: reset.allow_overdraft,
                bucket: Some(bucket.clone()),
            };
            // Per owner: a reset sets this owner's own budget and never touches its parents.
            let credit = Box::pin(SetCredits.run(owner, set, false)).await?;
            if let Some(credit) = &credit {
                resets::link(owner, &bucket, &key, credit.id).await?;
            }
            Ok(CreditResetResult {
                reset: true,
                period: key.clone(),
                credit,
            })
        })
        .await
    }
}
