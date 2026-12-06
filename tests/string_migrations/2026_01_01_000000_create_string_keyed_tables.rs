//! The host fixtures of the key-type builds: members, and teams nested by `parent_id`, keyed by
//! the owner key type this build stores.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("members", |table| {
            #[cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]
            table.id();
            #[cfg(feature = "uuid-keys")]
            table.uuid("id").primary();
            #[cfg(feature = "ulid-keys")]
            table.ulid("id").primary();
            table.string("name").default("member");
            table.timestamps();
        })
        .await?;
    tx.schema()
        .create("teams", |table| {
            #[cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]
            {
                table.id();
                table.big_integer("parent_id").nullable();
            }
            #[cfg(feature = "uuid-keys")]
            {
                table.uuid("id").primary();
                table.uuid("parent_id").nullable();
            }
            #[cfg(feature = "ulid-keys")]
            {
                table.ulid("id").primary();
                table.ulid("parent_id").nullable();
            }
            table.string("name").default("team");
            table.timestamps();
        })
        .await
}
