use laravel::model::create;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use super::{GetCreditsAvailable, transaction};
use crate::data::HoldCredits as HoldCreditsData;
use crate::enums::CreditHoldStatus;
use crate::error::{CreditsError, Result};
use crate::events::CreditsHeld;
use crate::guard;
use crate::holds;
use crate::ledger;
use crate::lock;
use crate::models::CreditHold;
use crate::owner::{CreditParents, owner_key};

/// Reserves part of a bucket's available balance, decided exactly like a debit (under the owner
/// lock, against the available balance read under row locks, in one transaction with the
/// write), so racing holds and debits of one owner never reserve more than the bucket can
/// spend. Writes no ledger row; dispatches [`CreditsHeld`].
///
/// On an owner with credit parents (or extra ceilings) the hold must fit every level: each
/// level is checked, and one hold is written per level: the one returned, and a linked hold on
/// each other level that points back at it.
#[derive(Debug, Clone, Copy, Default)]
pub struct HoldCredits;

impl HoldCredits {
    /// Holds `hold.amount` for `owner`.
    ///
    /// # Errors
    ///
    /// [`CreditsError::HoldsDisabled`], [`CreditsError::InvalidArgument`] for an amount that is
    /// not positive or an expiry that has passed, [`CreditsError::InsufficientCredits`] when a
    /// level would breach its minimum, an overflow, the parents can't be walked, or a database
    /// error.
    pub async fn execute(&self, owner: &ModelRef, hold: HoldCreditsData) -> Result<CreditHold> {
        holds::ensure_enabled()?;
        owner_key(owner)?;
        let bucket = hold.resolved_bucket();
        let expires_at = holds::expiry(hold.amount, hold.expires_at, holds::now())?;
        let chain = CreditParents::current().await.levels(owner, &hold.also_within).await?;
        let written = transaction(async || {
            lock::acquire_levels(&chain).await?;
            let mut after = Vec::with_capacity(chain.len());
            for level in &chain {
                let available = GetCreditsAvailable.locked(&level.owner, &bucket).await?;
                guard::check(
                    &level.owner,
                    available,
                    -hold.amount,
                    hold.allow_overdraft,
                    Some(owner),
                    level.ceiling,
                )?;
                after.push(ledger::available(available, hold.amount, &bucket)?);
            }
            let mut written: Vec<(ModelRef, CreditHold, i64)> = Vec::with_capacity(chain.len());
            for (depth, (level, after)) in chain.iter().zip(after).enumerate() {
                let origin = written.first().map(|(_, origin, _)| origin.id);
                let row = create!(CreditHold {
                    creditable_type: level.owner.kind.clone(),
                    creditable_id: owner_key(&level.owner)?,
                    bucket: bucket.clone(),
                    amount: hold.amount,
                    status: CreditHoldStatus::Held,
                    description: hold.description.clone(),
                    meta: hold.meta.clone(),
                    expires_at,
                    origin_hold_id: origin,
                    chain_depth: if origin.is_some() {
                        i64::try_from(depth).unwrap_or(i64::MAX)
                    } else {
                        0
                    },
                })
                .await?;
                written.push((level.owner.clone(), row, after));
            }
            Ok(written)
        })
        .await?;
        let first = written.first().map(|(_, hold, _)| hold.clone());
        for (creditable, hold, available) in written {
            CreditsHeld {
                creditable,
                hold,
                available,
            }
            .dispatch()
            .await?;
        }
        first.ok_or_else(|| CreditsError::Framework(laravel::Error::msg("a hold always writes the owner's level")))
    }
}
