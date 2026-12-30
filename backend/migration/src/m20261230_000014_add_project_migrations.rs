use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(ProjectMigrations::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(ProjectMigrations::Id)
                            .uuid()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(ProjectMigrations::ProjectId).uuid().not_null())
                    .col(ColumnDef::new(ProjectMigrations::SourceBucketId).uuid().not_null())
                    .col(ColumnDef::new(ProjectMigrations::DestinationBucketId).uuid().not_null())
                    .col(ColumnDef::new(ProjectMigrations::Status).string().not_null())
                    .col(
                        ColumnDef::new(ProjectMigrations::TotalObjects)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(
                        ColumnDef::new(ProjectMigrations::CopiedObjects)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(
                        ColumnDef::new(ProjectMigrations::VerifiedObjects)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(
                        ColumnDef::new(ProjectMigrations::TotalBytes)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(
                        ColumnDef::new(ProjectMigrations::CopiedBytes)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(
                        ColumnDef::new(ProjectMigrations::RetainedSourceBytes)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(ColumnDef::new(ProjectMigrations::SourceCleanedAt).timestamp().null())
                    .col(ColumnDef::new(ProjectMigrations::LastError).text().null())
                    .col(ColumnDef::new(ProjectMigrations::StartedBy).uuid().not_null())
                    .col(ColumnDef::new(ProjectMigrations::CreatedAt).timestamp().not_null())
                    .col(ColumnDef::new(ProjectMigrations::UpdatedAt).timestamp().not_null())
                    .col(ColumnDef::new(ProjectMigrations::CompletedAt).timestamp().null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_project_migrations_project")
                            .from(ProjectMigrations::Table, ProjectMigrations::ProjectId)
                            .to(Projects::Table, Projects::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_project_migrations_source")
                            .from(ProjectMigrations::Table, ProjectMigrations::SourceBucketId)
                            .to(StorageBuckets::Table, StorageBuckets::Id)
                            .on_delete(ForeignKeyAction::Restrict),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_project_migrations_dest")
                            .from(ProjectMigrations::Table, ProjectMigrations::DestinationBucketId)
                            .to(StorageBuckets::Table, StorageBuckets::Id)
                            .on_delete(ForeignKeyAction::Restrict),
                    )
                    .to_owned(),
            )
            .await?;

        let db = manager.get_connection();
        db.execute_unprepared(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_project_migrations_active
             ON project_migrations (project_id)
             WHERE status IN ('preparing', 'paused_copying', 'verifying', 'failed')",
        )
        .await?;

        manager
            .create_table(
                Table::create()
                    .table(ProjectMigrationItems::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(ProjectMigrationItems::Id)
                            .uuid()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(ProjectMigrationItems::MigrationId)
                            .uuid()
                            .not_null(),
                    )
                    .col(ColumnDef::new(ProjectMigrationItems::FileId).uuid().not_null())
                    .col(ColumnDef::new(ProjectMigrationItems::VariantId).uuid().null())
                    .col(ColumnDef::new(ProjectMigrationItems::ObjectKey).string().not_null())
                    .col(
                        ColumnDef::new(ProjectMigrationItems::ExpectedBytes)
                            .big_integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ProjectMigrationItems::ExpectedChecksum)
                            .string()
                            .null(),
                    )
                    .col(ColumnDef::new(ProjectMigrationItems::Status).string().not_null())
                    .col(ColumnDef::new(ProjectMigrationItems::Error).text().null())
                    .col(
                        ColumnDef::new(ProjectMigrationItems::UpdatedAt)
                            .timestamp()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_migration_items_migration")
                            .from(
                                ProjectMigrationItems::Table,
                                ProjectMigrationItems::MigrationId,
                            )
                            .to(ProjectMigrations::Table, ProjectMigrations::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_migration_items_status")
                    .table(ProjectMigrationItems::Table)
                    .col(ProjectMigrationItems::MigrationId)
                    .col(ProjectMigrationItems::Status)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(ProjectMigrationItems::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(ProjectMigrations::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum ProjectMigrations {
    Table,
    Id,
    ProjectId,
    SourceBucketId,
    DestinationBucketId,
    Status,
    TotalObjects,
    CopiedObjects,
    VerifiedObjects,
    TotalBytes,
    CopiedBytes,
    RetainedSourceBytes,
    SourceCleanedAt,
    LastError,
    StartedBy,
    CreatedAt,
    UpdatedAt,
    CompletedAt,
}

#[derive(DeriveIden)]
enum ProjectMigrationItems {
    Table,
    Id,
    MigrationId,
    FileId,
    VariantId,
    ObjectKey,
    ExpectedBytes,
    ExpectedChecksum,
    Status,
    Error,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Projects {
    Table,
    Id,
}

#[derive(DeriveIden)]
enum StorageBuckets {
    Table,
    Id,
}
