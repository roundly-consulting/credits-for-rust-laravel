//! The package's events, with the PHP twin's names and payloads. Owners travel as `{type, id}`
//! references ([`ModelRef`]), never as type paths. Each waits for the outermost transaction to
//! commit and is dropped with a rollback, as its PHP twin implements `ShouldDispatchAfterCommit`.

use laravel::event::Event;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::models::{Credit, CreditHold};

/// A committed ledger change. `balance` is the exact balance of the bucket this change left.
#[derive(Debug, Clone, Event)]
pub struct CreditsModified {
    /// The owner.
    pub creditable: ModelRef,
    /// The ledger row.
    pub credit: Credit,
    /// The bucket's balance after the change.
    pub balance: i64,
}

/// Credits were reserved. `available` is the bucket's available balance this hold left.
#[derive(Debug, Clone, Event)]
pub struct CreditsHeld {
    /// The owner of this level.
    pub creditable: ModelRef,
    /// The hold.
    pub hold: CreditHold,
    /// The available balance left.
    pub available: i64,
}

/// A hold was captured: `credit` is the debit it wrote, `released` the part of the hold that
/// went back to the available balance (0 for a full capture). [`CreditsModified`] fires for
/// the debit as well.
#[derive(Debug, Clone, Event)]
pub struct CreditHoldCaptured {
    /// The owner of this level.
    pub creditable: ModelRef,
    /// The hold, captured.
    pub hold: CreditHold,
    /// The ledger debit.
    pub credit: Credit,
    /// What went back to the available balance.
    pub released: i64,
}

/// A hold was released in full; nothing was written to the ledger. The owner is
/// `hold.creditable()`.
#[derive(Debug, Clone, Event)]
pub struct CreditHoldReleased {
    /// The hold, released.
    pub hold: CreditHold,
}

/// The expiry sweep marked a hold expired; nothing was written to the ledger. The owner is
/// `hold.creditable()`, and may be gone.
#[derive(Debug, Clone, Event)]
pub struct CreditHoldExpired {
    /// The hold, expired.
    pub hold: CreditHold,
}
