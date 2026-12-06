//! The `credits:*` console commands, with the PHP twin's names, options and output.

use laravel::console::{Console, command};
use laravel::db::{self, FromRow, col};
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::data::Period;
use crate::enums::ResetPeriod;
use crate::error::CreditsError;
use crate::handle::credits_for;
use crate::keys::{self, HostKey};
use crate::provider::Modifiable;
use crate::resets;

/// Mark credit holds past their expiry as expired.
#[command("credits:expire-holds")]
pub async fn expire_holds(console: &mut Console) -> laravel::Result<u8> {
    if !crate::CreditsConfig::current().holds_enabled {
        console.info("Credit holds are disabled; nothing to expire.");
        return Ok(0);
    }
    let expired = crate::credits().await?.expire_holds(None).await?;
    console.info(format!(
        "Expired {expired} {}.",
        if expired == 1 { "hold" } else { "holds" }
    ));
    Ok(0)
}

/// Modify credits on the owners the registered resolvers yield.
#[command("credits:modify")]
pub async fn modify(
    /// The credit amount to apply: a non-zero integer, negative to deduct (required).
    #[arg(long, allow_hyphen_values = true)]
    amount: Option<String>,
    /// An optional human-readable description.
    #[arg(long)]
    description: Option<String>,
    /// The named bucket to apply the change to (defaults to the configured bucket).
    #[arg(long)]
    bucket: Option<String>,
    /// Permit deductions that drive the balance below the minimum balance.
    #[arg(long)]
    allow_overdraft: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    // Required, and never 0; checked before any resolver runs.
    let Some(amount) = amount else {
        console.error("The --amount option is required.");
        return Ok(1);
    };
    let Some(amount) = integer(&amount) else {
        console.error("The --amount option must be an integer.");
        return Ok(1);
    };
    if amount == 0 {
        console.error("The --amount option must not be 0.");
        return Ok(1);
    }
    let bucket = bucket.filter(|bucket| !bucket.is_empty());
    let (mut count, mut refused) = (0_u64, 0_u64);
    for owner in Modifiable::owners().await? {
        let mut scope = credits_for(owner.clone()).allow_overdraft(allow_overdraft);
        if let Some(bucket) = &bucket {
            scope = scope.bucket(bucket.clone());
        }
        let meta = serde_json::json!({ "info": "Credits modified by credits:modify command." });
        match scope.modify(amount, description.as_deref(), Some(meta)).await {
            Ok(_) => count += 1,
            Err(error @ CreditsError::InsufficientCredits { .. }) => {
                refused += 1;
                console.warn(format!("Refused {} #{}: {error}", owner.kind, owner.id));
            }
            Err(error) => return Err(error.into()),
        }
    }
    console.info(format!(
        "Modified credits on {count} {}.",
        if count == 1 { "entity" } else { "entities" }
    ));
    if refused > 0 {
        console.error(format!(
            "Refused {refused} {} with insufficient credits.",
            if refused == 1 { "entity" } else { "entities" }
        ));
        return Ok(1);
    }
    Ok(0)
}

/// Reset credit buckets to a balance, once per period.
#[command("credits:reset")]
#[allow(clippy::too_many_arguments, reason = "one parameter per PHP option")]
pub async fn reset(
    /// The buckets to reset.
    #[arg(required = true)]
    bucket: Vec<String>,
    /// daily, weekly, monthly or yearly: the period each owner's bucket is reset once in.
    #[arg(long, default_value = "monthly")]
    period: String,
    /// An explicit period key instead of --period (e.g. 2026-11).
    #[arg(long)]
    key: Option<String>,
    /// The balance to reset each bucket to.
    #[arg(long, default_value = "0", allow_hyphen_values = true)]
    to: String,
    /// The time zone the period is read in (defaults to the application's).
    #[arg(long)]
    timezone: Option<String>,
    /// An optional description for the delta rows.
    #[arg(long)]
    description: Option<String>,
    /// Reset even when held credits would take the available balance below the minimum.
    #[arg(long)]
    allow_overdraft: bool,
    /// Reset the owners the registered resolvers yield, instead of every owner with rows in the bucket.
    #[arg(long)]
    resolvers: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let key = match period_key(key.as_deref(), &period, timezone.as_deref()) {
        Ok(key) => key,
        Err(message) => {
            console.error(message);
            return Ok(1);
        }
    };
    let Some(to) = integer(&to) else {
        console.error("The --to option must be an integer.");
        return Ok(1);
    };
    let mut buckets: Vec<String> = Vec::new();
    for name in bucket {
        if !name.is_empty() && !buckets.contains(&name) {
            buckets.push(name);
        }
    }
    let (mut done, mut skipped, mut refused) = (0_u64, 0_u64, 0_u64);
    for bucket in &buckets {
        let owners = if resolvers {
            Modifiable::owners().await?
        } else {
            holders(bucket).await?
        };
        for owner in owners {
            let scope = credits_for(owner.clone())
                .bucket(bucket.clone())
                .allow_overdraft(allow_overdraft);
            match scope
                .reset(Period::Key(key.clone()), to, description.as_deref(), None)
                .await
            {
                Ok(result) if result.reset => done += 1,
                Ok(_) => skipped += 1,
                Err(error @ CreditsError::InsufficientCredits { .. }) => {
                    refused += 1;
                    console.warn(format!("Refused {} #{} [{bucket}]: {error}", owner.kind, owner.id));
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
    console.info(format!("Reset {done}, already reset in period [{key}] {skipped}."));
    if refused > 0 {
        console.error(format!("Refused {refused} with insufficient credits."));
        return Ok(1);
    }
    Ok(0)
}

/// The period key: the explicit `--key`, else `--period` read now in `--timezone`.
fn period_key(key: Option<&str>, period: &str, timezone: Option<&str>) -> Result<String, String> {
    let now = laravel::now();
    if let Some(key) = key.filter(|key| !key.is_empty()) {
        return resets::key(&Period::Key(key.to_owned()), &now).map_err(|error| error.to_string());
    }
    let Some(period) = ResetPeriod::from_value(period) else {
        return Err("The --period option must be one of: daily, weekly, monthly, yearly.".to_owned());
    };
    let now = match timezone.filter(|zone| !zone.is_empty()) {
        Some(zone) => now.in_tz(zone).map_err(|error| error.to_string())?,
        None => now,
    };
    Ok(period.key(&now))
}

/// An integer option: digits with an optional leading minus, within 64 bits.
fn integer(value: &str) -> Option<i64> {
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let parsed: i64 = value.parse().ok()?;
    // PHP's `(string) (int) $value === $value`: no leading zeros, no `-0`.
    (parsed.to_string() == value).then_some(parsed)
}

#[derive(FromRow)]
struct Holder {
    creditable_type: String,
    creditable_id: HostKey,
}

/// Every owner with a live ledger row in `bucket`, by morph pair, in pages of 500.
async fn holders(bucket: &str) -> laravel::Result<Vec<ModelRef>> {
    let mut owners = Vec::new();
    let mut offset = 0;
    loop {
        let page: Vec<Holder> = db::table("credits")
            .select(["creditable_type", "creditable_id"])
            .distinct()
            .filter(col("bucket").eq(bucket.to_owned()))
            .filter(col("deleted_at").is_null())
            .order_by("creditable_type")
            .order_by("creditable_id")
            .limit(500)
            .offset(offset)
            .get()
            .await?;
        let size = page.len();
        owners.extend(
            page.into_iter()
                .map(|row| ModelRef::new(row.creditable_type, keys::to_ref(&row.creditable_id))),
        );
        if size < 500 {
            return Ok(owners);
        }
        offset += 500;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_follow_the_php_round_trip() {
        assert_eq!(integer("5"), Some(5));
        assert_eq!(integer("-5"), Some(-5));
        assert_eq!(integer("05"), None);
        assert_eq!(integer("-0"), None);
        assert_eq!(integer("1.5"), None);
        assert_eq!(integer(""), None);
        assert_eq!(integer("99999999999999999999"), None);
    }
}
