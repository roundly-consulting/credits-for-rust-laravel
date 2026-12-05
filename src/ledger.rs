//! The signed 64-bit bounds of the ledger (the PHP `LedgerBounds` and `Int64`): one place
//! decides that a change, a `set_to` delta, a balance or a total does not fit, and words the
//! refusal, so the fake refuses exactly what the real ledger refuses. The arithmetic is exact
//! (`i128`) and only then narrowed.

use std::fmt;

/// A balance, change, total or held sum outside the signed 64-bit ledger (the PHP twin throws
/// money's `AmountOverflow` with these messages). Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overflow(String);

impl Overflow {
    /// The refusal's message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Overflow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Overflow {}

/// `exact` as an `i64`, when it fits.
#[must_use]
pub fn narrow(exact: i128) -> Option<i64> {
    i64::try_from(exact).ok()
}

/// The exact sum of `terms`.
#[must_use]
pub fn sum(terms: impl IntoIterator<Item = i64>) -> i128 {
    terms.into_iter().map(i128::from).sum()
}

/// The bucket's balance after a change of `amount` from `available`.
///
/// # Errors
///
/// When it does not fit; the change must not be written.
pub fn balance_after(available: i64, amount: i64, bucket: &str) -> Result<i64, Overflow> {
    let exact = i128::from(available) + i128::from(amount);
    narrow(exact).ok_or_else(|| {
        Overflow(format!(
            "The credits balance of bucket [{bucket}] would be [{exact}] after this change, which does not fit a 64-bit integer; nothing was written."
        ))
    })
}

/// What the bucket can spend: its balance minus the credits its active holds reserve.
///
/// # Errors
///
/// When it does not fit.
pub fn available(balance: i64, held: i64, bucket: &str) -> Result<i64, Overflow> {
    let exact = i128::from(balance) - i128::from(held);
    narrow(exact).ok_or_else(|| {
        Overflow(format!(
            "The available credits of bucket [{bucket}] are [{exact}], which does not fit a 64-bit integer."
        ))
    })
}

/// The change that takes the bucket from `balance` to `target`.
///
/// # Errors
///
/// When it does not fit; nothing must be written.
pub fn delta(target: i64, balance: i64, bucket: &str) -> Result<i64, Overflow> {
    let exact = i128::from(target) - i128::from(balance);
    narrow(exact).ok_or_else(|| {
        Overflow(format!(
            "Setting the credits balance of bucket [{bucket}] to [{target}] needs a change of [{exact}], which does not fit a 64-bit integer; nothing was written."
        ))
    })
}

/// A bucket's exact balance, narrowed.
///
/// # Errors
///
/// When it does not fit.
pub fn balance(exact: i128, bucket: &str) -> Result<i64, Overflow> {
    narrow(exact).ok_or_else(|| balance_overflow(bucket, Some(exact)))
}

/// The refusal of a balance; `exact` is `None` when the driver refused the sum itself.
#[must_use]
pub fn balance_overflow(bucket: &str, exact: Option<i128>) -> Overflow {
    Overflow(format!(
        "The credits balance of bucket [{bucket}]{} does not fit a 64-bit integer.",
        exact.map_or_else(String::new, |exact| format!(" is [{exact}], which"))
    ))
}

/// An exact total over `buckets` (`None`: every bucket), narrowed.
///
/// # Errors
///
/// When it does not fit.
pub fn total(exact: i128, buckets: Option<&[String]>) -> Result<i64, Overflow> {
    narrow(exact).ok_or_else(|| total_overflow(buckets, Some(exact)))
}

/// The refusal of a total; `exact` is `None` when the driver refused the sum itself.
#[must_use]
pub fn total_overflow(buckets: Option<&[String]>, exact: Option<i128>) -> Overflow {
    let across = buckets.map_or_else(
        || "every bucket".to_owned(),
        |buckets| format!("buckets [{}]", buckets.join(", ")),
    );
    Overflow(format!(
        "The credits total across {across}{} does not fit a 64-bit integer.",
        exact.map_or_else(String::new, |exact| format!(" is [{exact}], which"))
    ))
}

/// The credits held in `bucket`, narrowed.
///
/// # Errors
///
/// When the held amounts do not add up to an `i64`.
pub fn held(exact: i128, bucket: &str) -> Result<i64, Overflow> {
    narrow(exact).ok_or_else(|| {
        Overflow(format!(
            "The credits held in bucket [{bucket}] add up to [{exact}], which does not fit a 64-bit integer."
        ))
    })
}

/// A driver's sum as an exact integer: `"250"`, or a `numeric` sum such as `"250.00"`
/// (truncated to its integer part, as the PHP `Int64::toInt` does).
#[must_use]
pub fn parse_exact(text: &str) -> Option<i128> {
    let integer = text.split('.').next().unwrap_or(text);
    let integer = if integer.is_empty() || integer == "-" {
        "0"
    } else {
        integer
    };
    integer.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_text_is_truncated() {
        assert_eq!(parse_exact("250"), Some(250));
        assert_eq!(parse_exact("-250.00"), Some(-250));
        assert_eq!(parse_exact("18446744073709551614"), Some(18_446_744_073_709_551_614));
        assert_eq!(parse_exact("x"), None);
    }
}
