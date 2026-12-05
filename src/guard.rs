//! The one overdraft rule a debit and a hold share, and the fake with them (the PHP
//! `OverdraftGuard`): unless an overdraft is allowed (per call or by `CREDITS_ALLOW_OVERDRAFT`),
//! a debit may not take the spendable balance (the balance minus the active holds) below
//! `CREDITS_MINIMUM_BALANCE`.

use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::config::CreditsConfig;
use crate::error::{CreditsError, Result};
use crate::ledger;

/// Whether a change of `amount` is guarded at all.
pub(crate) fn applies(amount: i64, allow_overdraft: bool) -> bool {
    amount < 0 && !allow_overdraft && !CreditsConfig::current().allow_overdraft
}

/// Refuses a change that would take `owner`'s `spendable` balance below the minimum.
/// `requested_by` is the owner the call was made on; `ceiling` marks an extra ceiling.
pub(crate) fn check(
    owner: &ModelRef,
    spendable: i64,
    amount: i64,
    allow_overdraft: bool,
    requested_by: Option<&ModelRef>,
    ceiling: bool,
) -> Result<()> {
    if !applies(amount, allow_overdraft) {
        return Ok(());
    }
    let minimum = CreditsConfig::current().minimum_balance;
    // Exact: near the bottom of i64 a spendable balance minus a large debit is no i64, and,
    // the change being negative, below any floor.
    let after = ledger::narrow(i128::from(spendable) + i128::from(amount));
    if after.is_none_or(|after| after < minimum) {
        return Err(CreditsError::InsufficientCredits {
            creditable: owner.clone(),
            requested: amount,
            available: spendable,
            minimum,
            requested_by: requested_by.cloned(),
            ceiling,
        });
    }
    Ok(())
}
