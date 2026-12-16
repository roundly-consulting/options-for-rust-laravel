use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("users", |table| {
            table.id();
            table.timestamps();
        })
        .await?;
    tx.schema()
        .create("teams", |table| {
            table.id();
            table.timestamps();
            table.timestamp("deleted_at").nullable();
        })
        .await
}
