use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. Add four nullable boolean permission columns plus variant limit / daily usage columns
        manager
            .alter_table(
                Table::alter()
                    .table(ApiKey::ApiKeys)
                    .add_column(ColumnDef::new(ApiKey::PermRead).boolean().null())
                    .add_column(ColumnDef::new(ApiKey::PermWrite).boolean().null())
                    .add_column(ColumnDef::new(ApiKey::PermDelete).boolean().null())
                    .add_column(ColumnDef::new(ApiKey::PermCreateVariants).boolean().null())
                    .add_column(ColumnDef::new(ApiKey::VariantLimits).json().null())
                    .add_column(
                        ColumnDef::new(ApiKey::DailyTransformsUsed)
                            .integer()
                            .not_null()
                            .default(0),
                    )
                    .add_column(ColumnDef::new(ApiKey::DailyTransformsDate).string().null())
                    .to_owned(),
            )
            .await?;

        // 2. Backfill all pre-existing keys: read=true, write=true, delete=false, create_variants=false
        let db = manager.get_connection();
        db.execute_unprepared(
            "UPDATE api_keys SET perm_read = TRUE, perm_write = TRUE, perm_delete = FALSE, perm_create_variants = FALSE WHERE perm_read IS NULL",
        )
        .await?;

        // 3. Enforce NOT NULL without database defaults on all four permission columns
        db.execute_unprepared(
            "ALTER TABLE api_keys
             ALTER COLUMN perm_read SET NOT NULL,
             ALTER COLUMN perm_write SET NOT NULL,
             ALTER COLUMN perm_delete SET NOT NULL,
             ALTER COLUMN perm_create_variants SET NOT NULL",
        )
        .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(ApiKey::ApiKeys)
                    .drop_column(ApiKey::PermRead)
                    .drop_column(ApiKey::PermWrite)
                    .drop_column(ApiKey::PermDelete)
                    .drop_column(ApiKey::PermCreateVariants)
                    .drop_column(ApiKey::VariantLimits)
                    .drop_column(ApiKey::DailyTransformsUsed)
                    .drop_column(ApiKey::DailyTransformsDate)
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum ApiKey {
    ApiKeys,
    PermRead,
    PermWrite,
    PermDelete,
    PermCreateVariants,
    VariantLimits,
    DailyTransformsUsed,
    DailyTransformsDate,
}
