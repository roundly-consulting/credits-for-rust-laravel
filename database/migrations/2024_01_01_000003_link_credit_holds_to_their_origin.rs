//! A hold on an owner with credit parents (or extra ceilings) is one hold per level: the one the
//! call made (its origin, depth 0) and a linked hold on each other level pointing back at it.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("credit_holds", |table| {
            table.big_integer("origin_hold_id").unsigned().nullable();
            table.small_integer("chain_depth").unsigned().default("0");

            table.index(["origin_hold_id"]);
        })
        .await
}
