//! The recording double tests swap in for the manager.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use laravel::config::database::Database;
use laravel::context::Context;
use laravel::time::Timestamp;
use money_for_rust_laravel::{Currency, RoundingMode};
use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::json;

use crate::contract::CreditsApi;
use crate::data::{
    CaptureHold, CreditChange, CreditResetResult, CreditsAvailability, HoldCredits, ResetCredits, SetCredits,
};
use crate::enums::CreditHoldStatus;
use crate::error::{CreditsError, Result};
use crate::guard;
use crate::holds;
use crate::keys::{self, CreditId};
use crate::ledger;
use crate::manager::CreditsManager;
use crate::models::{Credit, CreditHold};
use crate::owner::{CreditLevel, CreditParents, ParentResolver, owner_key};
use crate::resets;

/// `at` as the real ledger compares it: truncated to the default connection's time precision
/// (`DB_TIME_PRECISION`, microseconds by default), as a model's `created_at` and a bound `at` are.
fn stored(at: Timestamp) -> Timestamp {
    let precision = Context::current()
        .and_then(|_| laravel::config().get::<Database>().cloned())
        .and_then(|database| {
            database
                .connections
                .get(&database.default)
                .map(|connection| connection.time_precision)
        })
        .unwrap_or(6)
        .min(9);
    let step = 10_i128.pow(9 - u32::from(precision));
    let nanos = at.as_nanosecond();
    Timestamp::from_nanosecond(nanos - nanos.rem_euclid(step)).unwrap_or(at)
}

/// What the fake recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    /// A grant (a change of zero or more).
    Added,
    /// A deduction.
    Deducted,
    /// A `set_to` (even one that already matched).
    Set,
    /// A hold, per level.
    Held,
    /// A capture, per level.
    Captured,
    /// A release, per level.
    Released,
    /// A reset that ran.
    Reset,
}

#[derive(Debug, Clone)]
struct Entry {
    kind: Recorded,
    owner: ModelRef,
    amount: i64,
    bucket: String,
    period: Option<String>,
}

#[derive(Debug, Clone)]
struct TrackedHold {
    hold: CreditHold,
    owner: ModelRef,
    /// A saved hold the fake resolved: its row still reads as held in the database.
    real: bool,
    /// On an ancestor's level of a fake hold: the key of the hold the call made.
    origin: Option<CreditId>,
}

#[derive(Debug, Clone)]
struct Pending {
    owner: ModelRef,
    bucket: String,
    amount: i64,
    at: Timestamp,
}

#[derive(Debug, Default)]
struct State {
    recorded: Vec<Entry>,
    holds: Vec<TrackedHold>,
    resets: HashSet<String>,
    ledger: Vec<Pending>,
    next_key: i64,
}

impl State {
    /// A key for an unsaved row the fake made: negative, so it never names a saved row (a
    /// fresh ULID / UUID on a string-id build).
    fn key(&mut self) -> CreditId {
        keys::unsaved_id(&mut self.next_key)
    }
}

/// The recording double for [`CreditsApi`] (the PHP `CreditsFake`). It writes no ledger row and
/// dispatches no event, and records every change made through [`credits()`](crate::credits),
/// the scope or the [`HasCredits`](crate::HasCredits) trait.
///
/// Changes land in an in-memory ledger, and balances add it to the owner's real rows, so a grant
/// on the fake can be spent on the fake. The overdraft guard and the ledger's `i64` bound still
/// apply, worded the same; a refused change is not recorded. Holds work the same way (kept in
/// memory with negative keys), resets are idempotent per period in memory and against the
/// markers already saved, and credit parents are walked as the real ledger walks them.
///
/// ```ignore
/// let fake = Arc::new(CreditsFake::default());
/// app.swap_as(fake.clone() as Arc<dyn CreditsApi>);
/// // … run the code under test …
/// fake.assert_deducted(&user, Some(30), None);
/// ```
#[derive(Debug, Default)]
pub struct CreditsFake {
    state: Mutex<State>,
}

impl CreditsFake {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record(&self, kind: Recorded, owner: &ModelRef, amount: i64, bucket: &str, period: Option<String>) {
        self.state().recorded.push(Entry {
            kind,
            owner: owner.clone(),
            amount,
            bucket: bucket.to_owned(),
            period,
        });
    }

    fn pending(&self, owner: &ModelRef, at: Option<Timestamp>, in_bucket: impl Fn(&str) -> bool) -> Vec<i64> {
        let up_to = at.map(stored);
        self.state()
            .ledger
            .iter()
            .filter(|row| &row.owner == owner && in_bucket(&row.bucket) && up_to.is_none_or(|up_to| row.at <= up_to))
            .map(|row| row.amount)
            .collect()
    }

    async fn levels(&self, owner: &ModelRef, also_within: &[ModelRef]) -> Result<Vec<CreditLevel>> {
        CreditParents::current().await.levels(owner, also_within).await
    }

    /// Checks every level, then applies the change to each.
    async fn apply_chain(&self, owner: &ModelRef, levels: &[CreditLevel], change: &CreditChange) -> Result<Credit> {
        let bucket = change.resolved_bucket();
        for level in levels {
            let balance = self.balance(&level.owner, Some(&bucket), None).await?;
            if guard::applies(change.amount, change.allow_overdraft) {
                let held = self.held(&level.owner, Some(&bucket)).await?;
                guard::check(
                    &level.owner,
                    ledger::available(balance, held, &bucket)?,
                    change.amount,
                    change.allow_overdraft,
                    Some(owner),
                    level.ceiling,
                )?;
            }
            ledger::balance_after(balance, change.amount, &bucket)?;
        }
        let mut first = None;
        for level in levels {
            let applied = CreditChange {
                allow_overdraft: true,
                also_within: Vec::new(),
                ..change.clone()
            };
            let credit = self.apply(&level.owner, &applied).await?;
            first.get_or_insert(credit);
        }
        first.ok_or_else(|| CreditsError::Framework(laravel::Error::msg("a change always has the owner's level")))
    }

    /// Applies one change to one owner's in-memory ledger.
    async fn apply(&self, owner: &ModelRef, change: &CreditChange) -> Result<Credit> {
        let bucket = change.resolved_bucket();
        let balance = self.balance(owner, Some(&bucket), None).await?;
        if guard::applies(change.amount, change.allow_overdraft) {
            let held = self.held(owner, Some(&bucket)).await?;
            guard::check(
                owner,
                ledger::available(balance, held, &bucket)?,
                change.amount,
                change.allow_overdraft,
                None,
                false,
            )?;
        }
        ledger::balance_after(balance, change.amount, &bucket)?;
        let at = stored(holds::now());
        let mut state = self.state();
        state.ledger.push(Pending {
            owner: owner.clone(),
            bucket: bucket.clone(),
            amount: change.amount,
            at,
        });
        Ok(Credit {
            id: state.key(),
            creditable_type: owner.kind.clone(),
            creditable_id: owner_key(owner)?,
            bucket,
            amount: change.amount,
            description: change.description.clone(),
            meta: change.meta.clone(),
            created_at: Some(at),
            updated_at: Some(at),
            deleted_at: None,
            __connection: laravel::model::__Connection::default(),
        })
    }

    /// The tracked entry of `hold`: one the fake made, or a saved hold it now tracks.
    fn entry(&self, hold: &CreditHold) -> TrackedHold {
        let mut state = self.state();
        if let Some(entry) = state.holds.iter().find(|entry| entry.hold.id == hold.id) {
            return entry.clone();
        }
        let entry = TrackedHold {
            hold: hold.clone(),
            owner: hold.creditable(),
            real: true,
            origin: None,
        };
        state.holds.push(entry.clone());
        entry
    }

    /// A hold and its other levels, still held.
    async fn group(&self, entry: &TrackedHold) -> Result<Vec<TrackedHold>> {
        if let Some(origin) = entry.origin.or(entry.hold.origin_hold_id) {
            return Err(CreditsError::LinkedHold {
                hold: entry.hold.id,
                origin,
            });
        }
        let mut group = vec![entry.clone()];
        group.extend(
            self.state()
                .holds
                .iter()
                .filter(|other| other.origin == Some(entry.hold.id) && other.hold.status == CreditHoldStatus::Held)
                .cloned(),
        );
        // A saved hold the fake meets: its saved levels, tracked from now on.
        if entry.real {
            for linked in holds::linked(&entry.hold).await? {
                group.push(self.entry(&linked));
            }
        }
        Ok(group)
    }

    /// Marks a tracked hold resolved.
    fn resolve_hold(&self, id: CreditId, resolve: impl Fn(&mut CreditHold)) -> Option<CreditHold> {
        let mut state = self.state();
        let entry = state.holds.iter_mut().find(|entry| entry.hold.id == id)?;
        resolve(&mut entry.hold);
        Some(entry.hold.clone())
    }

    fn matches(&self, kind: Recorded, owner: &ModelRef, amount: Option<i64>, bucket: Option<&str>) -> bool {
        self.state().recorded.iter().any(|entry| {
            entry.kind == kind
                && &entry.owner == owner
                // A deduction's amount is positive, as passed to `deduct`; compared signed.
                && amount.is_none_or(|amount| entry.amount == if kind == Recorded::Deducted { amount.saturating_neg() } else { amount })
                && bucket.is_none_or(|bucket| entry.bucket == bucket)
        })
    }

    fn recorded_any(&self, kind: Recorded) -> bool {
        self.state().recorded.iter().any(|entry| entry.kind == kind)
    }

    /// Everything recorded, in order: what, for whom, how much, in which bucket.
    #[must_use]
    pub fn recorded(&self) -> Vec<(Recorded, ModelRef, i64, String)> {
        self.state()
            .recorded
            .iter()
            .map(|entry| (entry.kind, entry.owner.clone(), entry.amount, entry.bucket.clone()))
            .collect()
    }
}

fn describe(owner: &ModelRef, amount: Option<i64>, bucket: Option<&str>) -> String {
    let amount = amount.map_or_else(String::new, |amount| format!(", amount {amount}"));
    let bucket = bucket.map_or_else(String::new, |bucket| format!(", bucket \"{bucket}\""));
    format!(" for {} #{}{amount}{bucket}", owner.kind, owner.id)
}

macro_rules! assertions {
    ($($kind:ident, $assert:ident, $nothing:ident, $expected:literal, $none:literal, $any:literal;)*) => {
        impl CreditsFake {
            $(
                #[doc = concat!("Asserts ", $expected, " for `owner` (and `amount`, `bucket` when given).")]
                ///
                /// # Panics
                ///
                /// When it wasn't recorded.
                #[track_caller]
                pub fn $assert(&self, owner: &ModelRef, amount: Option<i64>, bucket: Option<&str>) {
                    assert!(
                        self.matches(Recorded::$kind, owner, amount, bucket),
                        "Expected {}{}, but {}.",
                        $expected,
                        describe(owner, amount, bucket),
                        $none
                    );
                }

                #[doc = concat!("Asserts nothing like ", $expected, ".")]
                ///
                /// # Panics
                ///
                /// When it was recorded.
                #[track_caller]
                pub fn $nothing(&self) {
                    assert!(!self.recorded_any(Recorded::$kind), "Expected no {}, but {}.", $any, $none.replace("none", "some").replace("some was", "one was"));
                }
            )*
        }
    };
}

assertions! {
    Added, assert_added, assert_nothing_added, "credits to be added", "none were", "credits to be added";
    Deducted, assert_deducted, assert_nothing_deducted, "credits to be deducted", "none were", "credits to be deducted";
    Set, assert_set, assert_nothing_set, "a balance to be set", "none was", "balance to be set";
    Held, assert_held, assert_nothing_held, "credits to be held", "none were", "credits to be held";
    Captured, assert_captured, assert_nothing_captured, "a hold to be captured", "none was", "hold to be captured";
    Released, assert_released, assert_nothing_released, "a hold to be released", "none was", "hold to be released";
}

impl CreditsFake {
    /// Asserts a reset of `owner` (in `bucket`, for `period`, when given).
    ///
    /// # Panics
    ///
    /// When none was recorded.
    #[track_caller]
    pub fn assert_reset(&self, owner: &ModelRef, bucket: Option<&str>, period: Option<&str>) {
        let found = self.state().recorded.iter().any(|entry| {
            entry.kind == Recorded::Reset
                && &entry.owner == owner
                && bucket.is_none_or(|bucket| entry.bucket == bucket)
                && period.is_none_or(|period| entry.period.as_deref() == Some(period))
        });
        let period = period.map_or_else(String::new, |period| format!(", period \"{period}\""));
        assert!(
            found,
            "Expected a reset{}{period}, but none was.",
            describe(owner, None, bucket)
        );
    }

    /// Asserts no reset ran.
    ///
    /// # Panics
    ///
    /// When one did.
    #[track_caller]
    pub fn assert_nothing_reset(&self) {
        assert!(!self.recorded_any(Recorded::Reset), "Expected no reset, but one was.");
    }

    /// Asserts nothing was recorded at all.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_modified(&self) {
        assert!(
            self.state().recorded.is_empty(),
            "Expected no credits to be modified, but some were."
        );
    }
}

#[async_trait]
impl CreditsApi for CreditsFake {
    fn format(
        &self,
        amount: i64,
        scale: Option<i64>,
        rounding: Option<RoundingMode>,
        stored_scale: Option<u32>,
    ) -> Result<String> {
        CreditsManager.format(amount, scale, rounding, stored_scale)
    }

    fn currency(&self, bucket: Option<&str>) -> Result<Option<Currency>> {
        CreditsManager.currency(bucket)
    }

    async fn balance(&self, owner: &ModelRef, bucket: Option<&str>, at: Option<Timestamp>) -> Result<i64> {
        let bucket = crate::CreditsConfig::current().resolve(bucket);
        let saved = CreditsManager.balance(owner, Some(&bucket), at).await?;
        let pending = self.pending(owner, at, |row| row == bucket);
        Ok(ledger::balance(
            ledger::sum(std::iter::once(saved).chain(pending)),
            &bucket,
        )?)
    }

    async fn total(&self, owner: &ModelRef, buckets: Option<&[String]>, at: Option<Timestamp>) -> Result<i64> {
        let buckets = buckets.map(crate::actions::unique_buckets);
        if buckets.as_ref().is_some_and(Vec::is_empty) {
            return Ok(0);
        }
        let saved = CreditsManager.total(owner, buckets.as_deref(), at).await?;
        let pending = self.pending(owner, at, |row| {
            buckets
                .as_ref()
                .is_none_or(|buckets| buckets.iter().any(|bucket| bucket == row))
        });
        Ok(ledger::total(
            ledger::sum(std::iter::once(saved).chain(pending)),
            buckets.as_deref(),
        )?)
    }

    async fn modify(&self, owner: &ModelRef, change: CreditChange) -> Result<Credit> {
        owner_key(owner)?;
        let levels = if change.amount < 0 {
            self.levels(owner, &change.also_within).await?
        } else {
            vec![CreditLevel {
                owner: owner.clone(),
                depth: 0,
                ceiling: false,
            }]
        };
        let credit = self.apply_chain(owner, &levels, &change).await?;
        let bucket = change.resolved_bucket();
        let kind = if change.amount < 0 {
            Recorded::Deducted
        } else {
            Recorded::Added
        };
        for level in &levels {
            self.record(kind, &level.owner, change.amount, &bucket, None);
        }
        Ok(credit)
    }

    async fn set_to(&self, owner: &ModelRef, set: SetCredits) -> Result<Option<Credit>> {
        owner_key(owner)?;
        let bucket = crate::CreditsConfig::current().resolve(set.bucket.as_deref());
        let delta = ledger::delta(set.amount, self.balance(owner, Some(&bucket), None).await?, &bucket)?;
        let change = CreditChange {
            amount: delta,
            description: set.description.clone(),
            meta: set.meta.clone(),
            allow_overdraft: set.allow_overdraft,
            bucket: set.bucket.clone(),
            also_within: Vec::new(),
        };
        let credit = if delta == 0 {
            None
        } else {
            let levels = if delta < 0 {
                self.levels(owner, &[]).await?
            } else {
                vec![CreditLevel {
                    owner: owner.clone(),
                    depth: 0,
                    ceiling: false,
                }]
            };
            Some(self.apply_chain(owner, &levels, &change).await?)
        };
        self.record(Recorded::Set, owner, set.amount, &bucket, None);
        Ok(credit)
    }

    async fn held(&self, owner: &ModelRef, bucket: Option<&str>) -> Result<i64> {
        let bucket = crate::CreditsConfig::current().resolve(bucket);
        let now = holds::now();
        let saved = CreditsManager.held(owner, Some(&bucket)).await?;
        let mut amounts = vec![saved];
        for entry in &self.state().holds {
            let hold = &entry.hold;
            if &entry.owner != owner || hold.bucket != bucket {
                continue;
            }
            if !entry.real && hold.is_active(now) {
                amounts.push(hold.amount);
            }
            // A saved hold the fake resolved still reads as held from its row.
            if entry.real && !hold.is_active(now) && hold.expires_at.is_none_or(|expires| expires > now) {
                amounts.push(hold.amount.saturating_neg());
            }
        }
        Ok(ledger::total(ledger::sum(amounts), Some(&[bucket]))?)
    }

    async fn available(&self, owner: &ModelRef, bucket: Option<&str>) -> Result<i64> {
        let bucket = crate::CreditsConfig::current().resolve(bucket);
        let balance = self.balance(owner, Some(&bucket), None).await?;
        let held = self.held(owner, Some(&bucket)).await?;
        Ok(ledger::available(balance, held, &bucket)?)
    }

    async fn available_within(
        &self,
        owner: &ModelRef,
        bucket: Option<&str>,
        also_within: &[ModelRef],
    ) -> Result<CreditsAvailability> {
        let levels = self.levels(owner, also_within).await?;
        let count = levels.len();
        let mut limit: Option<CreditsAvailability> = None;
        for level in levels {
            let available = self.available(&level.owner, bucket).await?;
            if limit.as_ref().is_none_or(|limit| available < limit.available) {
                limit = Some(CreditsAvailability {
                    available,
                    limited_by: level.owner,
                    levels: count,
                    limited_by_ceiling: level.ceiling,
                });
            }
        }
        limit.ok_or_else(|| CreditsError::Framework(laravel::Error::msg("an owner always has one level")))
    }

    async fn resolve_parents_using(&self, resolver: Option<ParentResolver>) {
        CreditsManager.resolve_parents_using(resolver).await;
    }

    async fn hold(&self, owner: &ModelRef, hold: HoldCredits) -> Result<CreditHold> {
        holds::ensure_enabled()?;
        owner_key(owner)?;
        let now = holds::now();
        let expires_at = holds::expiry(hold.amount, hold.expires_at, now)?;
        let bucket = hold.resolved_bucket();
        let levels = self.levels(owner, &hold.also_within).await?;
        for level in &levels {
            let available = self.available(&level.owner, Some(&bucket)).await?;
            guard::check(
                &level.owner,
                available,
                -hold.amount,
                hold.allow_overdraft,
                Some(owner),
                level.ceiling,
            )?;
            ledger::available(available, hold.amount, &bucket)?;
        }
        let mut origin: Option<CreditHold> = None;
        for (depth, level) in levels.iter().enumerate() {
            let mut state = self.state();
            let row = CreditHold {
                id: state.key(),
                creditable_type: level.owner.kind.clone(),
                creditable_id: owner_key(&level.owner)?,
                bucket: bucket.clone(),
                amount: hold.amount,
                status: CreditHoldStatus::Held,
                captured_amount: None,
                credit_id: None,
                description: hold.description.clone(),
                meta: hold.meta.clone(),
                expires_at,
                resolved_at: None,
                created_at: Some(now),
                updated_at: Some(now),
                deleted_at: None,
                origin_hold_id: None,
                __connection: laravel::model::__Connection::default(),
                chain_depth: if origin.is_some() {
                    i64::try_from(depth).unwrap_or(i64::MAX)
                } else {
                    0
                },
            };
            state.holds.push(TrackedHold {
                hold: row.clone(),
                owner: level.owner.clone(),
                real: false,
                origin: origin.as_ref().map(|origin| origin.id),
            });
            drop(state);
            self.record(Recorded::Held, &level.owner, hold.amount, &bucket, None);
            origin.get_or_insert(row);
        }
        origin.ok_or_else(|| CreditsError::Framework(laravel::Error::msg("a hold always has the owner's level")))
    }

    async fn capture(&self, hold: &mut CreditHold, capture: CaptureHold) -> Result<Credit> {
        let entry = self.entry(hold);
        let tracked = entry.hold.clone();
        let captured = holds::capture_amount(&tracked, capture.amount, capture.allow_overdraft)?;
        let now = holds::now();
        holds::ensure_active(&tracked, now)?;
        let mut first = None;
        for level in self.group(&entry).await? {
            let change = CreditChange {
                amount: -captured,
                description: capture.description.clone().or_else(|| tracked.description.clone()),
                meta: capture.meta.clone().or_else(|| tracked.meta.clone()),
                allow_overdraft: true,
                bucket: Some(tracked.bucket.clone()),
                also_within: Vec::new(),
            };
            let credit = self.apply(&level.owner, &change).await?;
            let resolved = self.resolve_hold(level.hold.id, |row| {
                row.status = CreditHoldStatus::Captured;
                row.captured_amount = Some(captured);
                row.resolved_at = Some(now);
            });
            if level.hold.id == tracked.id
                && let Some(resolved) = resolved
            {
                *hold = resolved;
            }
            self.record(Recorded::Captured, &level.owner, captured, &tracked.bucket, None);
            first.get_or_insert(credit);
        }
        first.ok_or_else(|| CreditsError::Framework(laravel::Error::msg("a capture always captures its hold")))
    }

    async fn release(&self, hold: &mut CreditHold) -> Result<()> {
        let entry = self.entry(hold);
        let tracked = entry.hold.clone();
        let now = holds::now();
        holds::ensure_active(&tracked, now)?;
        for level in self.group(&entry).await? {
            let resolved = self.resolve_hold(level.hold.id, |row| {
                row.status = CreditHoldStatus::Released;
                row.resolved_at = Some(now);
            });
            if level.hold.id == tracked.id
                && let Some(resolved) = resolved
            {
                *hold = resolved;
            }
            self.record(
                Recorded::Released,
                &level.owner,
                level.hold.amount,
                &level.hold.bucket,
                None,
            );
        }
        Ok(())
    }

    async fn expire_holds(&self, now: Option<Timestamp>) -> Result<u64> {
        if !crate::CreditsConfig::current().holds_enabled {
            return Ok(0);
        }
        let now = now.unwrap_or_else(holds::now);
        let mut expired = 0;
        for entry in &mut self.state().holds {
            let hold = &mut entry.hold;
            if !entry.real
                && hold.status == CreditHoldStatus::Held
                && hold.expires_at.is_some_and(|expires| expires <= now)
            {
                hold.status = CreditHoldStatus::Expired;
                hold.resolved_at = Some(now);
                expired += 1;
            }
        }
        Ok(expired)
    }

    async fn reset(&self, owner: &ModelRef, reset: ResetCredits) -> Result<CreditResetResult> {
        let key = resets::key(&reset.period, &laravel::now())?;
        let id = owner_key(owner)?;
        let bucket = crate::CreditsConfig::current().resolve(reset.bucket.as_deref());
        let marker = format!("{}\0{id}\0{bucket}\0{key}", owner.kind);
        let seen = self.state().resets.contains(&marker);
        if seen || resets::claimed(owner, &bucket, &key).await? {
            return Ok(CreditResetResult {
                reset: false,
                period: key,
                credit: None,
            });
        }
        let delta = ledger::delta(reset.to, self.balance(owner, Some(&bucket), None).await?, &bucket)?;
        let credit = if delta == 0 {
            None
        } else {
            let change = CreditChange {
                amount: delta,
                description: reset.description.clone(),
                meta: Some(reset.meta.clone().unwrap_or_else(|| json!({ "reset_period": key }))),
                allow_overdraft: reset.allow_overdraft,
                bucket: Some(bucket.clone()),
                also_within: Vec::new(),
            };
            Some(self.apply(owner, &change).await?)
        };
        self.state().resets.insert(marker);
        self.record(Recorded::Reset, owner, reset.to, &bucket, Some(key.clone()));
        Ok(CreditResetResult {
            reset: true,
            period: key,
            credit,
        })
    }
}
