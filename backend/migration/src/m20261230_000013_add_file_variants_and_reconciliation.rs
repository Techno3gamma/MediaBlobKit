use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. Add original availability & actual size tracking columns to files
        manager
            .alter_table(
                Table::alter()
                    .table(Files::Table)
                    .add_column(
                        ColumnDef::new(Files::OriginalStatus)
                            .string()
                            .not_null()
                            .default("present"),
                    )
                    .add_column(ColumnDef::new(Files::OriginalBytes).big_integer().null())
                    .add_column(ColumnDef::new(Files::OriginalWidth).integer().null())
                    .add_column(ColumnDef::new(Files::OriginalHeight).integer().null())
                    .to_owned(),
            )
            .await?;

        // Mark pre-existing file rows as 'unknown' until backfill reconciles them against S3 HEAD
        let db = manager.get_connection();
        db.execute_unprepared(
            "UPDATE files SET original_status = 'unknown', original_bytes = NULL",
        )
        .await?;

        // 2. Create file_variants table
        manager
            .create_table(
                Table::create()
                    .table(FileVariants::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(FileVariants::Id)
                            .uuid()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(FileVariants::FileId).uuid().not_null())
                    .col(ColumnDef::new(FileVariants::Name).string().not_null())
                    .col(ColumnDef::new(FileVariants::ObjectKey).string().not_null())
                    .col(ColumnDef::new(FileVariants::Bytes).big_integer().null())
                    .col(ColumnDef::new(FileVariants::MimeType).string().null())
                    .col(ColumnDef::new(FileVariants::Width).integer().null())
                    .col(ColumnDef::new(FileVariants::Height).integer().null())
                    .col(ColumnDef::new(FileVariants::ConfigJson).json().null())
                    .col(ColumnDef::new(FileVariants::Source).string().not_null())
                    .col(ColumnDef::new(FileVariants::Status).string().not_null())
                    .col(ColumnDef::new(FileVariants::CreatedAt).timestamp().not_null())
                    .col(ColumnDef::new(FileVariants::UpdatedAt).timestamp().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_file_variants_file_id")
                            .from(FileVariants::Table, FileVariants::FileId)
                            .to(Files::Table, Files::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_index(
                Index::create()
                    .name("idx_file_variants_file_name_unique")
                    .table(FileVariants::Table)
                    .col(FileVariants::FileId)
                    .col(FileVariants::Name)
                    .unique()
                    .to_owned(),
            )
            .await?;

        // 3. Create storage_reconciliation_tasks table
        manager
            .create_table(
                Table::create()
                    .table(StorageReconciliationTasks::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(StorageReconciliationTasks::Id)
                            .uuid()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(StorageReconciliationTasks::ProjectId)
                            .uuid()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(StorageReconciliationTasks::Status)
                            .string()
                            .not_null()
                            .default("pending"),
                    )
                    .col(ColumnDef::new(StorageReconciliationTasks::LastFileId).uuid().null())
                    .col(
                        ColumnDef::new(StorageReconciliationTasks::TotalFiles)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(
                        ColumnDef::new(StorageReconciliationTasks::ScannedFiles)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(
                        ColumnDef::new(StorageReconciliationTasks::UnresolvedCount)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(
                        ColumnDef::new(StorageReconciliationTasks::MissingCount)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(ColumnDef::new(StorageReconciliationTasks::LastError).text().null())
                    .col(ColumnDef::new(StorageReconciliationTasks::StartedAt).timestamp().null())
                    .col(ColumnDef::new(StorageReconciliationTasks::CompletedAt).timestamp().null())
                    .col(
                        ColumnDef::new(StorageReconciliationTasks::CreatedAt)
                            .timestamp()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(StorageReconciliationTasks::UpdatedAt)
                            .timestamp()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_reconciliation_project_id")
                            .from(
                                StorageReconciliationTasks::Table,
                                StorageReconciliationTasks::ProjectId,
                            )
                            .to(Projects::Table, Projects::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // 4. Persist a resumable backfill task for every pre-existing project (no network calls)
        db.execute_unprepared(
            "INSERT INTO storage_reconciliation_tasks (id, project_id, status, total_files, scanned_files, unresolved_count, missing_count, created_at, updated_at)
             SELECT gen_random_uuid(), id, 'pending',
                    (SELECT COUNT(*) FROM files WHERE files.project_id = projects.id),
                    0, 0, 0, NOW() AT TIME ZONE 'utc', NOW() AT TIME ZONE 'utc'
             FROM projects",
        )
        .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(StorageReconciliationTasks::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(FileVariants::Table).to_owned())
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Files::Table)
                    .drop_column(Files::OriginalStatus)
                    .drop_column(Files::OriginalBytes)
                    .drop_column(Files::OriginalWidth)
                    .drop_column(Files::OriginalHeight)
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum Files {
    Table,
    Id,
    OriginalStatus,
    OriginalBytes,
    OriginalWidth,
    OriginalHeight,
}

#[derive(DeriveIden)]
enum FileVariants {
    Table,
    Id,
    FileId,
    Name,
    ObjectKey,
    Bytes,
    MimeType,
    Width,
    Height,
    ConfigJson,
    Source,
    Status,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum StorageReconciliationTasks {
    Table,
    Id,
    ProjectId,
    Status,
    LastFileId,
    TotalFiles,
    ScannedFiles,
    UnresolvedCount,
    MissingCount,
    LastError,
    StartedAt,
    CompletedAt,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Projects {
    Table,
    Id,
}
