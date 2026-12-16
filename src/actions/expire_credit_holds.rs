use laravel::model::update;
use laravel::time::Timestamp;

use super::transaction;
use crate::config::CreditsConfig;
use crate::enums::CreditHoldStatus;
use crate::error::Result;
use crate::events::CreditHoldExpired;
use crate::holds;
use crate::keys::CreditId;
use crate::models::CreditHold;
use crate::owner::CreditParents;

/// Holds read per page.
const PAGE: u64 = 100;

/// The expiry sweep: marks every hold whose `expires_at` has passed as expired and dispatches
/// [`CreditHoldExpired`] for it. A stale hold stopped reserving credits the moment it expired;
/// the sweep only finalises it. Each hold is expired under its owner locks and re-read under a
/// row lock, so a capture or release racing the sweep wins or loses cleanly. Every level of a
/// hold on an owner with credit parents expires with it, in one transaction.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExpireCreditHolds;

impl ExpireCreditHolds {
    /// Expires the holds stale at `now` (the current instant when `None`) and returns how
    /// many; 0, without a query, while holds are off.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn execute(&self, now: Option<Timestamp>) -> Result<u64> {
        if !CreditsConfig::current().holds_enabled {
            return Ok(0);
        }
        let now = now.unwrap_or_else(holds::now);
        let parents = CreditParents::current().await;
        let mut expired = 0;
        // Keyset pages on the hold's own key, as PHP's `chunkById`: the framework's `chunk_by_id`
        // reads integer keys only, so UUID and ULID ids (`uuid-ids` / `ulid-ids`) failed there.
        let mut after: Option<CreditId> = None;
        loop {
            let mut page = CreditHold::query()
                .filter(CreditHold::not_trashed())
                .filter(CreditHold::stale(now));
            if let Some(after) = after {
                page = page.filter(CreditHold::id.gt(after));
            }
            let holds = page.order_by(CreditHold::id.asc()).limit(PAGE).get().await?;
            // A table that mixes ULID cases (ids written upper case next to `HasUlids`' lower case)
            // doesn't page in time order, so the next page would repeat this one forever.
            if let Some(after) = after
                && holds.iter().any(|hold| hold.id <= after)
            {
                return Err(laravel::Error::msg(format!(
                    "Expiring credit holds stopped: the keys did not move past [{after}]. ULID keys must be stored lower case."
                ))
                .into());
            }
            let Some(last) = holds.last().map(|hold| hold.id) else {
                break;
            };
            after = Some(last);
            for hold in holds {
                expired += expire(&parents, hold, now).await?;
            }
        }
        Ok(expired)
    }
}

async fn expire(parents: &CreditParents, hold: CreditHold, now: Timestamp) -> Result<u64> {
    // A linked level expires with its origin, which carries the same expiry: the sweep meets
    // whichever comes first, and expires the whole group from the origin.
    let origin = match hold.origin_hold_id {
        Some(origin) => {
            CreditHold::query()
                .filter(CreditHold::id.eq(origin))
                .filter(CreditHold::not_trashed())
                .first()
                .await?
        }
        None => None,
    };
    let (origin, linked) = match origin {
        Some(origin) => {
            let linked = holds::linked(&origin).await?;
            (origin, linked)
        }
        None if hold.is_linked() => (hold, Vec::new()),
        None => {
            let linked = holds::linked(&hold).await?;
            (hold, linked)
        }
    };
    let expired = transaction(async || {
        let mut all: Vec<&CreditHold> = linked.iter().collect();
        all.push(&origin);
        holds::lock_levels(parents, &all).await?;
        let mut expired = Vec::new();
        for level in std::iter::once(&origin).chain(linked.iter()) {
            // Still held and still past its expiry: a capture or release that took the lock
            // first has already resolved it.
            let fresh = CreditHold::query()
                .filter(CreditHold::id.eq(level.id))
                .filter(CreditHold::not_trashed())
                .filter(CreditHold::stale(now))
                .lock_for_update()
                .first()
                .await?;
            if let Some(mut fresh) = fresh {
                update!(fresh {
                    status: CreditHoldStatus::Expired,
                    resolved_at: Some(now),
                })
                .await?;
                expired.push(fresh);
            }
        }
        Ok(expired)
    })
    .await?;
    let count = u64::try_from(expired.len()).unwrap_or(u64::MAX);
    for hold in expired {
        CreditHoldExpired { hold }.dispatch().await?;
    }
    Ok(count)
}
