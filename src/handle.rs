//! The facade stand-in and the one-owner scope: `credits()`, `credits_for(&user)`.

use laravel::container::Inject;
use laravel::time::Timestamp;
use money_for_rust_laravel::{Currency, CurrencyMismatch, Money, MoneyError, RoundingMode};
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::config::CreditsConfig;
use crate::contract::CreditsApi;
use crate::data::{
    CaptureHold, CreditChange, CreditResetResult, CreditsAvailability, HoldCredits, Period, ResetCredits, SetCredits,
};
use crate::error::{CreditsError, InvalidArgument, Result};
use crate::models::{Credit, CreditHold};

/// The application's credits API (the PHP `Credits` facade): the manager, or the fake a test
/// swapped in.
///
/// # Errors
///
/// Outside a running application, or when the provider isn't registered.
pub async fn credits() -> Result<Inject<dyn CreditsApi>> {
    // `laravel::resolve` panics outside an application context; this is an error instead.
    if laravel::context::Context::current().is_none() {
        return Err(CreditsError::Framework(laravel::Error::msg(
            "The credits API needs a running application.",
        )));
    }
    Ok(laravel::resolve::<dyn CreditsApi>().await?)
}

/// One owner's credits in the default bucket (the PHP `Credits::for($owner)`); narrow with
/// [`bucket`](CreditsScope::bucket), relax with [`allow_overdraft`](CreditsScope::allow_overdraft).
#[must_use]
pub fn credits_for(owner: impl Into<ModelRef>) -> CreditsScope {
    CreditsScope {
        owner: owner.into(),
        bucket: None,
        allow_overdraft: false,
        also_within: Vec::new(),
    }
}

/// One owner's credits in one bucket. Immutable: each narrowing returns a new scope. Every read
/// and write goes through [`credits()`], so a fake records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditsScope {
    owner: ModelRef,
    bucket: Option<String>,
    allow_overdraft: bool,
    also_within: Vec<ModelRef>,
}

impl CreditsScope {
    /// The owner.
    #[must_use]
    pub fn owner(&self) -> &ModelRef {
        &self.owner
    }

    /// The same owner, in `bucket`.
    #[must_use]
    pub fn bucket(mut self, bucket: impl Into<String>) -> Self {
        self.bucket = Some(bucket.into());
        self
    }

    /// A read-only view summing several of this owner's buckets.
    #[must_use]
    pub fn buckets<I, S>(&self, buckets: I) -> CreditBuckets
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        CreditBuckets {
            owner: self.owner.clone(),
            buckets: buckets.into_iter().map(Into::into).collect(),
        }
    }

    /// The same scope, allowed (or no longer allowed) to take the balance below the minimum.
    #[must_use]
    pub fn allow_overdraft(mut self, allow: bool) -> Self {
        self.allow_overdraft = allow;
        self
    }

    /// The same scope, whose debits and holds must also fit these extra ceilings (an AI agent's
    /// own budget beside the person's chain of parents) and are written on them too.
    #[must_use]
    pub fn also_within(mut self, owners: impl IntoIterator<Item = ModelRef>) -> Self {
        self.also_within.extend(owners);
        self
    }

    /// The balance, optionally as of `at`.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::balance`].
    pub async fn balance(&self, at: Option<Timestamp>) -> Result<i64> {
        credits().await?.balance(&self.owner, self.bucket.as_deref(), at).await
    }

    /// Whether the balance covers `amount`.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::balance`].
    pub async fn has(&self, amount: i64, at: Option<Timestamp>) -> Result<bool> {
        Ok(self.balance(at).await? >= amount)
    }

    /// The balance summed across every bucket this owner has, whichever bucket is scoped.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::total`].
    pub async fn total(&self, at: Option<Timestamp>) -> Result<i64> {
        credits().await?.total(&self.owner, None, at).await
    }

    /// Grants a non-negative amount.
    ///
    /// # Errors
    ///
    /// A negative amount, or as [`CreditsApi::modify`].
    pub async fn add(&self, amount: i64, description: Option<&str>, meta: Option<Value>) -> Result<Credit> {
        let amount = unsigned(amount, "add")?;
        self.modify(amount, description, meta).await
    }

    /// Takes a non-negative amount off the balance.
    ///
    /// # Errors
    ///
    /// A negative amount, or as [`CreditsApi::modify`].
    pub async fn deduct(&self, amount: i64, description: Option<&str>, meta: Option<Value>) -> Result<Credit> {
        let amount = unsigned(amount, "deduct")?;
        self.modify(-amount, description, meta).await
    }

    /// Applies a signed change: positive grants, negative deducts.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::modify`].
    pub async fn modify(&self, amount: i64, description: Option<&str>, meta: Option<Value>) -> Result<Credit> {
        let change = CreditChange {
            amount,
            description: description.map(str::to_owned),
            meta,
            allow_overdraft: self.allow_overdraft,
            bucket: self.bucket.clone(),
            also_within: self.also_within.clone(),
        };
        credits().await?.modify(&self.owner, change).await
    }

    /// Adjusts the balance to exactly `amount` with one delta row; `None` when it already
    /// matches.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::set_to`].
    pub async fn set_to(&self, amount: i64, description: Option<&str>, meta: Option<Value>) -> Result<Option<Credit>> {
        let set = SetCredits {
            amount,
            description: description.map(str::to_owned),
            meta,
            allow_overdraft: self.allow_overdraft,
            bucket: self.bucket.clone(),
        };
        credits().await?.set_to(&self.owner, set).await
    }

    /// The credits this bucket's active holds reserve; 0 while holds are off.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::held`].
    pub async fn held(&self) -> Result<i64> {
        credits().await?.held(&self.owner, self.bucket.as_deref()).await
    }

    /// What this bucket can spend now: the balance minus the held credits.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::available`].
    pub async fn available(&self) -> Result<i64> {
        credits().await?.available(&self.owner, self.bucket.as_deref()).await
    }

    /// What this bucket can spend within the owner's credit parents and extra ceilings.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::available_within`].
    pub async fn available_within(&self) -> Result<CreditsAvailability> {
        credits()
            .await?
            .available_within(&self.owner, self.bucket.as_deref(), &self.also_within)
            .await
    }

    /// Whether the available balance covers `amount`.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::available`].
    pub async fn has_available(&self, amount: i64) -> Result<bool> {
        Ok(self.available().await? >= amount)
    }

    /// Reserves `amount` in this bucket until it is captured, released or expires (at
    /// `expires_at`, else after `CREDITS_HOLD_EXPIRE_AFTER_MINUTES`, else never).
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::hold`].
    pub async fn hold(
        &self,
        amount: i64,
        expires_at: Option<Timestamp>,
        description: Option<&str>,
        meta: Option<Value>,
    ) -> Result<CreditHold> {
        let hold = HoldCredits {
            amount,
            expires_at,
            description: description.map(str::to_owned),
            meta,
            allow_overdraft: self.allow_overdraft,
            bucket: self.bucket.clone(),
            also_within: self.also_within.clone(),
        };
        credits().await?.hold(&self.owner, hold).await
    }

    /// Captures one of this owner's holds (whatever bucket it is in), in full or by `amount`;
    /// after [`allow_overdraft`](Self::allow_overdraft), by more than was held.
    ///
    /// # Errors
    ///
    /// [`CreditsError::ForeignHold`] for another owner's hold, or as [`CreditsApi::capture`].
    pub async fn capture(
        &self,
        hold: &mut CreditHold,
        amount: Option<i64>,
        description: Option<&str>,
        meta: Option<Value>,
    ) -> Result<Credit> {
        self.owned(hold)?;
        let capture = CaptureHold {
            amount,
            description: description.map(str::to_owned),
            meta,
            allow_overdraft: self.allow_overdraft,
        };
        credits().await?.capture(hold, capture).await
    }

    /// Releases one of this owner's holds.
    ///
    /// # Errors
    ///
    /// [`CreditsError::ForeignHold`] for another owner's hold, or as [`CreditsApi::release`].
    pub async fn release(&self, hold: &mut CreditHold) -> Result<()> {
        self.owned(hold)?;
        credits().await?.release(hold).await
    }

    /// Resets this bucket to `to` once per period; a second call in the same period writes
    /// nothing.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::reset`].
    pub async fn reset(
        &self,
        period: impl Into<Period>,
        to: i64,
        description: Option<&str>,
        meta: Option<Value>,
    ) -> Result<CreditResetResult> {
        let reset = ResetCredits {
            period: period.into(),
            to,
            bucket: self.bucket.clone(),
            description: description.map(str::to_owned),
            meta,
            allow_overdraft: self.allow_overdraft,
        };
        credits().await?.reset(&self.owner, reset).await
    }

    /// The currency this bucket is denominated in, or `None` for plain credits.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::currency`].
    pub async fn currency(&self) -> Result<Option<Currency>> {
        credits().await?.currency(self.bucket.as_deref())
    }

    /// A denominated bucket's balance as money of its currency.
    ///
    /// # Errors
    ///
    /// [`CreditsError::NotDenominated`] for a plain bucket, or as [`balance`](Self::balance).
    pub async fn money(&self, at: Option<Timestamp>) -> Result<Money> {
        let currency = self.denominated().await?;
        Ok(Money::of_minor(self.balance(at).await?, currency)?)
    }

    /// Grants non-negative money of the bucket's currency.
    ///
    /// # Errors
    ///
    /// A plain bucket, another currency, an amount past `i64`, or as [`add`](Self::add).
    pub async fn add_money(&self, amount: &Money, description: Option<&str>, meta: Option<Value>) -> Result<Credit> {
        let minor = self.minor(amount).await?;
        self.add(minor, description, meta).await
    }

    /// Takes non-negative money of the bucket's currency off the balance.
    ///
    /// # Errors
    ///
    /// A plain bucket, another currency, an amount past `i64`, or as [`deduct`](Self::deduct).
    pub async fn deduct_money(&self, amount: &Money, description: Option<&str>, meta: Option<Value>) -> Result<Credit> {
        let minor = self.minor(amount).await?;
        self.deduct(minor, description, meta).await
    }

    /// Applies signed money of the bucket's currency. Both checks (the currency, and that the
    /// amount fits the ledger) run before anything is written.
    ///
    /// # Errors
    ///
    /// A plain bucket, another currency, an amount past `i64`, or as [`modify`](Self::modify).
    pub async fn modify_money(&self, amount: &Money, description: Option<&str>, meta: Option<Value>) -> Result<Credit> {
        let minor = self.minor(amount).await?;
        self.modify(minor, description, meta).await
    }

    /// The balance as a locale-free plain decimal string. A denominated bucket is read at its
    /// currency exponent (and rendered there unless `scale` overrides it); every other bucket at
    /// `CREDITS_SCALE`.
    ///
    /// # Errors
    ///
    /// As [`balance`](Self::balance) and [`CreditsApi::format`].
    pub async fn format(
        &self,
        scale: Option<i64>,
        rounding: Option<RoundingMode>,
        at: Option<Timestamp>,
    ) -> Result<String> {
        let balance = self.balance(at).await?;
        let exponent = self.currency().await?.map(|currency| currency.exponent());
        credits().await?.format(balance, scale, rounding, exponent)
    }

    /// A denominated bucket's balance, formatted by money's locale formatter (`€10.50`), in
    /// `locale` or the configured one.
    ///
    /// # Errors
    ///
    /// A plain bucket, or as [`balance`](Self::balance).
    pub async fn format_money(&self, locale: Option<&str>) -> Result<String> {
        let money = self.money(None).await?;
        Ok(match locale {
            Some(locale) => money.format_in(locale)?,
            None => money.format()?,
        })
    }

    fn owned(&self, hold: &CreditHold) -> Result<()> {
        if hold.is_owned_by(&self.owner) {
            Ok(())
        } else {
            Err(CreditsError::ForeignHold { hold: hold.id })
        }
    }

    async fn denominated(&self) -> Result<Currency> {
        self.currency().await?.ok_or_else(|| CreditsError::NotDenominated {
            bucket: CreditsConfig::current().resolve(self.bucket.as_deref()),
        })
    }

    async fn minor(&self, amount: &Money) -> Result<i64> {
        let currency = self.denominated().await?;
        if amount.currency() != &currency {
            return Err(MoneyError::from(CurrencyMismatch::Between {
                code: amount.currency().code().to_owned(),
                exponent: amount.currency().exponent(),
                other_code: currency.code().to_owned(),
                other_exponent: currency.exponent(),
            })
            .into());
        }
        Ok(amount.minor_i64()?)
    }
}

/// A read-only view of several of one owner's buckets (`credits_for(&user).buckets([..])`).
/// There is no write here: a change always names exactly one bucket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditBuckets {
    owner: ModelRef,
    buckets: Vec<String>,
}

impl CreditBuckets {
    /// The balance summed across these buckets (names de-duplicated; none is zero).
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::total`].
    pub async fn balance(&self, at: Option<Timestamp>) -> Result<i64> {
        credits().await?.total(&self.owner, Some(&self.buckets), at).await
    }

    /// Whether the summed balance covers `amount`.
    ///
    /// # Errors
    ///
    /// As [`CreditsApi::total`].
    pub async fn has(&self, amount: i64, at: Option<Timestamp>) -> Result<bool> {
        Ok(self.balance(at).await? >= amount)
    }
}

fn unsigned(amount: i64, verb: &'static str) -> Result<i64> {
    if amount < 0 {
        return Err(InvalidArgument::Unsigned { verb, amount }.into());
    }
    Ok(amount)
}
