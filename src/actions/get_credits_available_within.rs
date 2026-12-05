use package_toolkit_for_rust_laravel::reference::ModelRef;

use super::GetCreditsAvailable;
use crate::data::CreditsAvailability;
use crate::error::{CreditsError, Result};
use crate::owner::CreditParents;

/// What an owner can spend in one bucket within its credit parents (and any extra ceilings):
/// the smallest available balance along its chain, and which owner has it. A read, not a
/// promise: hold the amount to keep it.
#[derive(Debug, Clone, Copy, Default)]
pub struct GetCreditsAvailableWithin;

impl GetCreditsAvailableWithin {
    /// The limit for `owner` in `bucket`, counting `also_within` and their parents too.
    ///
    /// # Errors
    ///
    /// The parents can't be walked (a cycle, a chain too deep), an overflow, or a database
    /// error.
    pub async fn execute(
        &self,
        owner: &ModelRef,
        bucket: Option<&str>,
        also_within: &[ModelRef],
    ) -> Result<CreditsAvailability> {
        let levels = CreditParents::current().await.levels(owner, also_within).await?;
        let count = levels.len();
        let mut limit: Option<CreditsAvailability> = None;
        for level in levels {
            let available = GetCreditsAvailable.execute(&level.owner, bucket).await?;
            if limit.as_ref().is_none_or(|limit| available < limit.available) {
                limit = Some(CreditsAvailability {
                    available,
                    limited_by: level.owner,
                    levels: count,
                    limited_by_ceiling: level.ceiling,
                });
            }
        }
        limit.ok_or_else(|| CreditsError::Framework(laravel::Error::msg("an owner always has one level")))
    }
}
