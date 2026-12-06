//! The `options` table, column for column the PHP twin's `create_options_table.php` with the
//! default `bigint` owner keys.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("options", |table| {
            table.id();
            // `morphKey('owner', bigint, nullable)`: a nullable morph pair and its index.
            // `OPTIONS_KEY_TYPE`: the crate's `uuid-keys` / `ulid-keys` feature picks the column.
            #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
            {
                table.string("owner_type").nullable();
                table.big_integer("owner_id").unsigned().nullable();
                table.index(["owner_type", "owner_id"]);
            }
            #[cfg(feature = "uuid-keys")]
            table.nullable_uuid_morphs("owner");
            #[cfg(feature = "ulid-keys")]
            table.nullable_ulid_morphs("owner");
            // `global` or a hash of owner type + id. The unique index below needs it: a global
            // option's NULL owner columns never collide.
            table.string("owner_scope").length(32);
            table.string("key").index();
            table.text("value").nullable();
            table.jsonb("meta").nullable();
            table.timestamps();
            table.soft_deletes();

            table.index(["owner_type", "owner_id", "key"]);
            table.unique(["owner_scope", "key"]);
        })
        .await
}
