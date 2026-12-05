use laravel::model::create;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use super::{GetCreditsBalance, GetCreditsHeld, transaction};
use crate::data::CreditChange;
use crate::error::{CreditsError, Result};
use crate::events::CreditsModified;
use crate::guard;
use crate::ledger;
use crate::lock;
use crate::models::Credit;
use crate::owner::{CreditLevel, CreditParents, owner_key};

/// Appends one signed ledger row and dispatches [`CreditsModified`]. Every change takes the
/// owner lock first and reads the bucket's balance under it, in one transaction with the
/// write, so racing changes of one owner serialise on every isolation level: a debit is
/// guarded (unless an overdraft is allowed, it may not take the available balance below
/// `CREDITS_MINIMUM_BALANCE`), and the event carries the exact balance the change produced.
///
/// A debit of an owner with credit parents is a debit of its whole chain: every level is
/// locked in the one global order and guarded (the owner's first, so a refusal names the
/// nearest owner that blocks), and one row is written per level, with an event for each. The
/// owner's row is returned. A grant stays with the owner. Extra ceilings
/// ([`CreditChange::also_within`]) are levels of a debit too.
#[derive(Debug, Clone, Copy, Default)]
pub struct ModifyCredits;

impl ModifyCredits {
    /// Applies `change` to `owner`.
    ///
    /// # Errors
    ///
    /// [`CreditsError::InsufficientCredits`] when a level would breach the minimum,
    /// [`CreditsError::Overflow`] when a balance would leave `i64`, the parents can't be
    /// walked, a non-integer key, or a database error.
    pub async fn execute(&self, owner: &ModelRef, change: CreditChange) -> Result<Credit> {
        self.run(owner, change, true).await
    }

    /// `within_parents` false: this owner only, whatever its parents (a reset, or one level of
    /// a capture).
    pub(crate) async fn run(&self, owner: &ModelRef, change: CreditChange, within_parents: bool) -> Result<Credit> {
        owner_key(owner)?;
        let chain = if within_parents && change.amount < 0 {
            CreditParents::current()
                .await
                .levels(owner, &change.also_within)
                .await?
        } else {
            vec![CreditLevel {
                owner: owner.clone(),
                depth: 0,
                ceiling: false,
            }]
        };
        let bucket = change.resolved_bucket();
        let written = transaction(async || {
            lock::acquire_levels(&chain).await?;
            let mut balances = Vec::with_capacity(chain.len());
            for level in &chain {
                let balance = GetCreditsBalance.locked(&level.owner, &bucket).await?;
                // Held credits are not spendable: a guarded debit decides on the balance minus
                // the active holds, read under the same lock, and only when the guard applies.
                if guard::applies(change.amount, change.allow_overdraft) {
                    let held = GetCreditsHeld.locked(&level.owner, &bucket).await?;
                    guard::check(
                        &level.owner,
                        ledger::available(balance, held, &bucket)?,
                        change.amount,
                        change.allow_overdraft,
                        Some(owner),
                        level.ceiling,
                    )?;
                }
                // Checked before any row is written: a result outside i64 writes nothing.
                balances.push(ledger::balance_after(balance, change.amount, &bucket)?);
            }
            let mut written = Vec::with_capacity(chain.len());
            for (level, balance) in chain.iter().zip(balances) {
                let credit = create!(Credit {
                    creditable_type: level.owner.kind.clone(),
                    creditable_id: owner_key(&level.owner)?,
                    bucket: bucket.clone(),
                    amount: change.amount,
                    description: change.description.clone(),
                    meta: change.meta.clone(),
                })
                .await?;
                written.push((level.owner.clone(), credit, balance));
            }
            Ok(written)
        })
        .await?;
        let first = written.first().map(|(_, credit, _)| credit.clone());
        for (creditable, credit, balance) in written {
            CreditsModified {
                creditable,
                credit,
                balance,
            }
            .dispatch()
            .await?;
        }
        first.ok_or_else(|| CreditsError::Framework(laravel::Error::msg("a change always writes the owner's row")))
    }
}
