//! The inputs and outputs of the API (the PHP DTOs).

use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde::Serialize;
use serde_json::Value;

use crate::config::CreditsConfig;
use crate::enums::ResetPeriod;
use crate::models::Credit;

/// One signed ledger change (the PHP `CreditChangeData`): positive grants, negative deducts.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CreditChange {
    /// The signed change, in minor units.
    pub amount: i64,
    /// A human-readable description.
    pub description: Option<String>,
    /// Free-form data stored with the row.
    pub meta: Option<Value>,
    /// Let this change take the balance below the minimum.
    pub allow_overdraft: bool,
    /// The bucket; the configured default when `None`.
    pub bucket: Option<String>,
    /// Extra ceilings a debit must also fit (and is written on), beside the owner's parents.
    pub also_within: Vec<ModelRef>,
}

impl CreditChange {
    /// A change of `amount`.
    #[must_use]
    pub fn new(amount: i64) -> Self {
        Self {
            amount,
            ..Self::default()
        }
    }

    /// With a description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// With meta.
    #[must_use]
    pub fn meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// Allowed (or not) to overdraw.
    #[must_use]
    pub fn allow_overdraft(mut self, allow: bool) -> Self {
        self.allow_overdraft = allow;
        self
    }

    /// In `bucket`.
    #[must_use]
    pub fn bucket(mut self, bucket: impl Into<String>) -> Self {
        self.bucket = Some(bucket.into());
        self
    }

    /// Also within these extra ceilings.
    #[must_use]
    pub fn also_within(mut self, owners: impl IntoIterator<Item = ModelRef>) -> Self {
        self.also_within.extend(owners);
        self
    }

    /// The bucket this change applies to.
    #[must_use]
    pub fn resolved_bucket(&self) -> String {
        CreditsConfig::current().resolve(self.bucket.as_deref())
    }
}

/// A hold to make (the PHP `CreditHoldData`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HoldCredits {
    /// The amount to reserve; positive.
    pub amount: i64,
    /// When it stops reserving; else after `CREDITS_HOLD_EXPIRE_AFTER_MINUTES`, else never.
    pub expires_at: Option<Timestamp>,
    /// A human-readable description.
    pub description: Option<String>,
    /// Free-form data.
    pub meta: Option<Value>,
    /// Let it reserve below the minimum.
    pub allow_overdraft: bool,
    /// The bucket; the configured default when `None`.
    pub bucket: Option<String>,
    /// Extra ceilings it must also fit (and is held on).
    pub also_within: Vec<ModelRef>,
}

impl HoldCredits {
    /// A hold of `amount`.
    #[must_use]
    pub fn new(amount: i64) -> Self {
        Self {
            amount,
            ..Self::default()
        }
    }

    /// Expiring at `at`.
    #[must_use]
    pub fn expires_at(mut self, at: Timestamp) -> Self {
        self.expires_at = Some(at);
        self
    }

    /// With a description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// With meta.
    #[must_use]
    pub fn meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// Allowed (or not) to overdraw.
    #[must_use]
    pub fn allow_overdraft(mut self, allow: bool) -> Self {
        self.allow_overdraft = allow;
        self
    }

    /// In `bucket`.
    #[must_use]
    pub fn bucket(mut self, bucket: impl Into<String>) -> Self {
        self.bucket = Some(bucket.into());
        self
    }

    /// Also within these extra ceilings.
    #[must_use]
    pub fn also_within(mut self, owners: impl IntoIterator<Item = ModelRef>) -> Self {
        self.also_within.extend(owners);
        self
    }

    /// The bucket this hold reserves in.
    #[must_use]
    pub fn resolved_bucket(&self) -> String {
        CreditsConfig::current().resolve(self.bucket.as_deref())
    }
}

/// A balance to set exactly (the PHP `setTo()` arguments).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SetCredits {
    /// The target balance.
    pub amount: i64,
    /// The delta row's description.
    pub description: Option<String>,
    /// The delta row's meta.
    pub meta: Option<Value>,
    /// Let lowering it overdraw.
    pub allow_overdraft: bool,
    /// The bucket; the configured default when `None`.
    pub bucket: Option<String>,
}

impl SetCredits {
    /// To `amount`.
    #[must_use]
    pub fn new(amount: i64) -> Self {
        Self {
            amount,
            ..Self::default()
        }
    }

    /// With a description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// With meta.
    #[must_use]
    pub fn meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// Allowed (or not) to overdraw.
    #[must_use]
    pub fn allow_overdraft(mut self, allow: bool) -> Self {
        self.allow_overdraft = allow;
        self
    }

    /// In `bucket`.
    #[must_use]
    pub fn bucket(mut self, bucket: impl Into<String>) -> Self {
        self.bucket = Some(bucket.into());
        self
    }
}

/// The period a reset runs once in: a [`ResetPeriod`] read from now, or an explicit key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Period {
    /// A period whose key is read from now, in the application's time zone.
    Every(ResetPeriod),
    /// An explicit key (`2026-Q4`), trimmed; 1 to 64 characters.
    Key(String),
}

impl From<ResetPeriod> for Period {
    fn from(period: ResetPeriod) -> Self {
        Self::Every(period)
    }
}

impl From<&str> for Period {
    fn from(key: &str) -> Self {
        Self::Key(key.to_owned())
    }
}

impl From<String> for Period {
    fn from(key: String) -> Self {
        Self::Key(key)
    }
}

/// A periodic reset (the PHP `reset()` arguments).
#[derive(Debug, Clone, PartialEq)]
pub struct ResetCredits {
    /// The period it runs once in.
    pub period: Period,
    /// The balance to reset to.
    pub to: i64,
    /// The bucket; the configured default when `None`.
    pub bucket: Option<String>,
    /// The delta row's description.
    pub description: Option<String>,
    /// The delta row's meta; `{"reset_period": key}` when `None`.
    pub meta: Option<Value>,
    /// Reset even when the held credits would take the available balance below the minimum.
    pub allow_overdraft: bool,
}

impl ResetCredits {
    /// To `to`, once per `period`.
    #[must_use]
    pub fn new(period: impl Into<Period>, to: i64) -> Self {
        Self {
            period: period.into(),
            to,
            bucket: None,
            description: None,
            meta: None,
            allow_overdraft: false,
        }
    }

    /// In `bucket`.
    #[must_use]
    pub fn bucket(mut self, bucket: impl Into<String>) -> Self {
        self.bucket = Some(bucket.into());
        self
    }

    /// With a description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// With meta.
    #[must_use]
    pub fn meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// Allowed (or not) to overdraw.
    #[must_use]
    pub fn allow_overdraft(mut self, allow: bool) -> Self {
        self.allow_overdraft = allow;
        self
    }
}

/// How a hold is captured (the PHP `capture()` arguments).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CaptureHold {
    /// How much to take; the whole hold when `None`.
    pub amount: Option<i64>,
    /// The debit's description; the hold's when `None`.
    pub description: Option<String>,
    /// The debit's meta; the hold's when `None`.
    pub meta: Option<Value>,
    /// Allow capturing more than was held.
    pub allow_overdraft: bool,
}

impl CaptureHold {
    /// The whole hold.
    #[must_use]
    pub fn all() -> Self {
        Self::default()
    }

    /// `amount` of the hold; the rest is released.
    #[must_use]
    pub fn amount(amount: i64) -> Self {
        Self {
            amount: Some(amount),
            ..Self::default()
        }
    }

    /// With a description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// With meta.
    #[must_use]
    pub fn meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// Allowed (or not) to capture more than was held.
    #[must_use]
    pub fn allow_overdraft(mut self, allow: bool) -> Self {
        self.allow_overdraft = allow;
        self
    }
}

/// What a periodic reset did for one owner and bucket (the PHP `CreditResetResult`).
#[derive(Debug, Clone, Serialize)]
pub struct CreditResetResult {
    /// Whether this call reset the bucket; `false` when the period was reset already.
    pub reset: bool,
    /// The period key.
    pub period: String,
    /// The delta row; `None` when nothing was written.
    pub credit: Option<Credit>,
}

/// What an owner can spend in one bucket once its credit parents are counted (the PHP
/// `CreditsAvailability`): the smallest available balance along its chain, and who has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreditsAvailability {
    /// The smallest available balance.
    pub available: i64,
    /// The owner that has it.
    pub limited_by: ModelRef,
    /// How many owners were counted.
    pub levels: usize,
    /// Whether an extra ceiling (or one of its parents) sets the limit.
    pub limited_by_ceiling: bool,
}

impl CreditsAvailability {
    /// Whether an ancestor, not `owner` itself or an extra ceiling, sets the limit.
    #[must_use]
    pub fn limited_by_parent(&self, owner: &ModelRef) -> bool {
        !self.limited_by_ceiling && &self.limited_by != owner
    }
}
