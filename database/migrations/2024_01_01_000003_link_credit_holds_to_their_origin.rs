//! A hold on an owner with credit parents (or extra ceilings) is one hold per level: the one the
//! call made (its origin, depth 0) and a linked hold on each other level pointing back at it.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("credit_holds", |table| {
            #[cfg(not(any(feature = "uuid-ids", feature = "ulid-ids")))]
            table.big_integer("origin_hold_id").unsigned().nullable();
            #[cfg(feature = "uuid-ids")]
            table.uuid("origin_hold_id").nullable();
            #[cfg(feature = "ulid-ids")]
            table.ulid("origin_hold_id").nullable();
            table.small_integer("chain_depth").unsigned().default("0");

            table.index(["origin_hold_id"]);
        })
        .await
}
