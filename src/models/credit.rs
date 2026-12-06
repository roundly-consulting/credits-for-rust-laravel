//! The `credits` ledger row and its factory.

use laravel::db::{Builder, Condition, col};
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::config::CreditsConfig;
use crate::error::Result;
use crate::keys::{self, CreditId, HostKey};
use crate::owner::owner_key;

/// One immutable ledger row (`credits`): a balance is the sum of an owner's rows in one
/// bucket, never a stored column. Soft-deletable like the PHP twin's: `Credit::query()` sees
/// every row, [`Credit::not_trashed`] is the live filter every package read applies.
#[model(table = "credits")]
pub struct Credit {
    /// The key: an integer, or a ULID / UUID with the `ulid-ids` / `uuid-ids` feature.
    pub id: CreditId,
    /// The owner's morph name.
    pub creditable_type: String,
    /// The owner's key.
    pub creditable_id: HostKey,
    /// The bucket.
    #[default]
    pub bucket: String,
    /// The signed change, in minor units.
    pub amount: i64,
    /// A human-readable description.
    pub description: Option<String>,
    /// Free-form data.
    pub meta: Option<Value>,
    /// When it was recorded.
    pub created_at: Option<Timestamp>,
    /// When it last changed.
    pub updated_at: Option<Timestamp>,
    /// When it was soft-deleted.
    pub deleted_at: Option<Timestamp>,
}

impl Credit {
    /// Rows not soft-deleted.
    #[must_use]
    pub fn not_trashed() -> Condition {
        col("credits.deleted_at").is_null()
    }

    /// Grant rows (positive amounts).
    #[must_use]
    pub fn grants() -> Condition {
        col("credits.amount").gt(0_i64)
    }

    /// Deduction rows (negative amounts).
    #[must_use]
    pub fn deductions() -> Condition {
        col("credits.amount").lt(0_i64)
    }

    /// Rows recorded up to and including `at`.
    #[must_use]
    pub fn up_to(at: Timestamp) -> Condition {
        Self::created_at.le(Some(at))
    }

    /// The live rows of `owner` (the PHP `HasCredits::credits()`).
    ///
    /// # Errors
    ///
    /// [`CreditsError::UnsupportedKey`](crate::CreditsError::UnsupportedKey) for a key this
    /// build doesn't store.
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
            id: keys::to_ref(&self.creditable_id),
        }
    }
}

/// Builds ledger rows like the PHP factory: a change of -1000 to 1000 in the configured default
/// bucket. Name the owner with [`for_owner`](Self::for_owner) (a fresh one is not created for
/// you).
#[factory(Credit)]
pub struct CreditFactory;

impl CreditFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Credit> {
        create!(Credit {
            creditable_type: "user",
            creditable_id: keys::placeholder_owner(),
            bucket: CreditsConfig::current().bucket(),
            amount: fake.number(-1000_i64..=1000),
            description: fake.boolean(50).then(|| fake.sentence()),
            meta: None::<Value>,
        })
    }

    /// Of `owner` (a key this build stores, [`HostKey`]; any other key leaves the default
    /// owner).
    #[must_use]
    pub fn for_owner(self, owner: &ModelRef) -> Self {
        let kind = owner.kind.clone();
        let id = keys::parse(&owner.id);
        self.state(move |row, _| {
            let row = row.creditable_type(kind.clone());
            match id {
                Some(id) => row.creditable_id(id),
                None => row,
            }
        })
    }

    /// In `bucket`.
    #[must_use]
    pub fn bucket(self, bucket: impl Into<String>) -> Self {
        let bucket = bucket.into();
        self.state(move |row, _| row.bucket(bucket.clone()))
    }

    /// Of `amount`.
    #[must_use]
    pub fn amount(self, amount: i64) -> Self {
        self.state(move |row, _| row.amount(amount))
    }
}
