//! The `credit_holds` row and its factory.

use laravel::db::{Builder, Condition, col};
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};
use serde_json::Value;

use crate::config::CreditsConfig;
use crate::enums::CreditHoldStatus;
use crate::error::Result;
use crate::owner::owner_key;

/// A reservation of part of one bucket's balance (`credit_holds`). While it is held (and not
/// past `expires_at`) it lowers the owner's available balance; it writes a ledger row only when
/// captured. Soft-deletable like the PHP twin's.
#[model(table = "credit_holds")]
pub struct CreditHold {
    /// The key. A hold the [`CreditsFake`](crate::CreditsFake) made is never saved and has a
    /// negative key.
    pub id: i64,
    /// The owner's morph name.
    pub creditable_type: String,
    /// The owner's key.
    pub creditable_id: i64,
    /// The bucket it reserves in.
    pub bucket: String,
    /// The reserved amount, in minor units.
    pub amount: i64,
    /// Where it is in its life.
    #[default]
    pub status: CreditHoldStatus,
    /// What a capture took.
    pub captured_amount: Option<i64>,
    /// The ledger row a capture wrote.
    pub credit_id: Option<i64>,
    /// A human-readable description.
    pub description: Option<String>,
    /// Free-form data.
    pub meta: Option<Value>,
    /// When it stops reserving credits; `None` is never.
    pub expires_at: Option<Timestamp>,
    /// When it was captured, released or expired.
    pub resolved_at: Option<Timestamp>,
    /// When it was made.
    pub created_at: Option<Timestamp>,
    /// When it last changed.
    pub updated_at: Option<Timestamp>,
    /// When it was soft-deleted.
    pub deleted_at: Option<Timestamp>,
    /// The hold this one is an ancestor's level of; `None` on a hold a call made itself.
    pub origin_hold_id: Option<i64>,
    /// 0 on the owner the hold was made for, then the level's position in the chain.
    #[default]
    pub chain_depth: i64,
}

impl CreditHold {
    /// Rows not soft-deleted.
    #[must_use]
    pub fn not_trashed() -> Condition {
        col("credit_holds.deleted_at").is_null()
    }

    /// Holds that still reserve credits at `now`: held, with no expiry or one still ahead.
    #[must_use]
    pub fn active(now: Timestamp) -> Condition {
        Self::status.eq(CreditHoldStatus::Held) & (Self::expires_at.is_null() | Self::expires_at.gt(Some(now)))
    }

    /// Held holds whose expiry has passed at `now`: what the expiry sweep finalises.
    #[must_use]
    pub fn stale(now: Timestamp) -> Condition {
        Self::status.eq(CreditHoldStatus::Held) & Self::expires_at.is_not_null() & Self::expires_at.le(Some(now))
    }

    /// The live holds of `owner`.
    ///
    /// # Errors
    ///
    /// [`CreditsError::UnsupportedKey`](crate::CreditsError::UnsupportedKey) for a non-integer
    /// key.
    pub fn of(owner: &ModelRef) -> Result<Builder<Self>> {
        let id = owner_key(owner)?;
        Ok(Self::query()
            .filter(Self::creditable_type.eq(owner.kind.clone()))
            .filter(Self::creditable_id.eq(id))
            .filter(Self::not_trashed()))
    }

    /// The owner, as a `{type, id}` reference.
    #[must_use]
    pub fn creditable(&self) -> ModelRef {
        ModelRef {
            kind: self.creditable_type.clone(),
            id: RefKey::Int(self.creditable_id),
        }
    }

    /// Whether the hold still reserves credits at `now`: held, and not past its expiry.
    #[must_use]
    pub fn is_active(&self, now: Timestamp) -> bool {
        self.status == CreditHoldStatus::Held && self.expires_at.is_none_or(|expires| expires > now)
    }

    /// Whether this is an ancestor's level of another hold, resolved only through that one.
    #[must_use]
    pub fn is_linked(&self) -> bool {
        self.origin_hold_id.is_some()
    }

    /// Whether the hold belongs to `owner`.
    #[must_use]
    pub fn is_owned_by(&self, owner: &ModelRef) -> bool {
        self.creditable_type == owner.kind && RefKey::Int(self.creditable_id) == owner.id
    }
}

/// Builds holds like the PHP factory: 1–1000 held in the configured default bucket, no expiry.
/// Name the owner with [`for_owner`](Self::for_owner).
#[factory(CreditHold)]
pub struct CreditHoldFactory;

impl CreditHoldFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<CreditHold> {
        create!(CreditHold {
            creditable_type: "user",
            creditable_id: 1_i64,
            bucket: CreditsConfig::current().bucket(),
            amount: fake.number(1_i64..=1000),
            status: CreditHoldStatus::Held,
            description: fake.boolean(50).then(|| fake.sentence()),
            meta: None::<Value>,
            expires_at: None::<Timestamp>,
        })
    }

    /// Of `owner` (an integer key; any other key leaves the default owner).
    #[must_use]
    pub fn for_owner(self, owner: &ModelRef) -> Self {
        let kind = owner.kind.clone();
        let id = match &owner.id {
            RefKey::Int(id) => *id,
            RefKey::String(_) => 0,
        };
        self.state(move |row, _| row.creditable_type(kind.clone()).creditable_id(id))
    }

    /// Of `amount`.
    #[must_use]
    pub fn amount(self, amount: i64) -> Self {
        self.state(move |row, _| row.amount(amount))
    }

    /// Expiring at `at`.
    #[must_use]
    pub fn expires_at(self, at: Timestamp) -> Self {
        self.state(move |row, _| row.expires_at(Some(at)))
    }
}
