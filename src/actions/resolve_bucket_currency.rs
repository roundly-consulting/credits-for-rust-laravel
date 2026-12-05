use money_for_rust_laravel::Currency;

use crate::config::CreditsConfig;
use crate::error::Result;

/// The currency a bucket is denominated in (`CREDITS_CURRENCIES`), or `None` for plain credits.
/// Resolved against money's registry on every call, so a custom currency the host registers
/// is found.
#[derive(Debug, Clone, Copy, Default)]
pub struct ResolveBucketCurrency;

impl ResolveBucketCurrency {
    /// The currency of `bucket` (the default bucket when `None`).
    ///
    /// # Errors
    ///
    /// A malformed `CREDITS_CURRENCIES` entry, or a code money doesn't know.
    pub fn execute(&self, bucket: Option<&str>) -> Result<Option<Currency>> {
        let config = CreditsConfig::current();
        config.currency(&config.resolve(bucket))
    }
}
