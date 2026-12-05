//! The package's closed sets, with the PHP twin's stored values.

use laravel::prelude::*;
use laravel::time::ZonedDateTime;
use serde::{Deserialize, Serialize};

/// Where a hold is in its life (the `status` column). Only [`Held`](Self::Held) reserves
/// credits, and only until its `expires_at` passes; the other three are final.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum CreditHoldStatus {
    /// Reserving credits.
    #[default]
    Held,
    /// Turned into a ledger debit.
    Captured,
    /// Freed without a ledger row.
    Released,
    /// Past its expiry, finalised by the sweep.
    Expired,
}

impl CreditHoldStatus {
    /// The stored value (`held`, `captured`, `released`, `expired`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Held => "held",
            Self::Captured => "captured",
            Self::Released => "released",
            Self::Expired => "expired",
        }
    }
}

/// The period a scheduled bucket reset runs once in. Its key names the period an instant falls
/// in, read in that instant's own time zone (`2026-11-09`, `2026-W45`, `2026-11`, `2026`), and
/// is what makes a reset idempotent: one reset per owner, bucket and key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResetPeriod {
    /// `2026-11-09`.
    Daily,
    /// `2026-W45`: the ISO 8601 week-numbering year, so the last days of December can belong
    /// to week 1.
    Weekly,
    /// `2026-11`.
    Monthly,
    /// `2026`.
    Yearly,
}

impl ResetPeriod {
    /// Every period, in declaration order.
    pub const ALL: [Self; 4] = [Self::Daily, Self::Weekly, Self::Monthly, Self::Yearly];

    /// The option value (`daily`, `weekly`, `monthly`, `yearly`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Yearly => "yearly",
        }
    }

    /// The period named `value`, if any.
    #[must_use]
    pub fn from_value(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|period| period.as_str() == value)
    }

    /// The key of the period `at` falls in, read in `at`'s own time zone.
    #[must_use]
    pub fn key(self, at: &ZonedDateTime) -> String {
        let date = at.date();
        match self {
            Self::Daily => format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day()),
            Self::Weekly => {
                let week = date.iso_week_date();
                format!("{:04}-W{:02}", week.year(), week.week())
            }
            Self::Monthly => format!("{:04}-{:02}", date.year(), date.month()),
            Self::Yearly => format!("{:04}", date.year()),
        }
    }
}
