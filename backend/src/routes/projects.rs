use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::Json,
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait,
    IntoActiveModel, ModelTrait, PaginatorTrait, QueryFilter, QueryOrder, Set, Statement,
    TransactionTrait,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::entities::{
    file, file_variant, job,
    project::{self, Entity as Project},
    project_migration, storage_bucket, storage_reconciliation_task,
    user::Role,
};
use crate::error::AppError;
use crate::middleware::auth::AuthUser;
use crate::pagination::{PaginatedResponse, Pagination};
use crate::routes::buckets::can_user_use_bucket;
use crate::services::migrator::{
    cancel_project_migration, cleanup_migration_source, resume_project_migration,
    start_project_migration,
};
use crate::services::reconciler::enqueue_recalculation;
use crate::services::s3::bucket_resolver;
use crate::services::storage_accounting::{adjust_storage_used, ensure_project_writable};
use crate::utils::extract_s3_key_for_bucket;

#[derive(Deserialize, utoipa::IntoParams)]
pub struct DeleteProjectQuery {
    pub permanent: Option<bool>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct CreateProjectRequest {
    pub name: String,
    pub description: Option<String>,
    pub bucket_id: Uuid,
    pub url_mode: Option<String>,
    pub access_policy: Option<String>,
    #[schema(value_type = Object)]
    pub settings: Option<Value>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct UpdateProjectRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub url_mode: Option<String>,
    pub access_policy: Option<String>,
    #[schema(value_type = Object)]
    pub settings: Option<Value>,
    pub storage_limit_bytes: Option<i64>,
    pub transforms_limit: Option<i64>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct StartMigrationRequest {
    pub destination_bucket_id: Uuid,
}

#[derive(Serialize, utoipa::ToSchema, Clone)]
pub struct ReconciliationTaskResponse {
    pub id: Uuid,
    pub project_id: Uuid,
    pub status: String,
    pub total_files: i64,
    pub scanned_files: i64,
    pub unresolved_count: i64,
    pub missing_count: i64,
    pub last_error: Option<String>,
    pub started_at: Option<chrono::NaiveDateTime>,
    pub completed_at: Option<chrono::NaiveDateTime>,
    pub updated_at: chrono::NaiveDateTime,
}

impl From<storage_reconciliation_task::Model> for ReconciliationTaskResponse {
    fn from(m: storage_reconciliation_task::Model) -> Self {
        Self {
            id: m.id,
            project_id: m.project_id,
            status: m.status,
            total_files: m.total_files,
            scanned_files: m.scanned_files,
            unresolved_count: m.unresolved_count,
            missing_count: m.missing_count,
            last_error: m.last_error,
            started_at: m.started_at,
            completed_at: m.completed_at,
            updated_at: m.updated_at,
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct UnresolvedObjectInfo {
    pub file_id: Uuid,
    pub filename: String,
    pub kind: String, // "original" | "variant"
    pub variant_name: Option<String>,
    pub object_key: String,
    pub status: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ReconciliationStatusResponse {
    pub task: Option<ReconciliationTaskResponse>,
    pub unresolved_objects: Vec<UnresolvedObjectInfo>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ProjectMigrationResponse {
    pub id: Uuid,
    pub project_id: Uuid,
    pub source_bucket_id: Uuid,
    pub destination_bucket_id: Uuid,
    pub status: String,
    pub total_objects: i64,
    pub copied_objects: i64,
    pub verified_objects: i64,
    pub total_bytes: i64,
    pub copied_bytes: i64,
    pub retained_source_bytes: i64,
    pub source_cleaned_at: Option<chrono::NaiveDateTime>,
    pub last_error: Option<String>,
    pub created_at: chrono::NaiveDateTime,
    pub updated_at: chrono::NaiveDateTime,
    pub completed_at: Option<chrono::NaiveDateTime>,
}

impl From<project_migration::Model> for ProjectMigrationResponse {
    fn from(m: project_migration::Model) -> Self {
        Self {
            id: m.id,
            project_id: m.project_id,
            source_bucket_id: m.source_bucket_id,
            destination_bucket_id: m.destination_bucket_id,
            status: m.status,
            total_objects: m.total_objects,
            copied_objects: m.copied_objects,
            verified_objects: m.verified_objects,
            total_bytes: m.total_bytes,
            copied_bytes: m.copied_bytes,
            retained_source_bytes: m.retained_source_bytes,
            source_cleaned_at: m.source_cleaned_at,
            last_error: m.last_error,
            created_at: m.created_at,
            updated_at: m.updated_at,
            completed_at: m.completed_at,
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ProjectResponse {
    #[schema(value_type = String)]
    pub id: Uuid,
    pub bucket_id: Option<Uuid>,
    pub bucket_name: Option<String>,
    pub bucket_access_mode: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub url_mode: String,
    pub access_policy: String,
    pub policy_version: i32,
    #[schema(value_type = Object)]
    pub settings: Value,
    pub storage_used_bytes: i64,
    pub storage_reserved_bytes: i64,
    pub storage_limit_bytes: i64,
    pub transforms_used: i64,
    pub transforms_limit: i64,
    pub transforms_total: i64,
    pub reconciliation_status: Option<String>,
    pub unresolved_objects_count: i64,
    pub active_migration_id: Option<Uuid>,
    pub created_at: chrono::NaiveDateTime,
    pub updated_at: chrono::NaiveDateTime,
}

fn normalize_url_mode(mode: &str) -> Result<String, AppError> {
    match mode.trim().to_ascii_lowercase().as_str() {
        "direct" => Ok("direct".to_string()),
        "managed" => Ok("managed".to_string()),
        _ => Err(AppError::BadRequest(
            "url_mode must be 'direct' or 'managed'".to_string(),
        )),
    }
}

fn normalize_access_policy(policy: &str) -> Result<String, AppError> {
    match policy.trim().to_ascii_lowercase().as_str() {
        "public" => Ok("public".to_string()),
        "signed" => Ok("signed".to_string()),
        "authenticated" => Ok("authenticated".to_string()),
        _ => Err(AppError::BadRequest(
            "access_policy must be 'public', 'signed', or 'authenticated'".to_string(),
        )),
    }
}

async fn find_owned_project(
    db: &DatabaseConnection,
    auth_user: &AuthUser,
    project_id: Uuid,
    include_deleted: bool,
) -> Result<project::Model, AppError> {
    let mut query = Project::find_by_id(project_id);
    if !include_deleted {
        query = query.filter(project::Column::DeletedAt.is_null());
    }
    if auth_user.role != Role::Su {
        query = query.filter(project::Column::OwnerId.eq(auth_user.id));
    }
    query
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("Project not found".to_string()))
}

async fn enrich_project_response(
    db: &DatabaseConnection,
    project: project::Model,
) -> Result<ProjectResponse, AppError> {
    let bucket = match project.bucket_id {
        Some(bid) => storage_bucket::Entity::find_by_id(bid).one(db).await?,
        None => None,
    };

    let recon = storage_reconciliation_task::Entity::find()
        .filter(storage_reconciliation_task::Column::ProjectId.eq(project.id))
        .order_by_desc(storage_reconciliation_task::Column::CreatedAt)
        .one(db)
        .await?;

    let active_mig = project_migration::Entity::find()
        .filter(project_migration::Column::ProjectId.eq(project.id))
        .filter(project_migration::Column::Status.is_in(["preparing", "paused_copying", "verifying", "failed"]))
        .one(db)
        .await?;

    Ok(ProjectResponse {
        id: project.id,
        bucket_id: project.bucket_id,
        bucket_name: bucket.as_ref().map(|b| b.name.clone()),
        bucket_access_mode: bucket.as_ref().map(|b| b.access_mode.clone()),
        name: project.name,
        description: project.description,
        url_mode: project.url_mode,
        access_policy: project.access_policy,
        policy_version: project.policy_version,
        settings: project.settings,
        storage_used_bytes: project.storage_used_bytes,
        storage_reserved_bytes: project.storage_reserved_bytes,
        storage_limit_bytes: project.storage_limit_bytes,
        transforms_used: project.transforms_used,
        transforms_limit: project.transforms_limit,
        transforms_total: project.transforms_total,
        reconciliation_status: recon.as_ref().map(|r| r.status.clone()),
        unresolved_objects_count: recon.as_ref().map(|r| r.unresolved_count).unwrap_or(0),
        active_migration_id: active_mig.map(|m| m.id),
        created_at: project.created_at,
        updated_at: project.updated_at,
    })
}

#[utoipa::path(
    post,
    path = "/projects",
    request_body = CreateProjectRequest,
    responses(
        (status = 201, description = "Project created successfully", body = ProjectResponse),
        (status = 400, description = "Invalid bucket or settings"),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Management"
)]
pub async fn create_project(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Json(payload): Json<CreateProjectRequest>,
) -> Result<(StatusCode, Json<ProjectResponse>), AppError> {
    if payload.name.trim().is_empty() {
        return Err(AppError::BadRequest("Project name is required".to_string()));
    }

    if let Some(ref s) = payload.settings {
        let settings_parsed: crate::models::settings::ProjectSettings =
            serde_json::from_value(s.clone())
                .map_err(|e| AppError::BadRequest(format!("Invalid settings JSON: {}", e)))?;
        settings_parsed.validate().map_err(AppError::BadRequest)?;
    }

    let bucket = can_user_use_bucket(&db, &auth_user, payload.bucket_id).await?;
    // Verify bucket connection before assigning
    let s3 = bucket_resolver().resolve_bucket(&db, bucket.id).await?;
    s3.check_connection().await?;

    let url_mode = match payload.url_mode.as_deref() {
        Some(m) => normalize_url_mode(m)?,
        None => {
            if bucket.access_mode == "private" {
                "managed".to_string()
            } else {
                "direct".to_string()
            }
        }
    };

    if bucket.access_mode == "private" && url_mode == "direct" {
        return Err(AppError::BadRequest(
            "Permanent direct storage URLs are not allowed for private buckets; use managed media delivery"
                .to_string(),
        ));
    }

    let access_policy = match payload.access_policy.as_deref() {
        Some(p) => normalize_access_policy(p)?,
        None => {
            if bucket.access_mode == "private" {
                "signed".to_string()
            } else {
                "public".to_string()
            }
        }
    };

    let now = chrono::Utc::now().naive_utc();
    let project = project::ActiveModel {
        id: Set(Uuid::new_v4()),
        owner_id: Set(auth_user.id),
        bucket_id: Set(Some(bucket.id)),
        name: Set(payload.name.trim().to_string()),
        description: Set(payload.description),
        settings: Set(payload.settings.unwrap_or(serde_json::json!({}))),
        url_mode: Set(url_mode),
        access_policy: Set(access_policy),
        policy_version: Set(1),
        storage_used_bytes: Set(0),
        storage_reserved_bytes: Set(0),
        storage_limit_bytes: Set(5 * 1024 * 1024 * 1024),
        transforms_used: Set(0),
        transforms_limit: Set(10_000),
        transforms_total: Set(0),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };

    let created_project = project.insert(&db).await?;
    let resp = enrich_project_response(&db, created_project).await?;
    Ok((StatusCode::CREATED, Json(resp)))
}

#[utoipa::path(
    get,
    path = "/projects",
    params(
        ("page" = Option<u64>, Query, description = "Page number"),
        ("limit" = Option<u64>, Query, description = "Items per page")
    ),
    responses(
        (status = 200, description = "List of user's projects", body = PaginatedResponse<ProjectResponse>),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Management"
)]
pub async fn list_projects(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Query(pagination): Query<Pagination>,
) -> Result<Json<PaginatedResponse<ProjectResponse>>, AppError> {
    let page = pagination.page.unwrap_or(1).max(1);
    let limit = pagination.limit.unwrap_or(10).max(1);

    let mut q = Project::find().filter(project::Column::DeletedAt.is_null());
    if auth_user.role != Role::Su {
        q = q.filter(project::Column::OwnerId.eq(auth_user.id));
    }
    let paginator = q
        .order_by_desc(project::Column::CreatedAt)
        .paginate(&db, limit);

    let total_items = paginator.num_items().await?;
    let projects = paginator.fetch_page(page - 1).await?;

    let mut responses = Vec::with_capacity(projects.len());
    for p in projects {
        responses.push(enrich_project_response(&db, p).await?);
    }

    Ok(Json(PaginatedResponse::new(
        responses,
        total_items,
        page,
        limit,
    )))
}

#[utoipa::path(
    get,
    path = "/projects/{id}",
    params(("id" = Uuid, Path, description = "Project ID")),
    responses(
        (status = 200, description = "Project details", body = ProjectResponse),
        (status = 404, description = "Project not found"),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Management"
)]
pub async fn get_project(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
) -> Result<Json<ProjectResponse>, AppError> {
    let p = find_owned_project(&db, &auth_user, project_id, false).await?;
    Ok(Json(enrich_project_response(&db, p).await?))
}

#[utoipa::path(
    put,
    path = "/projects/{id}",
    params(("id" = Uuid, Path, description = "Project ID")),
    request_body = UpdateProjectRequest,
    responses(
        (status = 200, description = "Project updated successfully", body = ProjectResponse),
        (status = 400, description = "Validation error"),
        (status = 404, description = "Project not found"),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Management"
)]
pub async fn update_project(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
    Json(payload): Json<UpdateProjectRequest>,
) -> Result<Json<ProjectResponse>, AppError> {
    let p = find_owned_project(&db, &auth_user, project_id, false).await?;

    let bucket = match p.bucket_id {
        Some(bid) => storage_bucket::Entity::find_by_id(bid).one(&db).await?,
        None => None,
    };

    let mut active_project = p.clone().into_active_model();

    if let Some(name) = payload.name {
        active_project.name = Set(name.trim().to_string());
    }
    if let Some(description) = payload.description {
        active_project.description = Set(Some(description));
    }
    if let Some(ref raw_url_mode) = payload.url_mode {
        let mode = normalize_url_mode(raw_url_mode)?;
        if mode == "direct" {
            if let Some(ref b) = bucket {
                if b.access_mode == "private" && p.url_mode != "direct" {
                    return Err(AppError::BadRequest(
                        "Permanent direct storage URLs are not allowed for private buckets"
                            .to_string(),
                    ));
                }
            }
        }
        active_project.url_mode = Set(mode);
    }
    if let Some(ref raw_policy) = payload.access_policy {
        let policy = normalize_access_policy(raw_policy)?;
        if policy != p.access_policy {
            active_project.policy_version = Set(p.policy_version + 1);
        }
        active_project.access_policy = Set(policy);
    }
    if let Some(settings) = payload.settings {
        let settings_parsed: crate::models::settings::ProjectSettings =
            serde_json::from_value(settings.clone())
                .map_err(|e| AppError::BadRequest(format!("Invalid settings JSON: {}", e)))?;
        settings_parsed.validate().map_err(AppError::BadRequest)?;
        active_project.settings = Set(settings);
    }
    if let Some(storage_limit) = payload.storage_limit_bytes {
        active_project.storage_limit_bytes = Set(storage_limit);
    }
    if let Some(transforms_limit) = payload.transforms_limit {
        active_project.transforms_limit = Set(transforms_limit);
    }
    active_project.updated_at = Set(chrono::Utc::now().naive_utc());

    let updated = active_project.update(&db).await?;
    Ok(Json(enrich_project_response(&db, updated).await?))
}

#[utoipa::path(
    delete,
    path = "/projects/{id}",
    params(
        ("id" = Uuid, Path, description = "Project ID"),
        ("permanent" = Option<bool>, Query, description = "Permanent hard deletion flag")
    ),
    responses(
        (status = 200, description = "Project deleted successfully"),
        (status = 404, description = "Project not found"),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Management"
)]
pub async fn delete_project(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
    Query(query): Query<DeleteProjectQuery>,
) -> Result<Json<serde_json::Value>, AppError> {
    let p = find_owned_project(&db, &auth_user, project_id, true).await?;
    let permanent = query.permanent.unwrap_or(false);

    if permanent {
        if let Ok((_proj, bucket, s3_service)) =
            bucket_resolver().resolve_for_project(&db, project_id).await
        {
            let files = file::Entity::find()
                .filter(file::Column::ProjectId.eq(project_id))
                .all(&db)
                .await?;

            for f in files {
                let _ = s3_service.delete_object(&f.s3_key).await;
                let variants = file_variant::Entity::find()
                    .filter(file_variant::Column::FileId.eq(f.id))
                    .all(&db)
                    .await?;
                for v in variants {
                    let _ = s3_service.delete_object(&v.object_key).await;
                }
                if let Some(legacy) = f.variants_json.as_object() {
                    for (_v_name, v_path) in legacy {
                        if let Some(v_str) = v_path.as_str() {
                            let k = extract_s3_key_for_bucket(v_str, &bucket.bucket_name);
                            let _ = s3_service.delete_object(&k).await;
                        }
                    }
                }
            }
        }

        p.delete(&db).await?;
        Ok(Json(serde_json::json!({
            "message": "Project and all associated assets permanently deleted"
        })))
    } else {
        let mut active_project = p.into_active_model();
        active_project.deleted_at = Set(Some(chrono::Utc::now().naive_utc()));
        active_project.update(&db).await?;
        Ok(Json(serde_json::json!({
            "message": "Project soft-deleted successfully (30-day retention)"
        })))
    }
}

#[utoipa::path(
    post,
    path = "/projects/{id}/restore",
    params(("id" = Uuid, Path, description = "Project ID")),
    responses(
        (status = 200, description = "Project restored successfully", body = ProjectResponse),
        (status = 404, description = "Project not found or not in soft-deleted state"),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Management"
)]
pub async fn restore_project(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
) -> Result<Json<ProjectResponse>, AppError> {
    let mut query = Project::find_by_id(project_id).filter(project::Column::DeletedAt.is_not_null());
    if auth_user.role != Role::Su {
        query = query.filter(project::Column::OwnerId.eq(auth_user.id));
    }
    let p = query
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("Project not found or not soft-deleted".to_string()))?;

    let mut active_project = p.into_active_model();
    active_project.deleted_at = Set(None);
    active_project.updated_at = Set(chrono::Utc::now().naive_utc());
    let restored = active_project.update(&db).await?;
    Ok(Json(enrich_project_response(&db, restored).await?))
}

#[utoipa::path(
    post,
    path = "/projects/{id}/sync-variants",
    params(("id" = Uuid, Path, description = "Project ID")),
    responses(
        (status = 200, description = "Variant synchronization jobs queued successfully"),
        (status = 404, description = "Project not found"),
        (status = 409, description = "Project writes paused"),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Management"
)]
pub async fn sync_variants(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    let _owned = find_owned_project(&db, &auth_user, project_id, false).await?;
    let project = ensure_project_writable(&db, project_id).await?;

    let files = file::Entity::find()
        .filter(file::Column::ProjectId.eq(project_id))
        .filter(file::Column::MimeType.starts_with("image/"))
        .filter(file::Column::MimeType.ne("image/svg+xml"))
        .filter(file::Column::OriginalStatus.eq("present"))
        .all(&db)
        .await?;

    let variants_config = project
        .settings
        .get("variants")
        .cloned()
        .unwrap_or(serde_json::json!({}));

    let mut count = 0;
    for f in files {
        let job = job::ActiveModel {
            id: Set(Uuid::new_v4()),
            file_id: Set(f.id),
            status: Set("pending".to_string()),
            payload: Set(serde_json::json!({
                "type": "sync_file_variants",
                "file_id": f.id.to_string(),
                "variants_config": variants_config
            })),
            attempt_count: Set(0),
            max_retries: Set(3),
            created_at: Set(chrono::Utc::now().naive_utc()),
            updated_at: Set(chrono::Utc::now().naive_utc()),
        };
        job.insert(&db).await?;
        count += 1;
    }

    Ok(Json(serde_json::json!({
        "message": format!("Triggered regeneration for {} image(s)", count),
        "jobs_queued": count
    })))
}

#[utoipa::path(
    post,
    path = "/projects/{id}/delete-originals",
    params(("id" = Uuid, Path, description = "Project ID")),
    responses(
        (status = 200, description = "Originals deleted successfully"),
        (status = 400, description = "keep_original is enabled"),
        (status = 404, description = "Project not found"),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Management"
)]
pub async fn delete_originals(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    let _owned = find_owned_project(&db, &auth_user, project_id, false).await?;
    let project = ensure_project_writable(&db, project_id).await?;

    let settings: crate::models::settings::ProjectSettings =
        serde_json::from_value(project.settings.clone()).unwrap_or_default();

    if settings.keep_original {
        return Err(AppError::BadRequest(
            "Cannot delete originals while keep_original is enabled. Disable it in project settings first."
                .to_string(),
        ));
    }

    let (_proj, _bucket, s3_service) = bucket_resolver()
        .resolve_for_project(&db, project_id)
        .await?;

    let files = file::Entity::find()
        .filter(file::Column::ProjectId.eq(project_id))
        .filter(file::Column::MimeType.starts_with("image/"))
        .filter(file::Column::Status.eq("ready"))
        .filter(file::Column::OriginalStatus.eq("present"))
        .all(&db)
        .await?;

    let mut deleted_count = 0u64;
    let mut freed_bytes: i64 = 0;

    for f in &files {
        let ready_var_count = file_variant::Entity::find()
            .filter(file_variant::Column::FileId.eq(f.id))
            .filter(file_variant::Column::Status.eq("ready"))
            .count(&db)
            .await?;

        if ready_var_count == 0 {
            continue;
        }

        if s3_service.delete_object(&f.s3_key).await.is_ok() {
            let orig_bytes = f.original_bytes.unwrap_or(f.size);
            let txn = db.begin().await?;
            txn.execute(Statement::from_sql_and_values(
                txn.get_database_backend(),
                "UPDATE files SET original_status = 'deleted', original_bytes = NULL, updated_at = $1 WHERE id = $2",
                [chrono::Utc::now().naive_utc().into(), f.id.into()],
            ))
            .await?;
            adjust_storage_used(&txn, project_id, -orig_bytes).await?;
            txn.commit().await?;
            deleted_count += 1;
            freed_bytes += orig_bytes;
        }
    }

    Ok(Json(serde_json::json!({
        "message": format!("Deleted {} original images, freed {} bytes", deleted_count, freed_bytes),
        "deleted_count": deleted_count,
        "freed_bytes": freed_bytes
    })))
}

#[utoipa::path(
    post,
    path = "/projects/{id}/recalculate-storage",
    params(("id" = Uuid, Path, description = "Project ID")),
    responses(
        (status = 202, description = "Storage reconciliation queued", body = ReconciliationTaskResponse),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Management"
)]
pub async fn recalculate_storage(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
) -> Result<(StatusCode, Json<ReconciliationTaskResponse>), AppError> {
    let _p = find_owned_project(&db, &auth_user, project_id, false).await?;
    let task = enqueue_recalculation(&db, project_id).await?;
    Ok((StatusCode::ACCEPTED, Json(ReconciliationTaskResponse::from(task))))
}

#[utoipa::path(
    get,
    path = "/projects/{id}/reconciliation",
    params(("id" = Uuid, Path, description = "Project ID")),
    responses(
        (status = 200, description = "Reconciliation status and unresolved objects", body = ReconciliationStatusResponse),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Management"
)]
pub async fn get_reconciliation_status(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
) -> Result<Json<ReconciliationStatusResponse>, AppError> {
    let _p = find_owned_project(&db, &auth_user, project_id, false).await?;

    let task = storage_reconciliation_task::Entity::find()
        .filter(storage_reconciliation_task::Column::ProjectId.eq(project_id))
        .order_by_desc(storage_reconciliation_task::Column::CreatedAt)
        .one(&db)
        .await?
        .map(ReconciliationTaskResponse::from);

    let mut unresolved_objects = Vec::new();
    let files = file::Entity::find()
        .filter(file::Column::ProjectId.eq(project_id))
        .all(&db)
        .await?;

    for f in &files {
        if f.original_status == "unknown" || f.original_status == "missing" {
            unresolved_objects.push(UnresolvedObjectInfo {
                file_id: f.id,
                filename: f.filename.clone(),
                kind: "original".to_string(),
                variant_name: None,
                object_key: f.s3_key.clone(),
                status: f.original_status.clone(),
            });
        }
        let vars = file_variant::Entity::find()
            .filter(file_variant::Column::FileId.eq(f.id))
            .filter(file_variant::Column::Status.is_in(["unknown", "missing"]))
            .all(&db)
            .await?;
        for v in vars {
            unresolved_objects.push(UnresolvedObjectInfo {
                file_id: f.id,
                filename: f.filename.clone(),
                kind: "variant".to_string(),
                variant_name: Some(v.name),
                object_key: v.object_key,
                status: v.status,
            });
        }
    }

    Ok(Json(ReconciliationStatusResponse {
        task,
        unresolved_objects,
    }))
}

#[utoipa::path(
    post,
    path = "/projects/{id}/migrations",
    params(("id" = Uuid, Path, description = "Project ID")),
    request_body = StartMigrationRequest,
    responses(
        (status = 202, description = "Storage migration started", body = ProjectMigrationResponse),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Migrations"
)]
pub async fn start_migration(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
    Json(payload): Json<StartMigrationRequest>,
) -> Result<(StatusCode, Json<ProjectMigrationResponse>), AppError> {
    let proj = find_owned_project(&db, &auth_user, project_id, false).await?;
    let source_bucket_id = proj.bucket_id.ok_or_else(|| {
        AppError::Conflict("Project has no source bucket assigned".to_string())
    })?;
    can_user_use_bucket(&db, &auth_user, source_bucket_id).await?;
    can_user_use_bucket(&db, &auth_user, payload.destination_bucket_id).await?;

    let mig = start_project_migration(&db, project_id, payload.destination_bucket_id, auth_user.id)
        .await?;
    Ok((StatusCode::ACCEPTED, Json(ProjectMigrationResponse::from(mig))))
}

#[utoipa::path(
    get,
    path = "/projects/{id}/migrations",
    params(("id" = Uuid, Path, description = "Project ID")),
    responses(
        (status = 200, description = "Project migration history", body = Vec<ProjectMigrationResponse>),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Migrations"
)]
pub async fn list_migrations(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Vec<ProjectMigrationResponse>>, AppError> {
    let _proj = find_owned_project(&db, &auth_user, project_id, false).await?;
    let migs = project_migration::Entity::find()
        .filter(project_migration::Column::ProjectId.eq(project_id))
        .order_by_desc(project_migration::Column::CreatedAt)
        .all(&db)
        .await?;
    Ok(Json(
        migs.into_iter()
            .map(ProjectMigrationResponse::from)
            .collect(),
    ))
}

#[utoipa::path(
    post,
    path = "/projects/{id}/migrations/{migration_id}/resume",
    params(
        ("id" = Uuid, Path, description = "Project ID"),
        ("migration_id" = Uuid, Path, description = "Migration ID")
    ),
    responses(
        (status = 200, description = "Migration resumed", body = ProjectMigrationResponse),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Migrations"
)]
pub async fn resume_migration(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path((project_id, migration_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<ProjectMigrationResponse>, AppError> {
    let _proj = find_owned_project(&db, &auth_user, project_id, false).await?;
    let mig = resume_project_migration(&db, project_id, migration_id).await?;
    Ok(Json(ProjectMigrationResponse::from(mig)))
}

#[utoipa::path(
    post,
    path = "/projects/{id}/migrations/{migration_id}/cancel",
    params(
        ("id" = Uuid, Path, description = "Project ID"),
        ("migration_id" = Uuid, Path, description = "Migration ID")
    ),
    responses(
        (status = 200, description = "Migration cancelled", body = ProjectMigrationResponse),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Migrations"
)]
pub async fn cancel_migration(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path((project_id, migration_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<ProjectMigrationResponse>, AppError> {
    let _proj = find_owned_project(&db, &auth_user, project_id, false).await?;
    let mig = cancel_project_migration(&db, project_id, migration_id).await?;
    Ok(Json(ProjectMigrationResponse::from(mig)))
}

#[utoipa::path(
    post,
    path = "/projects/{id}/migrations/{migration_id}/cleanup-source",
    params(
        ("id" = Uuid, Path, description = "Project ID"),
        ("migration_id" = Uuid, Path, description = "Migration ID")
    ),
    responses(
        (status = 200, description = "Source objects cleaned up", body = ProjectMigrationResponse),
    ),
    security(("bearer_auth" = [])),
    tag = "Project Migrations"
)]
pub async fn cleanup_source_after_migration(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path((project_id, migration_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<ProjectMigrationResponse>, AppError> {
    let _proj = find_owned_project(&db, &auth_user, project_id, false).await?;
    let mig = cleanup_migration_source(&db, project_id, migration_id).await?;
    Ok(Json(ProjectMigrationResponse::from(mig)))
}
