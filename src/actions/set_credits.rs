use package_toolkit_for_rust_laravel::reference::ModelRef;

use super::{GetCreditsBalance, ModifyCredits, transaction};
use crate::config::CreditsConfig;
use crate::data::{CreditChange, SetCredits as SetCreditsData};
use crate::error::Result;
use crate::ledger;
use crate::lock;
use crate::models::Credit;
use crate::owner::{CreditParents, owner_key};

/// Adjusts a bucket's balance to an exact amount with one delta row. The owner lock (of the
/// whole chain, top down) is taken before the balance is read under row locks, in one
/// transaction with the write, so two racing calls serialise: the second computes its delta
/// from the balance the first left. Lowering an owner with credit parents debits the whole
/// chain; raising it stays with the owner.
#[derive(Debug, Clone, Copy, Default)]
pub struct SetCredits;

impl SetCredits {
    /// Sets `owner`'s bucket to `set.amount`; `None` when it already matches.
    ///
    /// # Errors
    ///
    /// [`CreditsError::Overflow`](crate::CreditsError::Overflow) when the delta does not fit an
    /// `i64` (nothing is written),
    /// [`CreditsError::InsufficientCredits`](crate::CreditsError::InsufficientCredits) when
    /// lowering it would breach a level's minimum, or a database error.
    pub async fn execute(&self, owner: &ModelRef, set: SetCreditsData) -> Result<Option<Credit>> {
        self.run(owner, set, true).await
    }

    /// `within_parents` false: this owner only (a reset).
    pub(crate) async fn run(
        &self,
        owner: &ModelRef,
        set: SetCreditsData,
        within_parents: bool,
    ) -> Result<Option<Credit>> {
        owner_key(owner)?;
        // The whole chain is locked before the balance is read, top down like every chain
        // write: the delta's sign is not known yet.
        let chain = if within_parents {
            CreditParents::current().await.chain(owner).await?
        } else {
            vec![owner.clone()]
        };
        let bucket = CreditsConfig::current().resolve(set.bucket.as_deref());
        transaction(async || {
            for level in chain.iter().rev() {
                lock::acquire_for(&level.kind, owner_key(level)?).await?;
            }
            let balance = GetCreditsBalance.locked(owner, &bucket).await?;
            let delta = ledger::delta(set.amount, balance, &bucket)?;
            if delta == 0 {
                return Ok(None);
            }
            let change = CreditChange {
                amount: delta,
                description: set.description.clone(),
                meta: set.meta.clone(),
                allow_overdraft: set.allow_overdraft,
                bucket: set.bucket.clone(),
                also_within: Vec::new(),
            };
            Ok(Some(ModifyCredits.run(owner, change, within_parents).await?))
        })
        .await
    }
}
