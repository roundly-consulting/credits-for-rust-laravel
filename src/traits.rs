//! The host-model traits: `impl HasCredits for User {}` gives the model the PHP trait's
//! methods; `impl HasCreditParent for Team` names a team's parent budget. Every call goes
//! through [`credits()`](crate::credits), so a fake records it.

use std::future::Future;

use laravel::db::Builder;
use laravel::model::Model;
use laravel::time::Timestamp;
use money_for_rust_laravel::{Currency, Money, RoundingMode};
use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};

use crate::data::{CreditResetResult, Period};
use crate::error::Result;
use crate::handle::{CreditsScope, credits, credits_for};
use crate::models::{Credit, CreditHold};

/// A credit owner (the PHP `Creditable` + `HasCredits`): shorthand for
/// [`credits_for(&ModelRef::of(self))`](crate::credits_for).
pub trait HasCredits: Model<Key: Into<RefKey>> {
    /// This owner's credits in the default bucket; narrow with `.bucket(..)`.
    fn credit_scope(&self) -> CreditsScope {
        credits_for(ModelRef::of(self))
    }

    /// This owner's live ledger rows (the PHP `credits()` relation).
    ///
    /// # Errors
    ///
    /// A non-integer key.
    fn credit_rows(&self) -> Result<Builder<Credit>> {
        Credit::of(&ModelRef::of(self))
    }

    /// One bucket's balance (the default unless named), optionally as of `at`.
    fn credits_balance(&self, at: Option<Timestamp>, bucket: Option<&str>) -> impl Future<Output = Result<i64>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket);
        async move { scope.balance(at).await }
    }

    /// Whether a bucket's balance covers `amount`.
    fn has_credits(
        &self,
        amount: i64,
        at: Option<Timestamp>,
        bucket: Option<&str>,
    ) -> impl Future<Output = Result<bool>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket);
        async move { scope.has(amount, at).await }
    }

    /// The balance summed across several named buckets (names de-duplicated; none is zero).
    fn credits_balance_for_buckets(
        &self,
        buckets: &[&str],
        at: Option<Timestamp>,
    ) -> impl Future<Output = Result<i64>> + Send {
        let view = self.credit_scope().buckets(buckets.iter().copied());
        async move { view.balance(at).await }
    }

    /// The balance summed across every bucket this owner has.
    fn total_credits_balance(&self, at: Option<Timestamp>) -> impl Future<Output = Result<i64>> + Send {
        let scope = self.credit_scope();
        async move { scope.total(at).await }
    }

    /// Formats any integer minor-unit amount at `CREDITS_SCALE` (the PHP `displayCredits()`).
    fn display_credits(
        &self,
        amount: i64,
        scale: Option<i64>,
        rounding: Option<RoundingMode>,
    ) -> impl Future<Output = Result<String>> + Send {
        async move { credits().await?.format(amount, scale, rounding, None) }
    }

    /// Formats a bucket's balance as a plain decimal string; a denominated bucket is read at its
    /// currency exponent.
    fn display_credits_balance(
        &self,
        bucket: Option<&str>,
        scale: Option<i64>,
        rounding: Option<RoundingMode>,
        at: Option<Timestamp>,
    ) -> impl Future<Output = Result<String>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket);
        async move { scope.format(scale, rounding, at).await }
    }

    /// The currency a bucket is denominated in, or `None` for plain credits.
    fn credits_currency(&self, bucket: Option<&str>) -> impl Future<Output = Result<Option<Currency>>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket);
        async move { scope.currency().await }
    }

    /// A denominated bucket's balance as money of its currency.
    fn credits_balance_money(
        &self,
        bucket: Option<&str>,
        at: Option<Timestamp>,
    ) -> impl Future<Output = Result<Money>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket);
        async move { scope.money(at).await }
    }

    /// Credits (positive) or debits (negative) a denominated bucket by money of its currency.
    fn modify_credits_money(
        &self,
        amount: Money,
        description: Option<&str>,
        allow_overdraft: bool,
        bucket: Option<&str>,
    ) -> impl Future<Output = Result<Credit>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket).allow_overdraft(allow_overdraft);
        let description = description.map(str::to_owned);
        async move { scope.modify_money(&amount, description.as_deref(), None).await }
    }

    /// A denominated bucket's balance formatted by money's locale formatter (`€10.50`).
    fn format_credits_balance(
        &self,
        bucket: Option<&str>,
        locale: Option<&str>,
    ) -> impl Future<Output = Result<String>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket);
        let locale = locale.map(str::to_owned);
        async move { scope.format_money(locale.as_deref()).await }
    }

    /// Applies a signed change to a bucket.
    fn modify_credits(
        &self,
        amount: i64,
        description: Option<&str>,
        allow_overdraft: bool,
        bucket: Option<&str>,
    ) -> impl Future<Output = Result<Credit>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket).allow_overdraft(allow_overdraft);
        let description = description.map(str::to_owned);
        async move { scope.modify(amount, description.as_deref(), None).await }
    }

    /// Sets a bucket to exactly `amount`; `None` when it already matches.
    fn set_credits_to(
        &self,
        amount: i64,
        description: Option<&str>,
        allow_overdraft: bool,
        bucket: Option<&str>,
    ) -> impl Future<Output = Result<Option<Credit>>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket).allow_overdraft(allow_overdraft);
        let description = description.map(str::to_owned);
        async move { scope.set_to(amount, description.as_deref(), None).await }
    }

    /// What a bucket can spend now.
    fn available_credits(&self, bucket: Option<&str>) -> impl Future<Output = Result<i64>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket);
        async move { scope.available().await }
    }

    /// The credits a bucket's active holds reserve.
    fn held_credits(&self, bucket: Option<&str>) -> impl Future<Output = Result<i64>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket);
        async move { scope.held().await }
    }

    /// Whether a bucket's available balance covers `amount`.
    fn has_available_credits(&self, amount: i64, bucket: Option<&str>) -> impl Future<Output = Result<bool>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket);
        async move { scope.has_available(amount).await }
    }

    /// Reserves `amount` in a bucket.
    fn hold_credits(
        &self,
        amount: i64,
        expires_at: Option<Timestamp>,
        description: Option<&str>,
        bucket: Option<&str>,
    ) -> impl Future<Output = Result<CreditHold>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket);
        let description = description.map(str::to_owned);
        async move { scope.hold(amount, expires_at, description.as_deref(), None).await }
    }

    /// Resets a bucket to `to` once per period.
    fn reset_credits(
        &self,
        period: impl Into<Period>,
        to: i64,
        bucket: Option<&str>,
    ) -> impl Future<Output = Result<CreditResetResult>> + Send {
        let scope = in_bucket(self.credit_scope(), bucket);
        let period = period.into();
        async move { scope.reset(period, to, None, None).await }
    }
}

/// A host model that sits inside another credit owner (a person in a team in a company): its
/// spending also counts against, and is capped by, every ancestor's balance in the same bucket
/// while `CREDITS_PARENTS` is on. Register it with
/// [`CreditsServiceProvider::parents_of`](crate::CreditsServiceProvider::parents_of).
pub trait HasCreditParent: HasCredits {
    /// The parent owner, or `None` at the top of the chain.
    fn credit_parent(&self) -> impl Future<Output = laravel::Result<Option<ModelRef>>> + Send;
}

fn in_bucket(scope: CreditsScope, bucket: Option<&str>) -> CreditsScope {
    match bucket {
        Some(bucket) => scope.bucket(bucket),
        None => scope,
    }
}
