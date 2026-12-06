//! Credits and wallet balances for Laravel Rust, the twin of the PHP `credits-for-laravel`: an
//! append-only signed 64-bit ledger with named buckets, a row-locked overdraft guard that holds
//! under concurrency, holds (reservations), idempotent periodic resets, currency-denominated
//! buckets and nested budgets (credit parents and extra ceilings).
//!
//! The public API comes in three layers that run the same code:
//!
//! - [`credits()`] and [`credits_for`]: the facade stand-in, resolving the [`CreditsApi`]
//!   contract from the container (a test can swap in [`CreditsFake`]);
//! - [`CreditsManager`]: the contract's implementation, for dependency injection;
//! - [`actions`]: the use cases themselves.
//!
//! Register [`CreditsServiceProvider`] (and money's provider) in your application:
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(money_for_rust_laravel::MoneyServiceProvider);
//!     providers.add(credits_for_rust_laravel::CreditsServiceProvider::new().parents_of::<Team>());
//! });
//! ```

pub mod actions;
mod commands;
mod config;
mod contract;
pub mod data;
mod enums;
mod error;
mod events;
mod fake;
mod guard;
mod handle;
mod holds;
pub mod ledger;
mod lock;
mod manager;
mod models;
mod owner;
mod provider;
mod resets;
mod traits;

mod jobs;
mod keys;

pub use config::CreditsConfig;
pub use contract::CreditsApi;
pub use data::{
    CaptureHold, CreditChange, CreditResetResult, CreditsAvailability, HoldCredits, Period, ResetCredits, SetCredits,
};
pub use enums::{CreditHoldStatus, ResetPeriod};
pub use error::{CreditsError, InvalidArgument, Result, identity};
pub use events::{CreditHoldCaptured, CreditHoldExpired, CreditHoldReleased, CreditsHeld, CreditsModified};
pub use fake::{CreditsFake, Recorded};
pub use handle::{CreditBuckets, CreditsScope, credits, credits_for};
pub use jobs::ExpireCreditHoldsJob;
pub use keys::{CreditId, HostKey, host_key_type, primary_key_type};
pub use ledger::Overflow;
pub use manager::CreditsManager;
pub use models::{Credit, CreditFactory, CreditHold, CreditHoldFactory};
pub use owner::{CreditParents, ParentFuture, ParentResolver};
pub use provider::CreditsServiceProvider;
pub use resets::{MAX_KEY_LENGTH, key as period_key};
pub use traits::{HasCreditParent, HasCredits};

// Hosts name owners (`ModelRef`) and implement the contract (`async_trait`) without adding the
// toolkit themselves.
pub use package_toolkit_for_rust_laravel::async_trait;
pub use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};

/// The translation namespace: `credits::messages.insufficient`.
pub const NAMESPACE: &str = "credits";
