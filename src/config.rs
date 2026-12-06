//! The package settings (`CREDITS_*`).

use laravel::config::Section;
use laravel::context::Context;
use money_for_rust_laravel::{Currency, RoundingMode, currencies};
use package_toolkit_for_rust_laravel::config::{ConfigError, Ranged, ensure_one_of};

use crate::error::{CreditsError, Result};
use crate::keys;

/// The package's settings, read from the environment (the PHP twin's `config/credits.php`; the
/// PHP env names where the PHP config reads env). Hosts may also change them in code with
/// `config.section_mut::<CreditsConfig>()`. Every value is checked when the application boots,
/// so a typo stops the boot instead of quietly falling back; a blank value (`KEY=`) is not set
/// and takes the default.
// One switch per PHP setting.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, Section)]
pub struct CreditsConfig {
    /// Run the package migrations (`CREDITS_RUN_MIGRATIONS`); off when the host copies them.
    #[env("CREDITS_RUN_MIGRATIONS", default = true)]
    pub run_migrations: bool,

    /// The key type of the owners' `creditable_id` columns (`CREDITS_KEY_TYPE`): `bigint`,
    /// `uuid` or `ulid`. It must be the type this build stores ([`host_key_type`](crate::host_key_type)):
    /// `uuid` and `ulid` need the `uuid-keys` / `ulid-keys` feature.
    #[env("CREDITS_KEY_TYPE", default = "bigint")]
    pub key_type: String,

    /// The key type of the package's own rows, ledger rows and holds (`CREDITS_PRIMARY_KEY_TYPE`):
    /// `bigint`, `uuid` or `ulid`. It must be the type this build stores
    /// ([`primary_key_type`](crate::primary_key_type)): `uuid` and `ulid` need the `uuid-ids` /
    /// `ulid-ids` feature.
    #[env("CREDITS_PRIMARY_KEY_TYPE", default = "bigint")]
    pub primary_key_type: String,

    /// Let every debit take the balance below the minimum (`CREDITS_ALLOW_OVERDRAFT`). A single
    /// call can always opt in with `allow_overdraft`.
    #[env("CREDITS_ALLOW_OVERDRAFT", default = false)]
    pub allow_overdraft: bool,

    /// The floor a guarded debit may not cross (`CREDITS_MINIMUM_BALANCE`).
    #[env("CREDITS_MINIMUM_BALANCE", default = 0)]
    pub minimum_balance: i64,

    /// The bucket a call without one reads and writes (`CREDITS_DEFAULT_BUCKET`).
    #[env("CREDITS_DEFAULT_BUCKET", default = "default")]
    pub default_bucket: String,

    /// Decimal places of the stored minor units for display (`CREDITS_SCALE`, 0–36). Only the
    /// display helpers read it; a currency bucket uses its currency's exponent instead.
    #[env("CREDITS_SCALE", default = "0")]
    pub scale: Ranged<0, 36>,

    /// How the display helpers round when they drop digits (`CREDITS_ROUNDING`).
    #[env("CREDITS_ROUNDING", default = RoundingMode::HalfAwayFromZero)]
    pub rounding: RoundingMode,

    /// Currency-denominated buckets (`CREDITS_CURRENCIES`): `bucket:CODE` pairs, comma
    /// separated (`store_credit:EUR,points:PTS`). Codes are looked up in money's registry.
    #[env("CREDITS_CURRENCIES", separator = ",")]
    pub currencies: Vec<String>,

    /// Holds (reservations) are switched on (`CREDITS_HOLDS`).
    #[env("CREDITS_HOLDS", default = false)]
    pub holds_enabled: bool,

    /// The lifetime of a hold without its own expiry, in minutes
    /// (`CREDITS_HOLD_EXPIRE_AFTER_MINUTES`); unset or 0 means such holds never expire.
    #[env("CREDITS_HOLD_EXPIRE_AFTER_MINUTES")]
    pub hold_expire_after_minutes: Option<u32>,

    /// Owners may have credit parents whose balances cap theirs (`CREDITS_PARENTS`).
    #[env("CREDITS_PARENTS", default = false)]
    pub parents_enabled: bool,

    /// How many ancestors a chain may have (`CREDITS_PARENTS_MAX_DEPTH`, 1–64).
    #[env("CREDITS_PARENTS_MAX_DEPTH", default = "8")]
    pub parents_max_depth: Ranged<1, 64>,
}

impl CreditsConfig {
    /// The settings of the running application; the defaults outside one (a unit test, a raw
    /// Tokio task), never a panic.
    #[must_use]
    pub fn current() -> Self {
        Context::current()
            .and_then(|_| laravel::config().get::<Self>().cloned())
            .unwrap_or_default()
    }

    /// The bucket a call without one uses: [`default_bucket`](Self::default_bucket), `default`
    /// when blank.
    #[must_use]
    pub fn bucket(&self) -> String {
        let bucket = self.default_bucket.trim();
        if bucket.is_empty() {
            "default".to_owned()
        } else {
            self.default_bucket.clone()
        }
    }

    /// `bucket`, or the default bucket.
    #[must_use]
    pub fn resolve(&self, bucket: Option<&str>) -> String {
        bucket.map_or_else(|| self.bucket(), str::to_owned)
    }

    /// The hold lifetime in minutes, `None` when holds without an expiry never expire.
    #[must_use]
    pub fn hold_lifetime(&self) -> Option<u32> {
        self.hold_expire_after_minutes.filter(|minutes| *minutes > 0)
    }

    /// The currency code `bucket` is denominated in, as configured; `None` for plain credits.
    ///
    /// # Errors
    ///
    /// [`CreditsError::InvalidConfiguration`] for an entry that isn't `bucket:CODE`.
    pub fn currency_code(&self, bucket: &str) -> Result<Option<String>> {
        for entry in &self.currencies {
            if entry.trim().is_empty() {
                continue;
            }
            let Some((name, code)) = entry.split_once(':') else {
                return Err(ConfigError::invalid("credits.currencies", entry, "bucket:CODE pairs").into());
            };
            if name.trim() == bucket {
                let code = code.trim();
                return Ok((!code.is_empty()).then(|| code.to_owned()));
            }
        }
        Ok(None)
    }

    /// The currency `bucket` is denominated in, resolved in money's registry on every call, so a
    /// custom currency registered while the application was configured is found.
    ///
    /// # Errors
    ///
    /// A malformed entry, or a code money doesn't know.
    pub fn currency(&self, bucket: &str) -> Result<Option<Currency>> {
        match self.currency_code(bucket)? {
            Some(code) => Ok(Some(Currency::of(&code)?)),
            None => Ok(None),
        }
    }

    /// Checks the settings together, as the PHP twin's strict readers do one by one.
    ///
    /// # Errors
    ///
    /// The first problem: a key type other than the one this build stores (for the owners or
    /// for the package's own rows), or a currency entry that isn't `bucket:CODE` with a
    /// registered code.
    pub fn validate(&self) -> Result<()> {
        compiled_key_type(
            "credits.key_type",
            &self.key_type,
            keys::host_key_type(),
            "uuid-keys` or `ulid-keys",
        )?;
        compiled_key_type(
            "credits.primary_key_type",
            &self.primary_key_type,
            keys::primary_key_type(),
            "uuid-ids` or `ulid-ids",
        )?;
        for entry in &self.currencies {
            if entry.trim().is_empty() {
                continue;
            }
            let Some((bucket, code)) = entry.split_once(':') else {
                return Err(ConfigError::invalid("credits.currencies", entry, "bucket:CODE pairs").into());
            };
            if !code.trim().is_empty() && currencies().find(code.trim()).is_none() {
                return Err(ConfigError::invalid(
                    format!("credits.currencies.{}", bucket.trim()),
                    code.trim(),
                    "a registered currency code",
                )
                .into());
            }
        }
        Ok(())
    }

    /// `ENABLED (max depth 8)` or `DISABLED`: the PHP `about` row for parents.
    #[must_use]
    pub fn describe_parents(&self) -> String {
        if self.parents_enabled {
            format!("ENABLED (max depth {})", self.parents_max_depth.get())
        } else {
            "DISABLED".to_owned()
        }
    }
}

/// `value` (blank: `bigint`) is a key type, and the one this build stores.
fn compiled_key_type(key: &str, value: &str, compiled: &str, features: &str) -> Result<()> {
    let given = blank_or(value, "bigint");
    ensure_one_of(key, &given, &["bigint", "uuid", "ulid"])?;
    if given != compiled {
        return Err(ConfigError::invalid(
            key,
            value,
            format!("expected {compiled}, the type this build stores (enable the `{features}` feature for another)"),
        )
        .into());
    }
    Ok(())
}

/// `value`, lower-cased, or `default` when it is blank.
fn blank_or(value: &str, default: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        default.to_owned()
    } else {
        value.to_ascii_lowercase()
    }
}

impl From<ConfigError> for CreditsError {
    fn from(error: ConfigError) -> Self {
        Self::InvalidConfiguration(error)
    }
}
