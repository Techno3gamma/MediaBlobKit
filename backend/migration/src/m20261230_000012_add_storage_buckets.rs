use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(StorageBuckets::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(StorageBuckets::Id)
                            .uuid()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(StorageBuckets::OwnerId).uuid().null())
                    .col(ColumnDef::new(StorageBuckets::Name).string().not_null())
                    .col(ColumnDef::new(StorageBuckets::Provider).string().not_null())
                    .col(ColumnDef::new(StorageBuckets::Endpoint).string().null())
                    .col(ColumnDef::new(StorageBuckets::Region).string().not_null())
                    .col(ColumnDef::new(StorageBuckets::BucketName).string().not_null())
                    .col(ColumnDef::new(StorageBuckets::PublicBaseUrl).string().null())
                    .col(ColumnDef::new(StorageBuckets::AccessMode).string().not_null())
                    .col(
                        ColumnDef::new(StorageBuckets::Visibility)
                            .string()
                            .not_null()
                            .default("private"),
                    )
                    .col(
                        ColumnDef::new(StorageBuckets::EncryptedCredentials)
                            .text()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(StorageBuckets::EncryptionKeyVersion)
                            .integer()
                            .not_null()
                            .default(1),
                    )
                    .col(
                        ColumnDef::new(StorageBuckets::ConnectionStatus)
                            .string()
                            .not_null()
                            .default("unknown"),
                    )
                    .col(ColumnDef::new(StorageBuckets::LastCheckedAt).timestamp().null())
                    .col(ColumnDef::new(StorageBuckets::LastError).text().null())
                    .col(
                        ColumnDef::new(StorageBuckets::IsLegacyDefault)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .col(ColumnDef::new(StorageBuckets::CreatedAt).timestamp().not_null())
                    .col(ColumnDef::new(StorageBuckets::UpdatedAt).timestamp().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_storage_buckets_owner")
                            .from(StorageBuckets::Table, StorageBuckets::OwnerId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::SetNull),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(BucketAccessGrants::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(BucketAccessGrants::Id)
                            .uuid()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(BucketAccessGrants::BucketId).uuid().not_null())
                    .col(ColumnDef::new(BucketAccessGrants::UserId).uuid().not_null())
                    .col(ColumnDef::new(BucketAccessGrants::CreatedAt).timestamp().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_bucket_grants_bucket")
                            .from(BucketAccessGrants::Table, BucketAccessGrants::BucketId)
                            .to(StorageBuckets::Table, StorageBuckets::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_bucket_grants_user")
                            .from(BucketAccessGrants::Table, BucketAccessGrants::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_bucket_access_grants_unique")
                    .table(BucketAccessGrants::Table)
                    .col(BucketAccessGrants::BucketId)
                    .col(BucketAccessGrants::UserId)
                    .unique()
                    .to_owned(),
            )
            .await?;

        manager
            .alter_table(
                Table::alter()
                    .table(Projects::Table)
                    .add_column(ColumnDef::new(Projects::BucketId).uuid().null())
                    .add_column(
                        ColumnDef::new(Projects::UrlMode)
                            .string()
                            .not_null()
                            .default("direct"),
                    )
                    .add_column(
                        ColumnDef::new(Projects::AccessPolicy)
                            .string()
                            .not_null()
                            .default("public"),
                    )
                    .add_column(
                        ColumnDef::new(Projects::PolicyVersion)
                            .integer()
                            .not_null()
                            .default(1),
                    )
                    .add_column(
                        ColumnDef::new(Projects::StorageReservedBytes)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_foreign_key(
                ForeignKey::create()
                    .name("fk_projects_bucket_id")
                    .from(Projects::Table, Projects::BucketId)
                    .to(StorageBuckets::Table, StorageBuckets::Id)
                    .on_delete(ForeignKeyAction::Restrict)
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_projects_bucket_id")
                    .table(Projects::Table)
                    .col(Projects::BucketId)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(Index::drop().name("idx_projects_bucket_id").to_owned())
            .await?;
        manager
            .drop_foreign_key(
                ForeignKey::drop()
                    .name("fk_projects_bucket_id")
                    .table(Projects::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Projects::Table)
                    .drop_column(Projects::BucketId)
                    .drop_column(Projects::UrlMode)
                    .drop_column(Projects::AccessPolicy)
                    .drop_column(Projects::PolicyVersion)
                    .drop_column(Projects::StorageReservedBytes)
                    .to_owned(),
            )
            .await?;
        manager
            .drop_table(Table::drop().table(BucketAccessGrants::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(StorageBuckets::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum StorageBuckets {
    Table,
    Id,
    OwnerId,
    Name,
    Provider,
    Endpoint,
    Region,
    BucketName,
    PublicBaseUrl,
    AccessMode,
    Visibility,
    EncryptedCredentials,
    EncryptionKeyVersion,
    ConnectionStatus,
    LastCheckedAt,
    LastError,
    IsLegacyDefault,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum BucketAccessGrants {
    Table,
    Id,
    BucketId,
    UserId,
    CreatedAt,
}

#[derive(DeriveIden)]
enum Projects {
    Table,
    BucketId,
    UrlMode,
    AccessPolicy,
    PolicyVersion,
    StorageReservedBytes,
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}
