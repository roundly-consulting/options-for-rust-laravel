use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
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
        })
        .await
}
