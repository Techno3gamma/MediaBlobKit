use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    Set, Statement, TransactionTrait,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::sleep;
use uuid::Uuid;

use crate::entities::{file, file_variant, job, project};
use crate::models::settings::{ProjectSettings, VariantConfig};
use crate::routes::jobs::JobResponse;
use crate::services::broadcaster::Broadcaster;
use crate::services::s3::bucket_resolver;
use crate::services::storage_accounting::{
    adjust_storage_used, commit_storage_reservation, release_storage_reservation, reserve_storage,
};
use crate::utils::image_processor;

#[derive(Clone)]
pub struct Worker {
    db: DatabaseConnection,
    semaphore: Arc<Semaphore>,
    broadcaster: Broadcaster,
}

impl Worker {
    pub async fn new(db: DatabaseConnection, broadcaster: Broadcaster) -> Self {
        let config = crate::config::get_config();
        let semaphore = Arc::new(Semaphore::new(config.worker_concurrency));
        Self {
            db,
            semaphore,
            broadcaster,
        }
    }

    pub async fn run(&self) {
        tracing::info!(
            concurrency = crate::config::get_config().worker_concurrency,
            "Worker started"
        );

        if let Err(e) = self.recover_stuck_jobs().await {
            tracing::error!("Failed to recover stuck jobs: {}", e);
        }

        loop {
            let permit = match self.semaphore.clone().acquire_owned().await {
                Ok(p) => p,
                Err(e) => {
                    tracing::error!("Semaphore error: {}", e);
                    break;
                }
            };

            match self.claim_next_job().await {
                Ok(Some(job_model)) => {
                    let worker = self.clone();
                    tokio::spawn(async move {
                        worker.perform_job(job_model, permit).await;
                    });
                }
                Ok(None) => {
                    drop(permit);
                    sleep(Duration::from_secs(2)).await;
                }
                Err(e) => {
                    tracing::error!("Worker error: {}", e);
                    drop(permit);
                    sleep(Duration::from_secs(5)).await;
                }
            }
        }
    }

    async fn recover_stuck_jobs(&self) -> Result<(), String> {
        job::Entity::update_many()
            .col_expr(job::Column::Status, Expr::value("pending"))
            .filter(job::Column::Status.eq("processing"))
            .exec(&self.db)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn claim_next_job(&self) -> Result<Option<job::Model>, String> {
        let txn = self.db.begin().await.map_err(|e| e.to_string())?;
        let now = chrono::Utc::now().naive_utc();

        // Only claim jobs whose project has a mapped bucket and NO active storage migration
        let row = txn
            .query_one(Statement::from_sql_and_values(
                txn.get_database_backend(),
                "SELECT j.id
                 FROM jobs j
                 INNER JOIN files f ON f.id = j.file_id
                 INNER JOIN projects p ON p.id = f.project_id
                 WHERE j.status = 'pending'
                   AND j.updated_at <= $1
                   AND p.bucket_id IS NOT NULL
                   AND p.deleted_at IS NULL
                   AND NOT EXISTS (
                       SELECT 1 FROM project_migrations pm
                       WHERE pm.project_id = p.id
                         AND pm.status IN ('preparing', 'paused_copying', 'verifying', 'failed')
                   )
                 ORDER BY j.created_at ASC
                 LIMIT 1
                 FOR UPDATE OF j SKIP LOCKED",
                [now.into()],
            ))
            .await
            .map_err(|e| e.to_string())?;

        let Some(r) = row else {
            return Ok(None);
        };
        let job_id: Uuid = r.try_get("", "id").map_err(|e| e.to_string())?;

        let job_model = job::Entity::find_by_id(job_id)
            .one(&txn)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Claimed job disappeared".to_string())?;

        let mut job_active: job::ActiveModel = job_model.clone().into();
        job_active.status = Set("processing".to_string());
        job_active.updated_at = Set(now);
        let updated = job_active.update(&txn).await.map_err(|e| e.to_string())?;
        txn.commit().await.map_err(|e| e.to_string())?;

        self.broadcaster.send(JobResponse::from(updated.clone()));
        Ok(Some(updated))
    }

    async fn perform_job(&self, job_model: job::Model, _permit: OwnedSemaphorePermit) {
        let start = std::time::Instant::now();
        match self.handle_job(&job_model).await {
            Ok(_) => {
                tracing::info!(
                    job_id = %job_model.id,
                    elapsed_ms = start.elapsed().as_millis(),
                    "Job completed"
                );
                let mut job_active: job::ActiveModel = job_model.into();
                job_active.status = Set("completed".to_string());
                job_active.updated_at = Set(chrono::Utc::now().naive_utc());
                if let Ok(updated) = job_active.update(&self.db).await {
                    self.broadcaster.send(JobResponse::from(updated));
                }
            }
            Err(e) => {
                tracing::warn!(job_id = %job_model.id, error = %e, "Job failed");
                let payload = job_model.payload.clone();
                let current_attempts = job_model.attempt_count + 1;
                let max_retries = job_model.max_retries;
                let file_id = job_model.file_id;

                let mut job_active: job::ActiveModel = job_model.into();
                job_active.attempt_count = Set(current_attempts);

                if current_attempts < max_retries {
                    let backoff_secs = 30 * current_attempts as i64;
                    let next_try =
                        chrono::Utc::now().naive_utc() + chrono::Duration::seconds(backoff_secs);
                    job_active.status = Set("pending".to_string());
                    job_active.updated_at = Set(next_try);
                } else {
                    job_active.status = Set("failed".to_string());
                    job_active.payload = Set(serde_json::json!({
                        "error": e,
                        "original_payload": payload
                    }));
                    job_active.updated_at = Set(chrono::Utc::now().naive_utc());

                    // Mark pending targeted variants as failed
                    if let Some(v_map) = payload.get("variants").and_then(|v| v.as_object()) {
                        let names: Vec<String> = v_map.keys().cloned().collect();
                        if !names.is_empty() {
                            let _ = file_variant::Entity::update_many()
                                .col_expr(file_variant::Column::Status, Expr::value("failed"))
                                .filter(file_variant::Column::FileId.eq(file_id))
                                .filter(file_variant::Column::Name.is_in(names))
                                .filter(file_variant::Column::Status.eq("pending"))
                                .exec(&self.db)
                                .await;
                        }
                    }
                    let _ = file::Entity::update_many()
                        .col_expr(file::Column::Status, Expr::value("error"))
                        .filter(file::Column::Id.eq(file_id))
                        .filter(file::Column::Status.eq("processing"))
                        .exec(&self.db)
                        .await;
                }

                if let Ok(updated) = job_active.update(&self.db).await {
                    self.broadcaster.send(JobResponse::from(updated));
                }
            }
        }
    }

    async fn handle_job(&self, job: &job::Model) -> Result<(), String> {
        let payload = job.payload.as_object().ok_or("Invalid payload")?;

        if let Some(job_type) = payload.get("type").and_then(|v| v.as_str()) {
            match job_type {
                "sync_project_variants" => self.handle_sync_project_variants(job).await,
                "sync_file_variants" => self.handle_sync_file_variants(job).await,
                "generate_variants" => self.handle_additive_variants(job).await,
                _ => Err(format!("Unknown job type: {}", job_type)),
            }
        } else if payload.contains_key("variants") {
            self.handle_additive_variants(job).await
        } else {
            Err("Unknown job payload structure".to_string())
        }
    }

    async fn handle_sync_project_variants(&self, job: &job::Model) -> Result<(), String> {
        let payload = job.payload.as_object().unwrap();
        let project_id_str = payload
            .get("project_id")
            .and_then(|v| v.as_str())
            .ok_or("Missing project_id")?;
        let project_id = Uuid::parse_str(project_id_str).map_err(|e| e.to_string())?;

        let project = project::Entity::find_by_id(project_id)
            .one(&self.db)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("Project not found")?;

        let settings = project
            .settings
            .as_object()
            .ok_or("Invalid project settings")?;
        let variants_json = settings
            .get("variants")
            .cloned()
            .unwrap_or(serde_json::json!({}));

        let files = file::Entity::find()
            .filter(file::Column::ProjectId.eq(project_id))
            .filter(file::Column::MimeType.starts_with("image/"))
            .filter(file::Column::MimeType.ne("image/svg+xml"))
            .filter(file::Column::OriginalStatus.eq("present"))
            .all(&self.db)
            .await
            .map_err(|e| e.to_string())?;

        for f in files {
            let job_payload = serde_json::json!({
                "type": "sync_file_variants",
                "file_id": f.id.to_string(),
                "variants_config": variants_json
            });

            let job = job::ActiveModel {
                id: Set(Uuid::new_v4()),
                file_id: Set(f.id),
                status: Set("pending".to_string()),
                payload: Set(job_payload),
                attempt_count: Set(0),
                max_retries: Set(3),
                created_at: Set(chrono::Utc::now().naive_utc()),
                updated_at: Set(chrono::Utc::now().naive_utc()),
            };
            job.insert(&self.db).await.map_err(|e| e.to_string())?;
        }

        Ok(())
    }

    async fn handle_sync_file_variants(&self, job: &job::Model) -> Result<(), String> {
        let payload = job.payload.as_object().unwrap();
        let variants_config_json = payload
            .get("variants_config")
            .or_else(|| payload.get("variants"))
            .ok_or("Missing variants_config")?;
        let target_variants: HashMap<String, VariantConfig> =
            serde_json::from_value(variants_config_json.clone()).map_err(|e| e.to_string())?;

        let f = file::Entity::find_by_id(job.file_id)
            .one(&self.db)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("File not found")?;

        let sources: HashMap<String, String> = target_variants
            .keys()
            .map(|k| (k.clone(), "preset".to_string()))
            .collect();

        self.process_variants_for_file(&f, target_variants, &sources, true)
            .await
    }

    async fn handle_additive_variants(&self, job: &job::Model) -> Result<(), String> {
        let payload = job.payload.as_object().ok_or("Invalid payload")?;
        let variants_json = payload.get("variants").ok_or("No variants in payload")?;
        let variants: HashMap<String, VariantConfig> =
            serde_json::from_value(variants_json.clone()).map_err(|e| e.to_string())?;

        let default_source = payload
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("preset")
            .to_string();

        let mut sources: HashMap<String, String> = payload
            .get("sources")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        for name in variants.keys() {
            sources
                .entry(name.clone())
                .or_insert_with(|| default_source.clone());
        }

        let f = file::Entity::find_by_id(job.file_id)
            .one(&self.db)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("File not found")?;

        self.process_variants_for_file(&f, variants, &sources, false)
            .await
    }

    /// Process target variants for a file.
    /// When `is_preset_sync == true`, stale preset/legacy variants not in `variants` are removed,
    /// while all `dynamic` variants are preserved intact.
    /// When `is_preset_sync == false` (additive generation), all existing variants are preserved.
    async fn process_variants_for_file(
        &self,
        file: &file::Model,
        variants: HashMap<String, VariantConfig>,
        sources: &HashMap<String, String>,
        is_preset_sync: bool,
    ) -> Result<(), String> {
        if file.original_status != "present" {
            return Err(format!(
                "Cannot process variants: original status is '{}'",
                file.original_status
            ));
        }

        let (proj, _bucket, s3) = bucket_resolver()
            .resolve_for_project(&self.db, file.project_id)
            .await
            .map_err(|e| e.to_string())?;

        let settings: ProjectSettings =
            serde_json::from_value(proj.settings.clone()).unwrap_or_default();

        let original_data = s3.get_object(&file.s3_key).await.map_err(|e| e.to_string())?;

        let existing_rows = file_variant::Entity::find()
            .filter(file_variant::Column::FileId.eq(file.id))
            .all(&self.db)
            .await
            .map_err(|e| e.to_string())?;

        let mut existing_by_name: HashMap<String, file_variant::Model> = existing_rows
            .into_iter()
            .map(|v| (v.name.clone(), v))
            .collect();

        let mut processed_count = 0usize;

        for (variant_name, config) in &variants {
            let norm_cfg = config.normalized();
            let orig_clone = original_data.clone();
            let cfg_clone = norm_cfg.clone();

            let meta = tokio::task::spawn_blocking(move || {
                image_processor::process_image_with_meta(&orig_clone, &cfg_clone)
            })
            .await
            .map_err(|e| format!("Task join error: {}", e))?
            .map_err(|e| e.to_string())?;

            let new_bytes = meta.data.len() as i64;
            let existing_opt = existing_by_name.remove(variant_name);
            let old_bytes = existing_opt
                .as_ref()
                .filter(|v| v.status == "ready")
                .and_then(|v| v.bytes)
                .unwrap_or(0);

            // Reserve only the additional storage required beyond the replaced variant
            let reserve_delta = (new_bytes - old_bytes).max(0);
            if reserve_delta > 0 {
                reserve_storage(&self.db, proj.id, reserve_delta)
                    .await
                    .map_err(|e| e.to_string())?;
            }

            let variant_id = existing_opt
                .as_ref()
                .map(|v| v.id)
                .unwrap_or_else(Uuid::new_v4);
            let new_key = format!(
                "{}/variants/{}/{}.{}",
                proj.id, file.id, variant_id, meta.extension
            );

            if let Err(e) = s3.put_object(&new_key, meta.data, &meta.mime_type).await {
                if reserve_delta > 0 {
                    let _ = release_storage_reservation(&self.db, proj.id, reserve_delta).await;
                }
                return Err(e.to_string());
            }

            let now = chrono::Utc::now().naive_utc();
            let cfg_val = serde_json::to_value(&norm_cfg).map_err(|e| e.to_string())?;
            let source_str = sources
                .get(variant_name)
                .cloned()
                .unwrap_or_else(|| "preset".to_string());

            let old_key_to_delete = existing_opt
                .as_ref()
                .filter(|v| v.status == "ready" && v.object_key != new_key)
                .map(|v| v.object_key.clone());

            let txn_res: Result<(), String> = async {
                let txn = self.db.begin().await.map_err(|e| e.to_string())?;
                if let Some(existing) = existing_opt {
                    let mut active: file_variant::ActiveModel = existing.into();
                    active.object_key = Set(new_key.clone());
                    active.bytes = Set(Some(new_bytes));
                    active.mime_type = Set(Some(meta.mime_type.clone()));
                    active.width = Set(Some(meta.width as i32));
                    active.height = Set(Some(meta.height as i32));
                    active.config_json = Set(Some(cfg_val));
                    active.status = Set("ready".to_string());
                    active.updated_at = Set(now);
                    active.update(&txn).await.map_err(|e| e.to_string())?;
                } else {
                    let active = file_variant::ActiveModel {
                        id: Set(variant_id),
                        file_id: Set(file.id),
                        name: Set(variant_name.clone()),
                        object_key: Set(new_key.clone()),
                        bytes: Set(Some(new_bytes)),
                        mime_type: Set(Some(meta.mime_type.clone())),
                        width: Set(Some(meta.width as i32)),
                        height: Set(Some(meta.height as i32)),
                        config_json: Set(Some(cfg_val)),
                        source: Set(source_str),
                        status: Set("ready".to_string()),
                        created_at: Set(now),
                        updated_at: Set(now),
                    };
                    active.insert(&txn).await.map_err(|e| e.to_string())?;
                }

                // Apply replacement delta (new_bytes - old_bytes) and release reservation
                commit_storage_reservation(&txn, proj.id, reserve_delta, new_bytes - old_bytes)
                    .await
                    .map_err(|e| e.to_string())?;

                txn.commit().await.map_err(|e| e.to_string())?;
                Ok(())
            }
            .await;

            if let Err(e) = txn_res {
                let _ = s3.delete_object(&new_key).await;
                if reserve_delta > 0 {
                    let _ = release_storage_reservation(&self.db, proj.id, reserve_delta).await;
                }
                return Err(e);
            }

            if let Some(old_key) = old_key_to_delete {
                let _ = s3.delete_object(&old_key).await;
            }

            processed_count += 1;
        }

        // Only preset synchronization cleans up stale preset/legacy variants; dynamic variants are untouched!
        if is_preset_sync {
            for (_stale_name, stale_var) in existing_by_name {
                if stale_var.source == "dynamic" {
                    continue;
                }
                let mut deleted_ok = false;
                if stale_var.status == "ready" {
                    if s3.delete_object(&stale_var.object_key).await.is_ok() {
                        deleted_ok = true;
                    }
                } else {
                    deleted_ok = true;
                }

                if deleted_ok {
                    let freed = if stale_var.status == "ready" {
                        stale_var.bytes.unwrap_or(0)
                    } else {
                        0
                    };
                    let txn = self.db.begin().await.map_err(|e| e.to_string())?;
                    file_variant::Entity::delete_by_id(stale_var.id)
                        .exec(&txn)
                        .await
                        .map_err(|e| e.to_string())?;
                    if freed > 0 {
                        adjust_storage_used(&txn, proj.id, -freed)
                            .await
                            .map_err(|e| e.to_string())?;
                    }
                    txn.commit().await.map_err(|e| e.to_string())?;
                }
            }
        }

        let now = chrono::Utc::now().naive_utc();
        let mut file_active: file::ActiveModel = file.clone().into();
        file_active.status = Set("ready".to_string());
        file_active.updated_at = Set(now);
        file_active.update(&self.db).await.map_err(|e| e.to_string())?;

        // Respect keep_original setting: only delete original after initial/sync preset variants succeed
        if !settings.keep_original && processed_count > 0 && file.original_status == "present" {
            if s3.delete_object(&file.s3_key).await.is_ok() {
                let orig_bytes = file.original_bytes.unwrap_or(file.size);
                let txn = self.db.begin().await.map_err(|e| e.to_string())?;
                txn.execute(Statement::from_sql_and_values(
                    txn.get_database_backend(),
                    "UPDATE files SET original_status = 'deleted', original_bytes = NULL, updated_at = $1 WHERE id = $2",
                    [chrono::Utc::now().naive_utc().into(), file.id.into()],
                ))
                .await
                .map_err(|e| e.to_string())?;
                adjust_storage_used(&txn, proj.id, -orig_bytes)
                    .await
                    .map_err(|e| e.to_string())?;
                txn.commit().await.map_err(|e| e.to_string())?;
            }
        }

        Ok(())
    }
}
