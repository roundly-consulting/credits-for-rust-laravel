use money_for_rust_laravel::RoundingMode;
use money_for_rust_laravel::minor_units;

use crate::config::CreditsConfig;
use crate::error::Result;

/// Formats an integer minor-unit amount as a locale-free plain decimal string.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormatCredits;

impl FormatCredits {
    /// `amount` read at `stored_scale` (`CREDITS_SCALE` unless given; a currency bucket passes
    /// its exponent) and rendered at `scale` (the stored scale unless given; a negative scale is
    /// 0), rounding once with `rounding` (`CREDITS_ROUNDING` unless given) when digits are
    /// dropped. Exact at every size: `i64::MAX` at six places is
    /// `"9223372036854775807.000000"`. No separators, no locale.
    ///
    /// # Errors
    ///
    /// A scale above money's limit.
    pub fn execute(
        &self,
        amount: i64,
        scale: Option<i64>,
        rounding: Option<RoundingMode>,
        stored_scale: Option<u32>,
    ) -> Result<String> {
        let config = CreditsConfig::current();
        let stored = stored_scale.unwrap_or_else(|| u32::try_from(config.scale.get()).unwrap_or(0));
        let display = u32::try_from(scale.unwrap_or(i64::from(stored)).max(0)).unwrap_or(u32::MAX);
        let mode = rounding.unwrap_or(config.rounding);
        let rescaled = minor_units::rescale(amount, stored, display, mode)?;
        Ok(minor_units::to_decimal(rescaled, display, false)?)
    }
}
