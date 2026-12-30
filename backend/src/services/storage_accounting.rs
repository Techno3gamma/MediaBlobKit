use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, Statement,
    TransactionTrait,
};
use uuid::Uuid;

use crate::entities::{api_key, project, project_migration};
use crate::error::AppError;
use crate::models::settings::ApiKeyVariantLimits;

/// Checks that the project exists, is not deleted, has a mapped bucket, and is not paused for migration.
pub async fn ensure_project_writable(
    db: &DatabaseConnection,
    project_id: Uuid,
) -> Result<project::Model, AppError> {
    let proj = project::Entity::find_by_id(project_id)
        .filter(project::Column::DeletedAt.is_null())
        .one(db)
        .await
        .map_err(AppError::DatabaseError)?
        .ok_or_else(|| AppError::NotFound("Project not found".to_string()))?;

    if proj.bucket_id.is_none() {
        return Err(AppError::Conflict(
            "Project has no storage bucket assigned. Map legacy storage in Settings first."
                .to_string(),
        ));
    }

    let active_migration = project_migration::Entity::find()
        .filter(project_migration::Column::ProjectId.eq(project_id))
        .filter(project_migration::Column::Status.is_in(["preparing", "paused_copying", "verifying", "failed"]))
        .one(db)
        .await
        .map_err(AppError::DatabaseError)?;

    if active_migration.is_some() {
        return Err(AppError::Conflict(
            "Project writes are paused while storage migration is active".to_string(),
        ));
    }

    Ok(proj)
}

/// Atomically reserve storage bytes against a project's storage quota before uploading to S3.
pub async fn reserve_storage(
    db: &DatabaseConnection,
    project_id: Uuid,
    bytes: i64,
) -> Result<(), AppError> {
    if bytes <= 0 {
        return Ok(());
    }

    let res = db
        .execute(Statement::from_sql_and_values(
            db.get_database_backend(),
            "UPDATE projects
             SET storage_reserved_bytes = storage_reserved_bytes + $1
             WHERE id = $2
               AND deleted_at IS NULL
               AND (storage_limit_bytes = -1 OR storage_used_bytes + storage_reserved_bytes + $1 <= storage_limit_bytes)",
            [bytes.into(), project_id.into()],
        ))
        .await
        .map_err(AppError::DatabaseError)?;

    if res.rows_affected() == 0 {
        let proj = project::Entity::find_by_id(project_id)
            .one(db)
            .await
            .map_err(AppError::DatabaseError)?;
        match proj {
            None => return Err(AppError::NotFound("Project not found".to_string())),
            Some(p) => {
                return Err(AppError::BadRequest(format!(
                    "Storage quota exceeded: used {} + reserved {} + requested {} > limit {}",
                    p.storage_used_bytes, p.storage_reserved_bytes, bytes, p.storage_limit_bytes
                )));
            }
        }
    }

    Ok(())
}

/// Release a previously reserved byte amount (e.g. on upload failure or unused reservation).
pub async fn release_storage_reservation<C: ConnectionTrait>(
    conn: &C,
    project_id: Uuid,
    reserved_bytes: i64,
) -> Result<(), AppError> {
    if reserved_bytes <= 0 {
        return Ok(());
    }
    conn.execute(Statement::from_sql_and_values(
        conn.get_database_backend(),
        "UPDATE projects
         SET storage_reserved_bytes = GREATEST(0, storage_reserved_bytes - $1)
         WHERE id = $2",
        [reserved_bytes.into(), project_id.into()],
    ))
    .await
    .map_err(AppError::DatabaseError)?;
    Ok(())
}

/// Convert a storage reservation into confirmed storage usage (supports replacement delta).
pub async fn commit_storage_reservation<C: ConnectionTrait>(
    conn: &C,
    project_id: Uuid,
    reserved_bytes: i64,
    used_delta_bytes: i64,
) -> Result<(), AppError> {
    conn.execute(Statement::from_sql_and_values(
        conn.get_database_backend(),
        "UPDATE projects
         SET storage_reserved_bytes = GREATEST(0, storage_reserved_bytes - $1),
             storage_used_bytes = GREATEST(0, storage_used_bytes + $2)
         WHERE id = $3",
        [
            reserved_bytes.max(0).into(),
            used_delta_bytes.into(),
            project_id.into(),
        ],
    ))
    .await
    .map_err(AppError::DatabaseError)?;
    Ok(())
}

/// Adjust storage_used_bytes by a confirmed delta (positive or negative).
pub async fn adjust_storage_used<C: ConnectionTrait>(
    conn: &C,
    project_id: Uuid,
    delta_bytes: i64,
) -> Result<(), AppError> {
    if delta_bytes == 0 {
        return Ok(());
    }
    conn.execute(Statement::from_sql_and_values(
        conn.get_database_backend(),
        "UPDATE projects
         SET storage_used_bytes = GREATEST(0, storage_used_bytes + $1)
         WHERE id = $2",
        [delta_bytes.into(), project_id.into()],
    ))
    .await
    .map_err(AppError::DatabaseError)?;
    Ok(())
}

/// Recompute project storage_used_bytes from verified inventory (present originals + ready variants).
pub async fn recompute_project_storage_used<C: ConnectionTrait>(
    conn: &C,
    project_id: Uuid,
) -> Result<i64, AppError> {
    let row = conn
        .query_one(Statement::from_sql_and_values(
            conn.get_database_backend(),
            "SELECT
                COALESCE((SELECT SUM(COALESCE(original_bytes, 0)) FROM files WHERE project_id = $1 AND original_status = 'present'), 0)::BIGINT
                +
                COALESCE((SELECT SUM(COALESCE(fv.bytes, 0)) FROM file_variants fv INNER JOIN files f ON f.id = fv.file_id WHERE f.project_id = $1 AND fv.status = 'ready'), 0)::BIGINT
                AS total_bytes",
            [project_id.into()],
        ))
        .await
        .map_err(AppError::DatabaseError)?;

    let total: i64 = row
        .and_then(|r| r.try_get("", "total_bytes").ok())
        .unwrap_or(0);

    conn.execute(Statement::from_sql_and_values(
        conn.get_database_backend(),
        "UPDATE projects SET storage_used_bytes = $1 WHERE id = $2",
        [total.into(), project_id.into()],
    ))
    .await
    .map_err(AppError::DatabaseError)?;

    Ok(total)
}

/// Atomically reserve transform quota on the project AND daily transform quota on the API key (if any).
pub async fn reserve_transforms(
    db: &DatabaseConnection,
    project_id: Uuid,
    api_key_id: Option<Uuid>,
    key_limits: Option<&ApiKeyVariantLimits>,
    transform_count: i64,
) -> Result<(), AppError> {
    if transform_count <= 0 {
        return Ok(());
    }

    let txn = db.begin().await.map_err(AppError::DatabaseError)?;

    if let Some(key_id) = api_key_id {
        if let Some(limits) = key_limits {
            let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
            let key_row = api_key::Entity::find_by_id(key_id)
                .one(&txn)
                .await
                .map_err(AppError::DatabaseError)?
                .ok_or_else(|| AppError::Unauthorized("API Key not found".to_string()))?;

            let current_used = if key_row.daily_transforms_date.as_deref() == Some(today.as_str()) {
                key_row.daily_transforms_used as i64
            } else {
                0
            };

            if current_used + transform_count > limits.max_daily_transforms as i64 {
                return Err(AppError::TooManyRequests(format!(
                    "API key daily transform limit exceeded ({} + {} > {})",
                    current_used, transform_count, limits.max_daily_transforms
                )));
            }

            let new_used = (current_used + transform_count) as i32;
            txn.execute(Statement::from_sql_and_values(
                txn.get_database_backend(),
                "UPDATE api_keys SET daily_transforms_used = $1, daily_transforms_date = $2 WHERE id = $3",
                [new_used.into(), today.into(), key_id.into()],
            ))
            .await
            .map_err(AppError::DatabaseError)?;
        }
    }

    let res = txn
        .execute(Statement::from_sql_and_values(
            txn.get_database_backend(),
            "UPDATE projects
             SET transforms_used = transforms_used + $1,
                 transforms_total = transforms_total + $1
             WHERE id = $2
               AND deleted_at IS NULL
               AND (transforms_limit = -1 OR transforms_used + $1 <= transforms_limit)",
            [transform_count.into(), project_id.into()],
        ))
        .await
        .map_err(AppError::DatabaseError)?;

    if res.rows_affected() == 0 {
        return Err(AppError::BadRequest(
            "Transform quota exceeded for project".to_string(),
        ));
    }

    txn.commit().await.map_err(AppError::DatabaseError)?;
    Ok(())
}
