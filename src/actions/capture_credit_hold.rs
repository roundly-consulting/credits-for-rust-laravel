use laravel::model::update;
use laravel::time::Timestamp;

use super::{ModifyCredits, transaction};
use crate::data::{CaptureHold, CreditChange};
use crate::enums::CreditHoldStatus;
use crate::error::{CreditsError, Result};
use crate::events::CreditHoldCaptured;
use crate::holds;
use crate::models::{Credit, CreditHold};
use crate::owner::CreditParents;

/// Turns a hold into a ledger debit: of the whole hold, of part of it with the rest released,
/// or (with an overdraft allowed) of more than was held. Under the owner locks the hold is
/// re-read under a row lock and must still be active, so a hold is captured at most once, and
/// never after it expired or was released. The debit is not guarded: the hold reserved it.
///
/// A hold on an owner with credit parents is captured as a whole: every level is captured and
/// debited by the same amount, with [`CreditHoldCaptured`] (and `CreditsModified`) for each.
#[derive(Debug, Clone, Copy, Default)]
pub struct CaptureCreditHold;

impl CaptureCreditHold {
    /// Captures `hold` and returns the owner's debit; `hold` is updated in place.
    ///
    /// # Errors
    ///
    /// [`CreditsError::HoldNotActive`], [`CreditsError::LinkedHold`] for another level of a
    /// hold, [`CreditsError::InvalidArgument`] for an amount outside 1 to the held amount
    /// (without an overdraft), or a database error.
    pub async fn execute(&self, hold: &mut CreditHold, capture: CaptureHold) -> Result<Credit> {
        holds::ensure_origin(hold)?;
        let captured = holds::capture_amount(hold, capture.amount, capture.allow_overdraft)?;
        let parents = CreditParents::current().await;
        let origin = hold.clone();
        let levels = transaction(async || {
            let linked = holds::linked(&origin).await?;
            let mut all: Vec<&CreditHold> = linked.iter().collect();
            all.push(&origin);
            holds::lock_levels(&parents, &all).await?;
            let now = holds::now();
            let fresh = holds::reread(&origin).await?;
            holds::ensure_active(&fresh, now)?;
            let mut levels = vec![capture_level(fresh, captured, &capture, now).await?];
            for level in &linked {
                let level = holds::reread(level).await?;
                // A level resolved on its own (a sweep that reached it first) reserves nothing.
                if level.status == CreditHoldStatus::Held {
                    levels.push(capture_level(level, captured, &capture, now).await?);
                }
            }
            Ok(levels)
        })
        .await?;
        let mut origin_credit = None;
        for (level_hold, credit) in levels {
            if origin_credit.is_none() {
                // The caller's own value carries the outcome.
                *hold = level_hold.clone();
                origin_credit = Some(credit.clone());
            }
            let released = level_hold
                .amount
                .saturating_sub(level_hold.captured_amount.unwrap_or(0))
                .max(0);
            CreditHoldCaptured {
                creditable: level_hold.creditable(),
                hold: level_hold,
                credit,
                released,
            }
            .dispatch()
            .await?;
        }
        origin_credit.ok_or_else(|| CreditsError::Framework(laravel::Error::msg("a capture always captures its hold")))
    }
}

/// Debits one level (this owner only) and marks its hold captured.
async fn capture_level(
    hold: CreditHold,
    captured: i64,
    capture: &CaptureHold,
    now: Timestamp,
) -> Result<(CreditHold, Credit)> {
    let change = CreditChange {
        amount: -captured,
        description: capture.description.clone().or_else(|| hold.description.clone()),
        meta: capture.meta.clone().or_else(|| hold.meta.clone()),
        allow_overdraft: true,
        bucket: Some(hold.bucket.clone()),
        also_within: Vec::new(),
    };
    let credit = ModifyCredits.run(&hold.creditable(), change, false).await?;
    let mut hold = hold;
    update!(hold {
        status: CreditHoldStatus::Captured,
        captured_amount: Some(captured),
        credit_id: Some(credit.id),
        resolved_at: Some(now),
    })
    .await?;
    Ok((hold, credit))
}
