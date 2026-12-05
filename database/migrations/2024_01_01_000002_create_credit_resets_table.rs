//! One row per owner, bucket and period that was reset. The primary key makes a periodic reset
//! idempotent: a second run in the same period finds the row and leaves the balance alone.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("credit_resets", |table| {
            table.morphs("creditable");
            table.string("bucket");
            table.string("period").length(64);
            table.big_integer("reset_to");
            table.big_integer("credit_id").unsigned().nullable();
            table.timestamp("created_at").nullable();

            table.primary(["creditable_type", "creditable_id", "bucket", "period"]);
        })
        .await
}
