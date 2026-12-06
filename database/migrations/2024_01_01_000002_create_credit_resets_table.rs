//! One row per owner, bucket and period that was reset. The primary key makes a periodic reset
//! idempotent: a second run in the same period finds the row and leaves the balance alone.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("credit_resets", |table| {
            // `CREDITS_KEY_TYPE`: the `uuid-keys` / `ulid-keys` feature picks the owner columns.
            #[cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]
            table.morphs("creditable");
            #[cfg(feature = "uuid-keys")]
            table.uuid_morphs("creditable");
            #[cfg(feature = "ulid-keys")]
            table.ulid_morphs("creditable");
            table.string("bucket");
            table.string("period").length(64);
            table.big_integer("reset_to");
            #[cfg(not(any(feature = "uuid-ids", feature = "ulid-ids")))]
            table.big_integer("credit_id").unsigned().nullable();
            #[cfg(feature = "uuid-ids")]
            table.uuid("credit_id").nullable();
            #[cfg(feature = "ulid-ids")]
            table.ulid("credit_id").nullable();
            table.timestamp("created_at").nullable();

            table.primary(["creditable_type", "creditable_id", "bucket", "period"]);
        })
        .await
}
