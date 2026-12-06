//! Reservations against one bucket. A hold writes no ledger row until it is captured; the
//! capture's row is linked through `credit_id`.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("credit_holds", |table| {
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
            table.string("bucket");
            table.big_integer("amount");
            table.string("status").length(16).default("held");
            table.big_integer("captured_amount").nullable();
            #[cfg(not(any(feature = "uuid-ids", feature = "ulid-ids")))]
            table.big_integer("credit_id").unsigned().nullable();
            #[cfg(feature = "uuid-ids")]
            table.uuid("credit_id").nullable();
            #[cfg(feature = "ulid-ids")]
            table.ulid("credit_id").nullable();
            table.string("description").nullable();
            table.jsonb("meta").nullable();
            table.timestamp("expires_at").nullable();
            table.timestamp("resolved_at").nullable();
            table.timestamps();
            table.soft_deletes();

            table.index(["creditable_type", "creditable_id", "bucket", "status"]);
            table.index(["status", "expires_at"]);
        })
        .await
}
