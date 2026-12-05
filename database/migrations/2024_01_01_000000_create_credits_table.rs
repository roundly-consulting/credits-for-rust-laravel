//! The ledger and the owner locks. A balance is the sum of an owner's rows in one bucket, never
//! a stored column. `credit_locks` holds one row per owner, bumped by every balance-changing
//! write so racing writes of one owner serialise on every isolation level; it is never read
//! for a balance.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("credits", |table| {
            table.id();
            // `CREDITS_KEY_TYPE=bigint`, the only key type the crate supports.
            table.morphs("creditable");
            table.string("bucket").default("default").index();
            table.big_integer("amount");
            table.string("description").nullable();
            table.jsonb("meta").nullable();
            table.timestamps();
            table.soft_deletes();

            table.index(["creditable_type", "creditable_id", "bucket"]);
        })
        .await?;

    tx.schema()
        .create("credit_locks", |table| {
            table.morphs("creditable");
            table.big_integer("version").unsigned().default("0");

            table.primary(["creditable_type", "creditable_id"]);
        })
        .await
}
