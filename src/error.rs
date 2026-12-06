//! The package's one error type, with the PHP twin's exception messages.

use money_for_rust_laravel::MoneyError;
use package_toolkit_for_rust_laravel::config::ConfigError;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use package_toolkit_for_rust_laravel::translation;

use crate::keys::CreditId;
use crate::ledger::Overflow;

/// Everything the credits API can fail with. Each variant is one of the PHP twin's exceptions
/// (named in its doc), with the same message. Messages a user may see are translated
/// (`credits::messages.*`); technical ones stay English, as in PHP.
#[derive(Debug, Clone, thiserror::Error, laravel::errors::Status)]
#[non_exhaustive]
pub enum CreditsError {
    /// `InsufficientCreditsException`: a debit or hold would take a level's spendable balance
    /// below the minimum.
    #[error("{}", insufficient_message(creditable, *requested, *available, *minimum, requested_by.as_ref(), *ceiling))]
    #[status(422)]
    InsufficientCredits {
        /// The owner that blocked: the owner the call was made on, one of its credit parents,
        /// or an extra ceiling.
        creditable: ModelRef,
        /// The signed change that was refused (negative).
        requested: i64,
        /// The blocking owner's spendable balance: its balance minus its active holds.
        available: i64,
        /// The floor the guard enforced.
        minimum: i64,
        /// The owner the call was made on, when `creditable` is one of its levels.
        requested_by: Option<ModelRef>,
        /// Whether an extra ceiling (`also_within`), or one of its parents, blocked it.
        ceiling: bool,
    },

    /// `CreditHoldNotActiveException`: the hold was captured, released or expired already.
    #[error("{}", translation::trans_with("credits::messages.hold_not_active", &[("hold", &hold.to_string()), ("status", status)]))]
    #[status(409)]
    HoldNotActive {
        /// The hold's key.
        hold: CreditId,
        /// What it was found as: `captured`, `released`, `expired` or `deleted`.
        status: String,
    },

    /// `CreditHoldsDisabledException`: a hold was asked for while `CREDITS_HOLDS` is off.
    #[error("{}", translation::trans("credits::messages.holds_disabled"))]
    #[status(409)]
    HoldsDisabled,

    /// `ForeignCreditHoldException`: a scoped capture or release named another owner's hold.
    #[error("{}", translation::trans_with("credits::messages.hold_foreign", &[("hold", &hold.to_string())]))]
    #[status(403)]
    ForeignHold {
        /// The hold's key.
        hold: CreditId,
    },

    /// `LinkedCreditHoldException`: a capture or release named another level of a hold.
    #[error("{}", translation::trans_with("credits::messages.linked_hold", &[("hold", &hold.to_string()), ("origin", &origin.to_string())]))]
    #[status(409)]
    LinkedHold {
        /// The hold's key.
        hold: CreditId,
        /// The hold the call made, which resolves every level.
        origin: CreditId,
    },

    /// `InvalidCreditParentException::cycle()`: an owner's credit parents loop back.
    #[error("{}", translation::trans_with("credits::messages.parent_cycle", &[("owner", owner)]))]
    #[status(500)]
    ParentCycle {
        /// The owner, as `type#key`.
        owner: String,
    },

    /// `InvalidCreditParentException::tooDeep()`: a chain deeper than `CREDITS_PARENTS_MAX_DEPTH`.
    #[error("{}", translation::trans_with("credits::messages.parent_too_deep", &[("owner", owner), ("max", &max.to_string())]))]
    #[status(500)]
    ParentTooDeep {
        /// The owner, as `type#key`.
        owner: String,
        /// The limit.
        max: i64,
    },

    /// `BucketNotDenominatedException`: a money helper on a bucket without a currency.
    #[error("{}", translation::trans_with("credits::messages.not_denominated", &[("bucket", bucket)]))]
    #[status(422)]
    NotDenominated {
        /// The bucket.
        bucket: String,
    },

    /// Money's `AmountOverflow`, as the ledger words it: a balance, change, total or held sum
    /// outside the signed 64-bit ledger.
    #[error(transparent)]
    #[status(422)]
    Overflow(Overflow),

    /// The PHP `InvalidArgumentException`s: a bad amount, expiry or period key.
    #[error(transparent)]
    #[status(422)]
    InvalidArgument(InvalidArgument),

    /// An owner whose key isn't one the ledger holds: an integer (`CREDITS_KEY_TYPE=bigint`), a
    /// UUID or a ULID with the `uuid-keys` / `ulid-keys` feature, each in its canonical spelling
    /// (`"05"` is refused, `"5"` names row 5).
    #[error("Only {} model keys are supported, [{}#{}] given.", crate::keys::described(), .0.kind, .0.id)]
    #[status(422)]
    UnsupportedKey(ModelRef),

    /// A setting the package can't run with (the PHP `InvalidConfigurationException`).
    #[error("{0}")]
    #[status(500)]
    InvalidConfiguration(ConfigError),

    /// A money error: an unknown currency, or a currency mismatch on a money bucket.
    #[error(transparent)]
    #[status(422)]
    Money(MoneyError),

    /// A framework error: the database or the container failed.
    #[error("{0}")]
    #[status(500)]
    Framework(laravel::Error),
}

/// The PHP `InvalidArgumentException` messages.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InvalidArgument {
    /// `add()` or `deduct()` with a negative amount.
    #[error("{verb}() takes a non-negative amount, {amount} given; use modify() for a signed change.")]
    Unsigned {
        /// `add` or `deduct`.
        verb: &'static str,
        /// The amount given.
        amount: i64,
    },
    /// A hold of zero or less.
    #[error("A hold takes a positive amount, {amount} given.")]
    HoldAmount {
        /// The amount given.
        amount: i64,
    },
    /// A hold expiry that has passed.
    #[error("A hold must expire in the future, {at} given.")]
    HoldExpiry {
        /// The expiry, as ISO 8601.
        at: String,
    },
    /// A capture outside 1 to the held amount without an overdraft.
    #[error(
        "A capture takes 1 to {held} of hold [{hold}], {amount} given; release() frees a hold without a capture, and allowOverdraft captures more than was held."
    )]
    CaptureAmount {
        /// The hold's key.
        hold: CreditId,
        /// The held amount.
        held: i64,
        /// The amount given.
        amount: i64,
    },
    /// A blank or too long period key.
    #[error("A reset period key must be 1 to 64 characters, [{key}] given.")]
    PeriodKey {
        /// The key, trimmed.
        key: String,
    },
    /// A hold whose owner is gone or isn't a credit owner.
    #[error("The owner of credit hold [{hold}] is gone or not Creditable.")]
    OwnerGone {
        /// The hold's key.
        hold: CreditId,
    },
}

/// The message of [`CreditsError::InsufficientCredits`], in the current locale.
fn insufficient_message(
    creditable: &ModelRef,
    requested: i64,
    available: i64,
    minimum: i64,
    requested_by: Option<&ModelRef>,
    ceiling: bool,
) -> String {
    // The exact size: the magnitude of i64::MIN is no i64.
    let requested = requested.unsigned_abs().to_string();
    let spendable = (i128::from(available) - i128::from(minimum)).to_string();
    let blocked_by_parent = !ceiling && requested_by.is_some_and(|by| by != creditable);
    if blocked_by_parent || ceiling {
        return translation::trans_with(
            "credits::messages.insufficient_within_parent",
            &[
                ("owner", &identity(creditable)),
                ("requested", &requested),
                ("available", &spendable),
            ],
        );
    }
    if minimum == 0 {
        return translation::trans_with(
            "credits::messages.insufficient",
            &[("requested", &requested), ("available", &available.to_string())],
        );
    }
    translation::trans_with(
        "credits::messages.insufficient_above_minimum",
        &[
            ("requested", &requested),
            ("spendable", &spendable),
            ("minimum", &minimum.to_string()),
        ],
    )
}

/// `type#key`: how an owner is named in a refusal (the PHP `CreditParents::identity()`).
#[must_use]
pub fn identity(owner: &ModelRef) -> String {
    format!("{}#{}", owner.kind, owner.id)
}

impl CreditsError {
    /// Whether a credit parent of the owner the call was made on blocked an
    /// [`InsufficientCredits`](Self::InsufficientCredits), not that owner itself.
    #[must_use]
    pub fn blocked_by_parent(&self) -> bool {
        matches!(self, Self::InsufficientCredits { creditable, requested_by: Some(by), ceiling: false, .. } if by != creditable)
    }

    /// Whether an extra ceiling, or one of its parents, blocked an
    /// [`InsufficientCredits`](Self::InsufficientCredits).
    #[must_use]
    pub fn blocked_by_ceiling(&self) -> bool {
        matches!(self, Self::InsufficientCredits { ceiling: true, .. })
    }

    /// Whether it is an [`InsufficientCredits`](Self::InsufficientCredits) refusal.
    #[must_use]
    pub fn is_insufficient(&self) -> bool {
        matches!(self, Self::InsufficientCredits { .. })
    }

    /// The package error inside a framework error (one that crossed a transaction or a
    /// listener), else the framework error itself.
    #[must_use]
    pub fn lift(error: laravel::Error) -> Self {
        if let Some(credits) = error.downcast_ref::<Self>() {
            return credits.clone();
        }
        if let Some(money) = error.downcast_ref::<MoneyError>() {
            return Self::Money(money.clone());
        }
        Self::Framework(error)
    }
}

impl From<laravel::Error> for CreditsError {
    fn from(error: laravel::Error) -> Self {
        Self::lift(error)
    }
}

impl From<MoneyError> for CreditsError {
    fn from(error: MoneyError) -> Self {
        Self::Money(error)
    }
}

impl From<Overflow> for CreditsError {
    fn from(error: Overflow) -> Self {
        Self::Overflow(error)
    }
}

impl From<InvalidArgument> for CreditsError {
    fn from(error: InvalidArgument) -> Self {
        Self::InvalidArgument(error)
    }
}

/// The package error as a framework error, unwrapping a framework error it wrapped.
pub(crate) fn framework(error: CreditsError) -> laravel::Error {
    match error {
        CreditsError::Framework(inner) => inner,
        other => laravel::Error::from(other),
    }
}

/// The package's result type.
pub type Result<T, E = CreditsError> = std::result::Result<T, E>;
