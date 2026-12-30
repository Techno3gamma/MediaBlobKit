use aws_sdk_s3::primitives::ByteStream;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, QuerySelect, Set, Statement, TransactionTrait,
};
use sea_orm::sea_query::{LockBehavior, LockType};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::sync::Notify;
use tokio::time::sleep;
use uuid::Uuid;

use crate::entities::{
    file, file_variant, project, project_migration, project_migration_item,
    storage_reconciliation_task,
};
use crate::error::AppError;
use crate::services::s3::{bucket_resolver, HeadObjectOutcome, S3Service};

static MIGRATION_NOTIFY: OnceLock<Notify> = OnceLock::new();

pub fn migration_notify() -> &'static Notify {
    MIGRATION_NOTIFY.get_or_init(Notify::new)
}

pub async fn start_project_migration(
    db: &DatabaseConnection,
    project_id: Uuid,
    destination_bucket_id: Uuid,
    started_by: Uuid,
) -> Result<project_migration::Model, AppError> {
    let proj = project::Entity::find_by_id(project_id)
        .filter(project::Column::DeletedAt.is_null())
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("Project not found".to_string()))?;

    let source_bucket_id = proj.bucket_id.ok_or_else(|| {
        AppError::Conflict("Project has no source bucket assigned".to_string())
    })?;

    if source_bucket_id == destination_bucket_id {
        return Err(AppError::BadRequest(
            "Destination bucket must be different from the current bucket".to_string(),
        ));
    }

    // Check reconciliation completeness & unresolved objects
    let latest_recon = storage_reconciliation_task::Entity::find()
        .filter(storage_reconciliation_task::Column::ProjectId.eq(project_id))
        .order_by_desc(storage_reconciliation_task::Column::CreatedAt)
        .one(db)
        .await?;

    if let Some(ref t) = latest_recon {
        if t.status != "completed" || t.unresolved_count > 0 {
            return Err(AppError::Conflict(
                "Cannot migrate project while storage reconciliation is incomplete or has unresolved objects. Run Recalculate Storage first."
                    .to_string(),
            ));
        }
    }

    let unknown_originals = file::Entity::find()
        .filter(file::Column::ProjectId.eq(project_id))
        .filter(file::Column::OriginalStatus.eq("unknown"))
        .one(db)
        .await?;
    if unknown_originals.is_some() {
        return Err(AppError::Conflict(
            "Cannot migrate project with unresolved original objects. Run Recalculate Storage first."
                .to_string(),
        ));
    }

    let unresolved_variants = db
        .query_one(Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT fv.id FROM file_variants fv
             INNER JOIN files f ON f.id = fv.file_id
             WHERE f.project_id = $1 AND fv.status IN ('pending', 'unknown')
             LIMIT 1",
            [project_id.into()],
        ))
        .await?;
    if unresolved_variants.is_some() {
        return Err(AppError::Conflict(
            "Cannot migrate project while variants are pending or unresolved".to_string(),
        ));
    }

    // Check destination bucket connectivity before starting
    let dest_s3 = bucket_resolver()
        .resolve_bucket(db, destination_bucket_id)
        .await?;
    dest_s3.check_connection().await?;

    // Insert migration in 'preparing' state (partial unique index guarantees at most 1 active per project)
    let now = chrono::Utc::now().naive_utc();
    let migration = project_migration::ActiveModel {
        id: Set(Uuid::new_v4()),
        project_id: Set(project_id),
        source_bucket_id: Set(source_bucket_id),
        destination_bucket_id: Set(destination_bucket_id),
        status: Set("preparing".to_string()),
        total_objects: Set(0),
        copied_objects: Set(0),
        verified_objects: Set(0),
        total_bytes: Set(0),
        copied_bytes: Set(0),
        retained_source_bytes: Set(0),
        source_cleaned_at: Set(None),
        last_error: Set(None),
        started_by: Set(started_by),
        created_at: Set(now),
        updated_at: Set(now),
        completed_at: Set(None),
    };

    let created = migration.insert(db).await.map_err(|e| {
        let msg = e.to_string();
        if msg.contains("idx_project_migrations_active") || msg.contains("duplicate key") {
            AppError::Conflict("A migration is already active for this project".to_string())
        } else {
            AppError::DatabaseError(e)
        }
    })?;

    migration_notify().notify_one();
    Ok(created)
}

pub async fn resume_project_migration(
    db: &DatabaseConnection,
    project_id: Uuid,
    migration_id: Uuid,
) -> Result<project_migration::Model, AppError> {
    let mig = project_migration::Entity::find_by_id(migration_id)
        .filter(project_migration::Column::ProjectId.eq(project_id))
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("Migration not found".to_string()))?;

    if mig.status == "completed" || mig.status == "cancelled" {
        return Err(AppError::BadRequest(format!(
            "Cannot resume migration in '{}' status",
            mig.status
        )));
    }

    let txn = db.begin().await?;
    txn.execute(Statement::from_sql_and_values(
        txn.get_database_backend(),
        "UPDATE project_migration_items SET status = 'pending', error = NULL WHERE migration_id = $1 AND status = 'failed'",
        [migration_id.into()],
    ))
    .await?;

    let mut active = mig.into_active_model();
    active.status = Set("paused_copying".to_string());
    active.last_error = Set(None);
    active.updated_at = Set(chrono::Utc::now().naive_utc());
    let updated = active.update(&txn).await?;
    txn.commit().await?;

    migration_notify().notify_one();
    Ok(updated)
}

pub async fn cancel_project_migration(
    db: &DatabaseConnection,
    project_id: Uuid,
    migration_id: Uuid,
) -> Result<project_migration::Model, AppError> {
    let mig = project_migration::Entity::find_by_id(migration_id)
        .filter(project_migration::Column::ProjectId.eq(project_id))
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("Migration not found".to_string()))?;

    if mig.status == "completed" {
        return Err(AppError::BadRequest(
            "Cannot cancel a completed migration".to_string(),
        ));
    }

    let mut active = mig.into_active_model();
    active.status = Set("cancelled".to_string());
    active.updated_at = Set(chrono::Utc::now().naive_utc());
    let updated = active.update(db).await?;
    Ok(updated)
}

pub async fn cleanup_migration_source(
    db: &DatabaseConnection,
    project_id: Uuid,
    migration_id: Uuid,
) -> Result<project_migration::Model, AppError> {
    let mig = project_migration::Entity::find_by_id(migration_id)
        .filter(project_migration::Column::ProjectId.eq(project_id))
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("Migration not found".to_string()))?;

    if mig.status != "completed" {
        return Err(AppError::BadRequest(
            "Source cleanup is only allowed after successful cutover".to_string(),
        ));
    }
    if mig.source_cleaned_at.is_some() {
        return Ok(mig);
    }

    let proj = project::Entity::find_by_id(project_id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("Project not found".to_string()))?;

    if proj.bucket_id == Some(mig.source_bucket_id) {
        return Err(AppError::Conflict(
            "Cannot clean up objects from the currently active bucket".to_string(),
        ));
    }

    let source_s3 = bucket_resolver()
        .resolve_bucket(db, mig.source_bucket_id)
        .await?;

    let items = project_migration_item::Entity::find()
        .filter(project_migration_item::Column::MigrationId.eq(migration_id))
        .filter(project_migration_item::Column::Status.eq("verified"))
        .all(db)
        .await?;

    // Collect keys actively used by any project currently on source_bucket_id
    let active_keys_row = db
        .query_all(Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT f.s3_key AS obj_key FROM files f
             INNER JOIN projects p ON p.id = f.project_id
             WHERE p.bucket_id = $1 AND f.original_status = 'present'
             UNION
             SELECT fv.object_key AS obj_key FROM file_variants fv
             INNER JOIN files f ON f.id = fv.file_id
             INNER JOIN projects p ON p.id = f.project_id
             WHERE p.bucket_id = $1 AND fv.status = 'ready'",
            [mig.source_bucket_id.into()],
        ))
        .await?;

    let active_keys: HashSet<String> = active_keys_row
        .into_iter()
        .filter_map(|r| r.try_get::<String>("", "obj_key").ok())
        .collect();

    for item in items {
        if active_keys.contains(&item.object_key) {
            continue;
        }
        source_s3.delete_object(&item.object_key).await?;
    }

    let now = chrono::Utc::now().naive_utc();
    let mut active = mig.into_active_model();
    active.source_cleaned_at = Set(Some(now));
    active.retained_source_bytes = Set(0);
    active.updated_at = Set(now);
    let updated = active.update(db).await?;
    Ok(updated)
}

pub struct MigrationRunner {
    db: DatabaseConnection,
}

impl MigrationRunner {
    pub fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }

    pub async fn run(&self) {
        loop {
            match self.process_next_migration().await {
                Ok(true) => continue,
                Ok(false) => {
                    tokio::select! {
                        _ = migration_notify().notified() => {}
                        _ = sleep(Duration::from_secs(3)) => {}
                    }
                }
                Err(e) => {
                    tracing::error!("Migration runner error: {}", e);
                    sleep(Duration::from_secs(5)).await;
                }
            }
        }
    }

    async fn process_next_migration(&self) -> Result<bool, String> {
        let txn = self.db.begin().await.map_err(|e| e.to_string())?;
        let mig_opt = project_migration::Entity::find()
            .filter(
                project_migration::Column::Status
                    .is_in(["preparing", "paused_copying", "verifying"]),
            )
            .order_by_asc(project_migration::Column::CreatedAt)
            .lock_with_behavior(LockType::Update, LockBehavior::SkipLocked)
            .one(&txn)
            .await
            .map_err(|e| e.to_string())?;

        let Some(mig) = mig_opt else {
            return Ok(false);
        };
        txn.commit().await.map_err(|e| e.to_string())?;

        if let Err(e) = self.execute_migration(mig.clone()).await {
            tracing::error!(migration_id = %mig.id, error = %e, "Project migration failed");
            // Keep source active on failure; record error
            let latest = project_migration::Entity::find_by_id(mig.id)
                .one(&self.db)
                .await
                .map_err(|err| err.to_string())?;
            if let Some(m) = latest {
                if m.status != "cancelled" && m.status != "completed" {
                    let mut active = m.into_active_model();
                    active.status = Set("failed".to_string());
                    active.last_error = Set(Some(e));
                    active.updated_at = Set(chrono::Utc::now().naive_utc());
                    let _ = active.update(&self.db).await;
                }
            }
        }

        Ok(true)
    }

    async fn execute_migration(&self, mut mig: project_migration::Model) -> Result<(), String> {
        if mig.status == "preparing" {
            // 1. Drain any in-flight worker jobs for this project
            for _ in 0..30 {
                let processing_row = self
                    .db
                    .query_one(Statement::from_sql_and_values(
                        self.db.get_database_backend(),
                        "SELECT j.id FROM jobs j
                         INNER JOIN files f ON f.id = j.file_id
                         WHERE f.project_id = $1 AND j.status = 'processing'
                         LIMIT 1",
                        [mig.project_id.into()],
                    ))
                    .await
                    .map_err(|e| e.to_string())?;
                if processing_row.is_none() {
                    break;
                }
                sleep(Duration::from_secs(1)).await;
            }

            // 2. Snapshot known-present originals and ready variants (idempotent if restarting mid-preparing)
            let existing_items = project_migration_item::Entity::find()
                .filter(project_migration_item::Column::MigrationId.eq(mig.id))
                .all(&self.db)
                .await
                .map_err(|e| e.to_string())?;

            let now = chrono::Utc::now().naive_utc();
            if existing_items.is_empty() {
                let files = file::Entity::find()
                    .filter(file::Column::ProjectId.eq(mig.project_id))
                    .all(&self.db)
                    .await
                    .map_err(|e| e.to_string())?;

                let mut total_objects = 0i64;
                let mut total_bytes = 0i64;
                let txn = self.db.begin().await.map_err(|e| e.to_string())?;

                for f in files {
                    if f.original_status == "present" {
                        let bytes = f.original_bytes.unwrap_or(f.size);
                        total_objects += 1;
                        total_bytes += bytes;
                        let item = project_migration_item::ActiveModel {
                            id: Set(Uuid::new_v4()),
                            migration_id: Set(mig.id),
                            file_id: Set(f.id),
                            variant_id: Set(None),
                            object_key: Set(f.s3_key.clone()),
                            expected_bytes: Set(bytes),
                            expected_checksum: Set(f.content_hash.clone()),
                            status: Set("pending".to_string()),
                            error: Set(None),
                            updated_at: Set(now),
                        };
                        item.insert(&txn).await.map_err(|e| e.to_string())?;
                    }

                    let variants = file_variant::Entity::find()
                        .filter(file_variant::Column::FileId.eq(f.id))
                        .filter(file_variant::Column::Status.eq("ready"))
                        .all(&txn)
                        .await
                        .map_err(|e| e.to_string())?;

                    for v in variants {
                        let bytes = v.bytes.unwrap_or(0);
                        total_objects += 1;
                        total_bytes += bytes;
                        let item = project_migration_item::ActiveModel {
                            id: Set(Uuid::new_v4()),
                            migration_id: Set(mig.id),
                            file_id: Set(f.id),
                            variant_id: Set(Some(v.id)),
                            object_key: Set(v.object_key),
                            expected_bytes: Set(bytes),
                            expected_checksum: Set(None),
                            status: Set("pending".to_string()),
                            error: Set(None),
                            updated_at: Set(now),
                        };
                        item.insert(&txn).await.map_err(|e| e.to_string())?;
                    }
                }

                let mut active = mig.into_active_model();
                active.status = Set("paused_copying".to_string());
                active.total_objects = Set(total_objects);
                active.total_bytes = Set(total_bytes);
                active.updated_at = Set(now);
                mig = active.update(&txn).await.map_err(|e| e.to_string())?;
                txn.commit().await.map_err(|e| e.to_string())?;
            } else {
                let mut active = mig.into_active_model();
                active.status = Set("paused_copying".to_string());
                active.updated_at = Set(now);
                mig = active.update(&self.db).await.map_err(|e| e.to_string())?;
            }
        }

        let source_s3 = bucket_resolver()
            .resolve_bucket(&self.db, mig.source_bucket_id)
            .await
            .map_err(|e| e.to_string())?;
        let dest_s3 = bucket_resolver()
            .resolve_bucket(&self.db, mig.destination_bucket_id)
            .await
            .map_err(|e| e.to_string())?;

        // Process pending/copied items one by one (checkpointed after each item for safe resume)
        loop {
            // Re-check migration wasn't cancelled
            let fresh_mig = project_migration::Entity::find_by_id(mig.id)
                .one(&self.db)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("Migration record removed")?;
            if fresh_mig.status == "cancelled" {
                return Ok(());
            }

            let pending_items = project_migration_item::Entity::find()
                .filter(project_migration_item::Column::MigrationId.eq(mig.id))
                .filter(project_migration_item::Column::Status.is_in(["pending", "copied"]))
                .order_by_asc(project_migration_item::Column::Id)
                .all(&self.db)
                .await
                .map_err(|e| e.to_string())?;

            if pending_items.is_empty() {
                break;
            }

            for item in pending_items {
                // Re-check cancellation between items
                let check_mig = project_migration::Entity::find_by_id(mig.id)
                    .one(&self.db)
                    .await
                    .map_err(|e| e.to_string())?;
                if check_mig.as_ref().map(|m| m.status.as_str()) == Some("cancelled") {
                    return Ok(());
                }

                match copy_and_verify_item(&source_s3, &dest_s3, &item).await {
                    Ok(checksum) => {
                        let now = chrono::Utc::now().naive_utc();
                        let mut active_item = item.clone().into_active_model();
                        active_item.status = Set("verified".to_string());
                        active_item.expected_checksum = Set(Some(checksum));
                        active_item.error = Set(None);
                        active_item.updated_at = Set(now);
                        active_item.update(&self.db).await.map_err(|e| e.to_string())?;

                        self.refresh_migration_counters(mig.id).await?;
                    }
                    Err(err) => {
                        let now = chrono::Utc::now().naive_utc();
                        let mut active_item = item.into_active_model();
                        active_item.status = Set("failed".to_string());
                        active_item.error = Set(Some(err.clone()));
                        active_item.updated_at = Set(now);
                        active_item.update(&self.db).await.map_err(|e| e.to_string())?;
                        return Err(err);
                    }
                }
            }
        }

        // Verify ALL items are 'verified' before atomic cutover
        let unverified = project_migration_item::Entity::find()
            .filter(project_migration_item::Column::MigrationId.eq(mig.id))
            .filter(project_migration_item::Column::Status.ne("verified"))
            .one(&self.db)
            .await
            .map_err(|e| e.to_string())?;

        if unverified.is_some() {
            return Err("Unverified items remain; refusing cutover".to_string());
        }

        let now = chrono::Utc::now().naive_utc();
        let txn = self.db.begin().await.map_err(|e| e.to_string())?;

        txn.execute(Statement::from_sql_and_values(
            txn.get_database_backend(),
            "UPDATE projects SET bucket_id = $1, updated_at = $2 WHERE id = $3",
            [
                mig.destination_bucket_id.into(),
                now.into(),
                mig.project_id.into(),
            ],
        ))
        .await
        .map_err(|e| e.to_string())?;

        txn.execute(Statement::from_sql_and_values(
            txn.get_database_backend(),
            "UPDATE project_migrations
             SET status = 'completed',
                 retained_source_bytes = total_bytes,
                 completed_at = $1,
                 updated_at = $1
             WHERE id = $2",
            [now.into(), mig.id.into()],
        ))
        .await
        .map_err(|e| e.to_string())?;

        txn.commit().await.map_err(|e| e.to_string())?;

        bucket_resolver().invalidate(mig.source_bucket_id).await;
        bucket_resolver()
            .invalidate(mig.destination_bucket_id)
            .await;

        tracing::info!(
            migration_id = %mig.id,
            project_id = %mig.project_id,
            "Project bucket cutover completed successfully"
        );

        Ok(())
    }

    async fn refresh_migration_counters(&self, migration_id: Uuid) -> Result<(), String> {
        self.db
            .execute(Statement::from_sql_and_values(
                self.db.get_database_backend(),
                "UPDATE project_migrations pm
                 SET copied_objects = (SELECT COUNT(*) FROM project_migration_items WHERE migration_id = $1 AND status IN ('copied', 'verified')),
                     verified_objects = (SELECT COUNT(*) FROM project_migration_items WHERE migration_id = $1 AND status = 'verified'),
                     copied_bytes = COALESCE((SELECT SUM(expected_bytes) FROM project_migration_items WHERE migration_id = $1 AND status IN ('copied', 'verified')), 0),
                     updated_at = NOW() AT TIME ZONE 'utc'
                 WHERE pm.id = $1",
                [migration_id.into()],
            ))
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

async fn stream_sha256_and_len(
    s3: &S3Service,
    key: &str,
) -> Result<(String, i64), String> {
    let out = s3
        .get_object_stream(key, None)
        .await
        .map_err(|e| e.to_string())?;
    let mut reader = out.body.into_async_read();
    let mut hasher = Sha256::new();
    let mut total = 0i64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as i64;
    }
    Ok((format!("{:x}", hasher.finalize()), total))
}

async fn copy_and_verify_item(
    source_s3: &S3Service,
    dest_s3: &S3Service,
    item: &project_migration_item::Model,
) -> Result<String, String> {
    // 1. Measure source object via stream (or content_hash if known)
    let (source_sha, source_len) = stream_sha256_and_len(source_s3, &item.object_key).await?;
    if source_len != item.expected_bytes {
        return Err(format!(
            "Source object '{}' size mismatch (expected {}, found {})",
            item.object_key, item.expected_bytes, source_len
        ));
    }
    if let Some(ref expected_hash) = item.expected_checksum {
        if expected_hash != &source_sha {
            return Err(format!(
                "Source object '{}' checksum mismatch",
                item.object_key
            ));
        }
    }

    // 2. Check destination before writing to avoid overwriting unrelated destination objects
    match dest_s3.head_object(&item.object_key).await {
        HeadObjectOutcome::Found(dest_info) => {
            if dest_info.content_length != source_len {
                return Err(format!(
                    "Destination already contains an unrelated object at '{}' with different size ({} != {})",
                    item.object_key, dest_info.content_length, source_len
                ));
            }
            let (dest_sha, dest_len) = stream_sha256_and_len(dest_s3, &item.object_key).await?;
            if dest_len == source_len && dest_sha == source_sha {
                return Ok(source_sha);
            }
            return Err(format!(
                "Destination already contains a conflicting object at '{}' with different checksum",
                item.object_key
            ));
        }
        HeadObjectOutcome::Missing => {}
        HeadObjectOutcome::Unresolved(err) => {
            return Err(format!("Failed to check destination key '{}': {}", item.object_key, err));
        }
    }

    // 3. Copy object without changing key
    if source_s3.shares_provider_endpoint(dest_s3) {
        if let Err(_e) = dest_s3
            .copy_object_from(&source_s3.bucket_name, &item.object_key, &item.object_key)
            .await
        {
            // Fallback to bounded streaming copy if server-side copy across credentials isn't permitted
            bounded_stream_copy(source_s3, dest_s3, &item.object_key, source_len).await?;
        }
    } else {
        bounded_stream_copy(source_s3, dest_s3, &item.object_key, source_len).await?;
    }

    // 4. Verify destination object size & SHA-256 checksum via streamed read
    let (dest_sha, dest_len) = stream_sha256_and_len(dest_s3, &item.object_key).await?;
    if dest_len != source_len || dest_sha != source_sha {
        return Err(format!(
            "Verification failed for '{}': size/checksum mismatch after copy",
            item.object_key
        ));
    }

    Ok(source_sha)
}

async fn bounded_stream_copy(
    source_s3: &S3Service,
    dest_s3: &S3Service,
    key: &str,
    expected_len: i64,
) -> Result<(), String> {
    let out = source_s3
        .get_object_stream(key, None)
        .await
        .map_err(|e| e.to_string())?;
    let content_type = out
        .content_type()
        .map(|s| s.to_string())
        .unwrap_or_else(|| "application/octet-stream".to_string());

    if expected_len <= 16 * 1024 * 1024 {
        let bytes = out
            .body
            .collect()
            .await
            .map_err(|e| e.to_string())?
            .into_bytes()
            .to_vec();
        dest_s3
            .put_object(key, bytes, &content_type)
            .await
            .map_err(|e| e.to_string())
    } else {
        // Spool large objects to a temporary file to bound RAM usage
        let temp_path = std::env::temp_dir().join(format!("mbk_mig_{}", Uuid::new_v4()));
        let mut reader = out.body.into_async_read();
        let mut file = tokio::fs::File::create(&temp_path)
            .await
            .map_err(|e| e.to_string())?;
        tokio::io::copy(&mut reader, &mut file)
            .await
            .map_err(|e| e.to_string())?;
        drop(file);

        let body = ByteStream::from_path(&temp_path)
            .await
            .map_err(|e| e.to_string())?;
        let res = dest_s3
            .put_object_stream(key, body, Some(expected_len), Some(&content_type))
            .await
            .map_err(|e| e.to_string());
        let _ = tokio::fs::remove_file(&temp_path).await;
        res
    }
}
