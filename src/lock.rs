//! The owner lock (the PHP `OwnerLock`): serialises every balance-changing write of one owner,
//! on every isolation level.
//!
//! Each write bumps the owner's `credit_locks` row with an UPDATE (inserting the row on the
//! owner's first write) inside the transaction that reads the balance and writes the ledger.
//! Merely locking a row is not enough under REPEATABLE READ, where the snapshot predates the
//! lock wait; updating it makes the race visible to the engine:
//!
//! - READ COMMITTED: the UPDATE waits for the racing write; the balance read that follows is a
//!   new statement, so it sees the racing row.
//! - PostgreSQL REPEATABLE READ / SERIALIZABLE: updating a row a racing transaction updated
//!   fails with a serialisation failure (40001), which the transaction retries with a fresh
//!   snapshot, unless a host transaction encloses it.
//! - MySQL / MariaDB: the UPDATE and the ledger's `FOR UPDATE` read are current reads.
//! - SQLite: the UPDATE takes the database's write lock for the rest of the transaction.

use laravel::db::{self, col, values};

use crate::error::Result;
use crate::keys::HostKey;
use crate::owner::{CreditLevel, lock_order, owner_key};

/// How often a transaction that takes the lock is attempted: a serialisation failure or a
/// deadlock is retried, any other error is not.
pub(crate) const ATTEMPTS: u32 = 5;

const TABLE: &str = "credit_locks";

/// Takes the lock of the owner named by its morph pair.
pub(crate) async fn acquire_for(kind: &str, id: HostKey) -> Result<()> {
    if bump(kind, id).await? > 0 {
        return Ok(());
    }
    // The owner's first write: create its row, then take it. A racing first write inserts the
    // same key; the insert defers to it, and the bump below waits on it.
    db::table(TABLE)
        .insert_or_ignore(values! { creditable_type: kind.to_owned(), creditable_id: id })
        .await?;
    bump(kind, id).await?;
    Ok(())
}

/// Takes the locks of every level in the one global order.
pub(crate) async fn acquire_levels(levels: &[CreditLevel]) -> Result<()> {
    for level in lock_order(levels.to_vec()) {
        acquire_for(&level.owner.kind, owner_key(&level.owner)?).await?;
    }
    Ok(())
}

async fn bump(kind: &str, id: HostKey) -> Result<u64> {
    Ok(db::table(TABLE)
        .filter(col("creditable_type").eq(kind.to_owned()))
        .filter(col("creditable_id").eq(id))
        .increment("version", 1_i64)
        .await?)
}
