//! The ledger and the owner locks. A balance is the sum of an owner's rows in one bucket, never
//! a stored column. `credit_locks` holds one row per owner, bumped by every balance-changing
//! write so racing writes of one owner serialise on every isolation level; it is never read
//! for a balance.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("credits", |table| {
            // `CREDITS_PRIMARY_KEY_TYPE`: the `uuid-ids` / `ulid-ids` feature picks the id.
            #[cfg(not(any(feature = "uuid-ids", feature = "ulid-ids")))]
            table.id();
            #[cfg(feature = "uuid-ids")]
            table.uuid("id").primary();
            #[cfg(feature = "ulid-ids")]
            table.ulid("id").primary();
            // `CREDITS_KEY_TYPE`: the `uuid-keys` / `ulid-keys` feature picks the owner columns.
            #[cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]
            table.morphs("creditable");
            #[cfg(feature = "uuid-keys")]
            table.uuid_morphs("creditable");
            #[cfg(feature = "ulid-keys")]
            table.ulid_morphs("creditable");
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
            // `CREDITS_KEY_TYPE`: the `uuid-keys` / `ulid-keys` feature picks the owner columns.
            #[cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]
            table.morphs("creditable");
            #[cfg(feature = "uuid-keys")]
            table.uuid_morphs("creditable");
            #[cfg(feature = "ulid-keys")]
            table.ulid_morphs("creditable");
            table.big_integer("version").unsigned().default("0");

            table.primary(["creditable_type", "creditable_id"]);
        })
        .await
}
