//! The expiry sweep as a queued job.

use laravel::queue::{Queueable, job};
use serde::{Deserialize, Serialize};

use crate::handle::credits;

/// Runs the expiry sweep (the PHP `ExpireCreditHolds` job): schedule it every minute.
/// Idempotent: each hold is expired once, under its owner's lock.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Queueable)]
pub struct ExpireCreditHoldsJob;

#[job]
impl ExpireCreditHoldsJob {
    async fn handle(self) -> laravel::Result<()> {
        credits().await?.expire_holds(None).await?;
        Ok(())
    }
}
