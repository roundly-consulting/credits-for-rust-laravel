use laravel::model::update;

use super::transaction;
use crate::enums::CreditHoldStatus;
use crate::error::Result;
use crate::events::CreditHoldReleased;
use crate::holds;
use crate::models::CreditHold;
use crate::owner::CreditParents;

/// Frees a hold without writing to the ledger. Like a capture, it re-reads the hold under the
/// owner locks and a row lock, so a hold is resolved once. A hold on an owner with credit
/// parents is released on every level, with [`CreditHoldReleased`] for each.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReleaseCreditHold;

impl ReleaseCreditHold {
    /// Releases `hold`, which is updated in place.
    ///
    /// # Errors
    ///
    /// [`CreditsError::HoldNotActive`](crate::CreditsError::HoldNotActive),
    /// [`CreditsError::LinkedHold`](crate::CreditsError::LinkedHold) for another level of a
    /// hold, or a database error.
    pub async fn execute(&self, hold: &mut CreditHold) -> Result<()> {
        holds::ensure_origin(hold)?;
        let parents = CreditParents::current().await;
        let origin = hold.clone();
        let released = transaction(async || {
            let linked = holds::linked(&origin).await?;
            let mut all: Vec<&CreditHold> = linked.iter().collect();
            all.push(&origin);
            holds::lock_levels(&parents, &all).await?;
            let now = holds::now();
            let fresh = holds::reread(&origin).await?;
            holds::ensure_active(&fresh, now)?;
            let mut levels = vec![fresh];
            for level in &linked {
                levels.push(holds::reread(level).await?);
            }
            let mut released = Vec::with_capacity(levels.len());
            for mut level in levels {
                if level.status != CreditHoldStatus::Held {
                    continue;
                }
                update!(level {
                    status: CreditHoldStatus::Released,
                    resolved_at: Some(now),
                })
                .await?;
                released.push(level);
            }
            Ok(released)
        })
        .await?;
        if let Some(first) = released.first() {
            *hold = first.clone();
        }
        for level in released {
            CreditHoldReleased { hold: level }.dispatch().await?;
        }
        Ok(())
    }
}
