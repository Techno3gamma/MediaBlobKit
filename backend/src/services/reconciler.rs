use futures::stream::{self, StreamExt};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, QuerySelect, Set, Statement, TransactionTrait,
};
use sea_orm::sea_query::{LockBehavior, LockType};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::sleep;
use uuid::Uuid;

use crate::entities::{file, file_variant, project, storage_reconciliation_task};
use crate::error::AppError;
use crate::services::s3::{bucket_resolver, HeadObjectOutcome};
use crate::services::storage_accounting::recompute_project_storage_used;
use crate::utils::extract_s3_key_for_bucket;

static RECONCILER_NOTIFY: OnceLock<Notify> = OnceLock::new();

pub fn reconciler_notify() -> &'static Notify {
    RECONCILER_NOTIFY.get_or_init(Notify::new)
}

pub async fn enqueue_recalculation(
    db: &DatabaseConnection,
    project_id: Uuid,
) -> Result<storage_reconciliation_task::Model, AppError> {
    let proj = project::Entity::find_by_id(project_id)
        .filter(project::Column::DeletedAt.is_null())
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("Project not found".to_string()))?;

    if proj.bucket_id.is_none() {
        return Err(AppError::Conflict(
            "Project has no storage bucket assigned".to_string(),
        ));
    }

    // Check if already running or pending
    if let Some(existing) = storage_reconciliation_task::Entity::find()
        .filter(storage_reconciliation_task::Column::ProjectId.eq(project_id))
        .filter(storage_reconciliation_task::Column::Status.is_in(["pending", "running"]))
        .one(db)
        .await?
    {
        reconciler_notify().notify_one();
        return Ok(existing);
    }

    let now = chrono::Utc::now().naive_utc();
    let total_files = file::Entity::find()
        .filter(file::Column::ProjectId.eq(project_id))
        .all(db)
        .await?
        .len() as i64;

    let task = storage_reconciliation_task::ActiveModel {
        id: Set(Uuid::new_v4()),
        project_id: Set(project_id),
        status: Set("pending".to_string()),
        last_file_id: Set(None),
        total_files: Set(total_files),
        scanned_files: Set(0),
        unresolved_count: Set(0),
        missing_count: Set(0),
        last_error: Set(None),
        started_at: Set(None),
        completed_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    };
    let created = task.insert(db).await?;
    reconciler_notify().notify_one();
    Ok(created)
}

pub struct ReconcilerService {
    db: DatabaseConnection,
}

impl ReconcilerService {
    pub fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }

    pub async fn run(&self) {
        if let Err(e) = self.recover_stuck_tasks().await {
            tracing::error!("Failed to recover stuck reconciliation tasks: {}", e);
        }

        loop {
            match self.claim_next_task().await {
                Ok(Some(task)) => {
                    if let Err(e) = self.process_task(task.clone()).await {
                        tracing::error!(task_id = %task.id, error = %e, "Reconciliation task failed");
                        let mut active = task.into_active_model();
                        active.status = Set("incomplete".to_string());
                        active.last_error = Set(Some(e));
                        active.updated_at = Set(chrono::Utc::now().naive_utc());
                        let _ = active.update(&self.db).await;
                    }
                }
                Ok(None) => {
                    tokio::select! {
                        _ = reconciler_notify().notified() => {}
                        _ = sleep(Duration::from_secs(5)) => {}
                    }
                }
                Err(e) => {
                    tracing::error!("Reconciler poll error: {}", e);
                    sleep(Duration::from_secs(5)).await;
                }
            }
        }
    }

    async fn recover_stuck_tasks(&self) -> Result<(), String> {
        self.db
            .execute_unprepared(
                "UPDATE storage_reconciliation_tasks SET status = 'pending' WHERE status = 'running'",
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn claim_next_task(&self) -> Result<Option<storage_reconciliation_task::Model>, String> {
        let txn = self.db.begin().await.map_err(|e| e.to_string())?;

        // Find pending tasks whose project has a bucket_id assigned
        let pending = storage_reconciliation_task::Entity::find()
            .filter(storage_reconciliation_task::Column::Status.eq("pending"))
            .order_by_asc(storage_reconciliation_task::Column::CreatedAt)
            .lock_with_behavior(LockType::Update, LockBehavior::SkipLocked)
            .all(&txn)
            .await
            .map_err(|e| e.to_string())?;

        let mut chosen = None;
        for t in pending {
            if let Some(proj) = project::Entity::find_by_id(t.project_id)
                .one(&txn)
                .await
                .map_err(|e| e.to_string())?
            {
                if proj.bucket_id.is_some() {
                    chosen = Some(t);
                    break;
                }
            }
        }

        let Some(task) = chosen else {
            return Ok(None);
        };

        let now = chrono::Utc::now().naive_utc();
        let total_files = if task.started_at.is_none() {
            let cnt_row = txn
                .query_one(Statement::from_sql_and_values(
                    txn.get_database_backend(),
                    "SELECT COUNT(*)::BIGINT AS cnt FROM files WHERE project_id = $1",
                    [task.project_id.into()],
                ))
                .await
                .map_err(|e| e.to_string())?;
            cnt_row
                .and_then(|r| r.try_get("", "cnt").ok())
                .unwrap_or(0)
        } else {
            task.total_files
        };

        let mut active = task.into_active_model();
        active.status = Set("running".to_string());
        active.total_files = Set(total_files);
        if active.started_at.as_ref().is_none() {
            active.started_at = Set(Some(now));
        }
        active.updated_at = Set(now);
        let updated = active.update(&txn).await.map_err(|e| e.to_string())?;
        txn.commit().await.map_err(|e| e.to_string())?;

        Ok(Some(updated))
    }

    async fn process_task(&self, mut task: storage_reconciliation_task::Model) -> Result<(), String> {
        let (_proj, bucket, s3) = bucket_resolver()
            .resolve_for_project(&self.db, task.project_id)
            .await
            .map_err(|e| e.to_string())?;

        let scan_started_at = task
            .started_at
            .unwrap_or_else(|| chrono::Utc::now().naive_utc());

        loop {
            let mut query = file::Entity::find()
                .filter(file::Column::ProjectId.eq(task.project_id))
                .order_by_asc(file::Column::Id)
                .limit(25);

            if let Some(last_id) = task.last_file_id {
                query = query.filter(file::Column::Id.gt(last_id));
            }

            let batch = query.all(&self.db).await.map_err(|e| e.to_string())?;
            if batch.is_empty() {
                break;
            }

            let last_in_batch = batch.last().unwrap().id;
            let batch_len = batch.len() as i64;

            let db_ref = &self.db;
            let s3_ref = &s3;
            let bucket_name = &bucket.bucket_name;

            let results: Vec<(i64, i64, Option<String>)> = stream::iter(batch)
                .map(|f| async move {
                    reconcile_single_file(db_ref, s3_ref, bucket_name, &f, scan_started_at).await
                })
                .buffer_unordered(4)
                .collect()
                .await;

            let mut batch_unresolved = 0i64;
            let mut batch_missing = 0i64;
            let mut last_err = task.last_error.clone();
            for (unres, miss, err) in results {
                batch_unresolved += unres;
                batch_missing += miss;
                if err.is_some() {
                    last_err = err;
                }
            }

            let now = chrono::Utc::now().naive_utc();
            let mut active = task.clone().into_active_model();
            active.last_file_id = Set(Some(last_in_batch));
            active.scanned_files = Set(task.scanned_files + batch_len);
            active.unresolved_count = Set(task.unresolved_count + batch_unresolved);
            active.missing_count = Set(task.missing_count + batch_missing);
            active.last_error = Set(last_err);
            active.updated_at = Set(now);
            task = active.update(&self.db).await.map_err(|e| e.to_string())?;
        }

        // Recompute project storage_used_bytes from verified inventory
        recompute_project_storage_used(&self.db, task.project_id)
            .await
            .map_err(|e| e.to_string())?;

        let now = chrono::Utc::now().naive_utc();
        let final_status = if task.unresolved_count > 0 {
            "incomplete"
        } else {
            "completed"
        };

        let mut active = task.into_active_model();
        active.status = Set(final_status.to_string());
        active.completed_at = Set(Some(now));
        active.updated_at = Set(now);
        active.update(&self.db).await.map_err(|e| e.to_string())?;

        Ok(())
    }
}

async fn reconcile_single_file(
    db: &DatabaseConnection,
    s3: &crate::services::s3::S3Service,
    bucket_name: &str,
    f: &file::Model,
    scan_started_at: chrono::NaiveDateTime,
) -> (i64, i64, Option<String>) {
    let mut unresolved = 0i64;
    let mut missing = 0i64;
    let mut last_err = None;

    // 1. Check original object via S3 HEAD (unless intentionally deleted)
    if f.original_status != "deleted" {
        match s3.head_object(&f.s3_key).await {
            HeadObjectOutcome::Found(info) => {
                let _ = db
                    .execute(Statement::from_sql_and_values(
                        db.get_database_backend(),
                        "UPDATE files
                         SET original_status = 'present', original_bytes = $1
                         WHERE id = $2 AND updated_at = $3",
                        [info.content_length.into(), f.id.into(), f.updated_at.into()],
                    ))
                    .await;
            }
            HeadObjectOutcome::Missing => {
                missing += 1;
                let _ = db
                    .execute(Statement::from_sql_and_values(
                        db.get_database_backend(),
                        "UPDATE files
                         SET original_status = 'missing', original_bytes = NULL
                         WHERE id = $1 AND updated_at = $2 AND original_status <> 'deleted'",
                        [f.id.into(), f.updated_at.into()],
                    ))
                    .await;
            }
            HeadObjectOutcome::Unresolved(err) => {
                unresolved += 1;
                last_err = Some(err);
                let _ = db
                    .execute(Statement::from_sql_and_values(
                        db.get_database_backend(),
                        "UPDATE files
                         SET original_status = 'unknown', original_bytes = NULL
                         WHERE id = $1 AND updated_at = $2 AND original_status <> 'deleted'",
                        [f.id.into(), f.updated_at.into()],
                    ))
                    .await;
            }
        }
    }

    // 2. Collect variant entries from both file_variants and legacy variants_json
    let existing_variants = file_variant::Entity::find()
        .filter(file_variant::Column::FileId.eq(f.id))
        .all(db)
        .await
        .unwrap_or_default();

    let mut existing_by_name: HashMap<String, file_variant::Model> = existing_variants
        .into_iter()
        .map(|v| (v.name.clone(), v))
        .collect();

    let mut targets: HashMap<String, String> = HashMap::new();
    for (name, v) in &existing_by_name {
        // Skip rows updated after scan started or currently pending
        if v.status == "pending" || v.updated_at > scan_started_at {
            continue;
        }
        targets.insert(name.clone(), v.object_key.clone());
    }
    if let Some(legacy_map) = f.variants_json.as_object() {
        for (name, val) in legacy_map {
            if let Some(existing) = existing_by_name.get(name) {
                if existing.status == "pending" || existing.updated_at > scan_started_at {
                    continue;
                }
            }
            if !targets.contains_key(name) {
                if let Some(url_or_key) = val.as_str() {
                    let key = extract_s3_key_for_bucket(url_or_key, bucket_name);
                    if !key.is_empty() {
                        targets.insert(name.clone(), key);
                    }
                }
            }
        }
    }

    for (v_name, obj_key) in targets {
        let now = chrono::Utc::now().naive_utc();
        let outcome = s3.head_object(&obj_key).await;
        let existing_opt = existing_by_name.remove(&v_name);

        match outcome {
            HeadObjectOutcome::Found(info) => {
                if let Some(existing) = existing_opt {
                    let mut active = existing.into_active_model();
                    active.object_key = Set(obj_key);
                    active.bytes = Set(Some(info.content_length));
                    if active.mime_type.as_ref().is_none() {
                        active.mime_type = Set(info.content_type);
                    }
                    active.status = Set("ready".to_string());
                    active.updated_at = Set(now);
                    let _ = active.update(db).await;
                } else {
                    let model = file_variant::ActiveModel {
                        id: Set(Uuid::new_v4()),
                        file_id: Set(f.id),
                        name: Set(v_name),
                        object_key: Set(obj_key),
                        bytes: Set(Some(info.content_length)),
                        mime_type: Set(info.content_type),
                        width: Set(None),
                        height: Set(None),
                        config_json: Set(None),
                        source: Set("legacy".to_string()),
                        status: Set("ready".to_string()),
                        created_at: Set(now),
                        updated_at: Set(now),
                    };
                    let _ = model.insert(db).await;
                }
            }
            HeadObjectOutcome::Missing => {
                missing += 1;
                if let Some(existing) = existing_opt {
                    let mut active = existing.into_active_model();
                    active.status = Set("missing".to_string());
                    active.bytes = Set(None);
                    active.updated_at = Set(now);
                    let _ = active.update(db).await;
                } else {
                    let model = file_variant::ActiveModel {
                        id: Set(Uuid::new_v4()),
                        file_id: Set(f.id),
                        name: Set(v_name),
                        object_key: Set(obj_key),
                        bytes: Set(None),
                        mime_type: Set(None),
                        width: Set(None),
                        height: Set(None),
                        config_json: Set(None),
                        source: Set("legacy".to_string()),
                        status: Set("missing".to_string()),
                        created_at: Set(now),
                        updated_at: Set(now),
                    };
                    let _ = model.insert(db).await;
                }
            }
            HeadObjectOutcome::Unresolved(err) => {
                unresolved += 1;
                last_err = Some(err);
                if let Some(existing) = existing_opt {
                    let mut active = existing.into_active_model();
                    active.status = Set("unknown".to_string());
                    active.bytes = Set(None);
                    active.updated_at = Set(now);
                    let _ = active.update(db).await;
                } else {
                    let model = file_variant::ActiveModel {
                        id: Set(Uuid::new_v4()),
                        file_id: Set(f.id),
                        name: Set(v_name),
                        object_key: Set(obj_key),
                        bytes: Set(None),
                        mime_type: Set(None),
                        width: Set(None),
                        height: Set(None),
                        config_json: Set(None),
                        source: Set("legacy".to_string()),
                        status: Set("unknown".to_string()),
                        created_at: Set(now),
                        updated_at: Set(now),
                    };
                    let _ = model.insert(db).await;
                }
            }
        }
    }

    (unresolved, missing, last_err)
}
