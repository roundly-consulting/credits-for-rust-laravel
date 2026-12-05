//! Reservations against one bucket. A hold writes no ledger row until it is captured; the
//! capture's row is linked through `credit_id`.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("credit_holds", |table| {
            table.id();
            table.morphs("creditable");
            table.string("bucket");
            table.big_integer("amount");
            table.string("status").length(16).default("held");
            table.big_integer("captured_amount").nullable();
            table.big_integer("credit_id").unsigned().nullable();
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
