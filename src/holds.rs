//! The rules the hold actions and the fake share (the PHP `CreditHolds`): what a hold may be
//! asked for, which levels it has, and when one can still be resolved.

use laravel::time::{Timestamp, ToSpan};

use crate::config::CreditsConfig;
use crate::enums::CreditHoldStatus;
use crate::error::{CreditsError, InvalidArgument, Result};
use crate::lock;
use crate::models::CreditHold;
use crate::owner::CreditParents;

/// The current instant.
pub(crate) fn now() -> Timestamp {
    laravel::now().timestamp()
}

/// Refuses a hold while holds are off.
pub(crate) fn ensure_enabled() -> Result<()> {
    if CreditsConfig::current().holds_enabled {
        Ok(())
    } else {
        Err(CreditsError::HoldsDisabled)
    }
}

/// A hold reserves a positive amount until a future instant (its own, or the configured
/// lifetime, or forever).
pub(crate) fn expiry(amount: i64, expires_at: Option<Timestamp>, now: Timestamp) -> Result<Option<Timestamp>> {
    if amount <= 0 {
        return Err(InvalidArgument::HoldAmount { amount }.into());
    }
    let lifetime = CreditsConfig::current().hold_lifetime();
    let expires_at = match (expires_at, lifetime) {
        (Some(at), _) => Some(at),
        (None, Some(minutes)) => Some(
            now.checked_add(i64::from(minutes).minutes())
                .map_err(laravel::Error::from)?,
        ),
        (None, None) => None,
    };
    if let Some(at) = expires_at
        && at <= now
    {
        return Err(InvalidArgument::HoldExpiry { at: iso8601(at) }.into());
    }
    Ok(expires_at)
}

/// `at` in the application's time zone, as ISO 8601 with an offset (`2026-11-09T09:59:00+00:00`).
pub(crate) fn iso8601(at: Timestamp) -> String {
    let zone = laravel::now().time_zone().clone();
    at.to_zoned_datetime(zone).strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

/// The amount a capture takes: the whole hold, a part of it, or, with an overdraft allowed,
/// more than was held.
pub(crate) fn capture_amount(hold: &CreditHold, amount: Option<i64>, allow_overdraft: bool) -> Result<i64> {
    let amount = amount.unwrap_or(hold.amount);
    if amount < 1 || (amount > hold.amount && !allow_overdraft) {
        return Err(InvalidArgument::CaptureAmount {
            hold: hold.id,
            held: hold.amount,
            amount,
        }
        .into());
    }
    Ok(amount)
}

/// Refuses an ancestor's level of another hold.
pub(crate) fn ensure_origin(hold: &CreditHold) -> Result<()> {
    match hold.origin_hold_id {
        Some(origin) => Err(CreditsError::LinkedHold { hold: hold.id, origin }),
        None => Ok(()),
    }
}

/// Refuses a hold that no longer reserves credits at `now`.
pub(crate) fn ensure_active(hold: &CreditHold, now: Timestamp) -> Result<()> {
    if hold.is_active(now) {
        return Ok(());
    }
    let status = if hold.status == CreditHoldStatus::Held {
        CreditHoldStatus::Expired
    } else {
        hold.status
    };
    Err(CreditsError::HoldNotActive {
        hold: hold.id,
        status: status.as_str().to_owned(),
    })
}

/// The other levels of a hold (its owner's parents and any extra ceilings), top level first.
pub(crate) async fn linked(origin: &CreditHold) -> Result<Vec<CreditHold>> {
    Ok(CreditHold::query()
        .filter(CreditHold::origin_hold_id.eq(Some(origin.id)))
        .filter(CreditHold::not_trashed())
        .order_by(CreditHold::chain_depth.desc())
        .get()
        .await?)
}

/// The hold as committed, under a row lock. A deleted hold reads as no longer active.
pub(crate) async fn reread(hold: &CreditHold) -> Result<CreditHold> {
    CreditHold::query()
        .filter(CreditHold::id.eq(hold.id))
        .filter(CreditHold::not_trashed())
        .lock_for_update()
        .first()
        .await?
        .ok_or_else(|| CreditsError::HoldNotActive {
            hold: hold.id,
            status: "deleted".to_owned(),
        })
}

/// Takes the owner locks of a hold's levels in the one global order, by morph pair.
pub(crate) async fn lock_levels(parents: &CreditParents, holds: &[&CreditHold]) -> Result<()> {
    let mut order = Vec::with_capacity(holds.len());
    for hold in holds {
        let depth = parents.depth_of(&hold.creditable()).await?;
        order.push((depth, hold.creditable_type.clone(), hold.creditable_id));
    }
    order.sort();
    for (_, kind, id) in order {
        lock::acquire_for(&kind, id).await?;
    }
    Ok(())
}
