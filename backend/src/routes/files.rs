use axum::{
    extract::{rejection::JsonRejection, Extension, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    Json,
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set, Statement, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use uuid::Uuid;

use crate::entities::{file, file_variant, job, project, storage_bucket};
use crate::error::AppError;
use crate::middleware::api_key::{
    authorize_project_resource, has_permission, require_session_permission, KeyPermission,
};
use crate::middleware::auth::AuthSession;
use crate::models::settings::{
    validate_variant_name, ApiKeyVariantLimits, ProjectSettings, VariantConfig,
    APP_MAX_DECODED_PIXELS, APP_MAX_HEIGHT, APP_MAX_VARIANTS_BATCH, APP_MAX_WIDTH,
};
use crate::pagination::PaginatedResponse;
use crate::services::file_presenter::{present_file, FileResponse};
use crate::services::s3::{bucket_resolver, S3Service};
use crate::services::storage_accounting::{
    adjust_storage_used, ensure_project_writable, reserve_transforms,
};
use crate::utils::{
    build_managed_url, crypto::sign_media_grant, extract_s3_key_for_bucket, request_base_origin,
};

#[derive(Deserialize, utoipa::IntoParams)]
pub struct ListFilesQuery {
    pub page: Option<u64>,
    pub limit: Option<u64>,
    pub project_id: Option<Uuid>,
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct ContentQuery {
    pub variant: Option<String>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct SignedUrlRequest {
    pub variant: Option<String>,
    pub expires_in: Option<u64>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct SignedUrlResponse {
    pub url: String,
    pub expires_at: i64,
    pub expires_in: u64,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BatchDeleteRequestSchema {
    pub ids: Vec<Uuid>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct BatchDeleteRequest {
    pub ids: Vec<Uuid>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BatchDeleteResponse {
    pub deleted_count: usize,
    pub failed_count: usize,
    pub freed_bytes: i64,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct VariantJobRef {
    pub id: Uuid,
    pub status: String,
    pub variants: Vec<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct GenerateVariantsResponse {
    pub status: String,
    pub jobs: Vec<VariantJobRef>,
    pub reused_variants: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub variants: Option<Value>,
}

/// Delete S3 objects for a file, tracking only confirmed deletions, then remove the DB record and adjust project storage.
async fn delete_file_and_variants(
    db: &DatabaseConnection,
    s3_service: &S3Service,
    f: &file::Model,
) -> Result<i64, AppError> {
    let variants = file_variant::Entity::find()
        .filter(file_variant::Column::FileId.eq(f.id))
        .all(db)
        .await?;

    let mut freed_bytes: i64 = 0;

    // Delete original from S3 if present (or unknown)
    if f.original_status == "present" || f.original_status == "unknown" {
        match s3_service.delete_object(&f.s3_key).await {
            Ok(_) => {
                if f.original_status == "present" {
                    freed_bytes += f.original_bytes.unwrap_or(f.size);
                }
            }
            Err(e) => {
                tracing::error!(file_id = %f.id, key = %f.s3_key, error = %e, "Failed to delete original from S3");
                return Err(e);
            }
        }
    }

    // Delete tracked variants
    let mut deleted_keys = HashSet::new();
    for v in &variants {
        deleted_keys.insert(v.object_key.clone());
        if v.status == "ready" || v.status == "unknown" {
            match s3_service.delete_object(&v.object_key).await {
                Ok(_) => {
                    if v.status == "ready" {
                        freed_bytes += v.bytes.unwrap_or(0);
                    }
                }
                Err(e) => {
                    tracing::error!(file_id = %f.id, key = %v.object_key, error = %e, "Failed to delete variant from S3");
                    return Err(e);
                }
            }
        }
    }

    // Also delete any legacy variants_json objects not in file_variants
    if let Some(legacy_obj) = f.variants_json.as_object() {
        for (_v_name, v_path) in legacy_obj {
            if let Some(variant_str) = v_path.as_str() {
                let key = extract_s3_key_for_bucket(variant_str, &s3_service.bucket_name);
                if !key.is_empty() && !deleted_keys.contains(&key) {
                    let _ = s3_service.delete_object(&key).await;
                }
            }
        }
    }

    let txn = db.begin().await?;
    let res = file::Entity::delete_by_id(f.id).exec(&txn).await?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound("File not found in DB".into()));
    }

    if freed_bytes > 0 {
        adjust_storage_used(&txn, f.project_id, -freed_bytes).await?;
    }
    txn.commit().await?;

    Ok(freed_bytes)
}

#[utoipa::path(
    get,
    path = "/files",
    params(
        ("page" = Option<u64>, Query, description = "Page number"),
        ("limit" = Option<u64>, Query, description = "Items per page"),
        ("project_id" = Option<Uuid>, Query, description = "Filter by Project ID")
    ),
    responses(
        (status = 200, description = "List of files", body = PaginatedResponse<FileResponse>),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Project not found"),
        (status = 500, description = "Internal server error")
    ),
    security(
        ("bearer_auth" = []),
        ("api_key" = [])
    ),
    tag = "File Management"
)]
pub async fn list_files(
    Extension(auth): Extension<AuthSession>,
    State(db): State<DatabaseConnection>,
    headers: HeaderMap,
    Query(query): Query<ListFilesQuery>,
) -> Result<Json<PaginatedResponse<FileResponse>>, AppError> {
    require_session_permission(&auth, KeyPermission::Read)?;

    let page = query.page.unwrap_or(1).max(1);
    let limit = query.limit.unwrap_or(10).max(1);

    let mut condition = Condition::all();

    match &auth {
        AuthSession::ApiKey(project_ctx) => {
            if let Some(pid) = query.project_id {
                if pid != project_ctx.id {
                    return Err(AppError::NotFound("Project not found".into()));
                }
            }
            condition = condition.add(file::Column::ProjectId.eq(project_ctx.id));
        }
        AuthSession::User(user) => match user.role {
            crate::entities::user::Role::Su => {
                if let Some(pid) = query.project_id {
                    condition = condition.add(file::Column::ProjectId.eq(pid));
                }
            }
            _ => {
                let user_projects: Vec<Uuid> = project::Entity::find()
                    .filter(project::Column::OwnerId.eq(user.id))
                    .filter(project::Column::DeletedAt.is_null())
                    .select_only()
                    .column(project::Column::Id)
                    .into_tuple()
                    .all(&db)
                    .await?;

                if user_projects.is_empty() {
                    return Ok(Json(PaginatedResponse {
                        data: vec![],
                        total_items: 0,
                        total_pages: 0,
                        current_page: page,
                        page_size: limit,
                    }));
                }

                if let Some(pid) = query.project_id {
                    if !user_projects.contains(&pid) {
                        return Err(AppError::Forbidden("Access denied to this project".into()));
                    }
                    condition = condition.add(file::Column::ProjectId.eq(pid));
                } else {
                    condition = condition.add(file::Column::ProjectId.is_in(user_projects));
                }
            }
        },
    }

    let paginator = file::Entity::find()
        .filter(condition)
        .order_by_desc(file::Column::CreatedAt)
        .paginate(&db, limit);

    let total_items = paginator.num_items().await?;
    let total_pages = paginator.num_pages().await?;
    let items = paginator.fetch_page(page - 1).await?;

    if items.is_empty() {
        return Ok(Json(PaginatedResponse {
            data: vec![],
            total_items,
            total_pages,
            current_page: page,
            page_size: limit,
        }));
    }

    let file_ids: Vec<Uuid> = items.iter().map(|f| f.id).collect();
    let project_ids: Vec<Uuid> = items
        .iter()
        .map(|f| f.project_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    let all_variants = file_variant::Entity::find()
        .filter(file_variant::Column::FileId.is_in(file_ids))
        .all(&db)
        .await?;
    let mut variants_by_file: HashMap<Uuid, Vec<file_variant::Model>> = HashMap::new();
    for v in all_variants {
        variants_by_file.entry(v.file_id).or_default().push(v);
    }

    let projects = project::Entity::find()
        .filter(project::Column::Id.is_in(project_ids))
        .all(&db)
        .await?;
    let project_map: HashMap<Uuid, project::Model> =
        projects.into_iter().map(|p| (p.id, p)).collect();

    let bucket_ids: Vec<Uuid> = project_map
        .values()
        .filter_map(|p| p.bucket_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let buckets = if bucket_ids.is_empty() {
        vec![]
    } else {
        storage_bucket::Entity::find()
            .filter(storage_bucket::Column::Id.is_in(bucket_ids))
            .all(&db)
            .await?
    };
    let bucket_map: HashMap<Uuid, storage_bucket::Model> =
        buckets.into_iter().map(|b| (b.id, b)).collect();

    let base_origin = request_base_origin(&headers);
    let mut data = Vec::with_capacity(items.len());
    for f in items {
        if let Some(proj) = project_map.get(&f.project_id) {
            let bucket = proj.bucket_id.and_then(|bid| bucket_map.get(&bid));
            let fvars = variants_by_file.remove(&f.id).unwrap_or_default();
            data.push(present_file(
                f,
                fvars,
                proj,
                bucket,
                base_origin.as_deref(),
            ));
        }
    }

    Ok(Json(PaginatedResponse {
        data,
        total_items,
        total_pages,
        current_page: page,
        page_size: limit,
    }))
}

#[utoipa::path(
    get,
    path = "/files/{id}",
    params(("id" = Uuid, Path, description = "File ID")),
    responses(
        (status = 200, description = "File details", body = FileResponse),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "File not found"),
    ),
    security(("bearer_auth" = []), ("api_key" = [])),
    tag = "File Management"
)]
pub async fn get_file(
    Path(id): Path<Uuid>,
    Extension(auth): Extension<AuthSession>,
    State(db): State<DatabaseConnection>,
    headers: HeaderMap,
) -> Result<Json<FileResponse>, AppError> {
    let f = file::Entity::find_by_id(id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("File not found".into()))?;

    authorize_project_resource(&db, &auth, f.project_id, KeyPermission::Read).await?;

    let proj = project::Entity::find_by_id(f.project_id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("Project not found".into()))?;

    let bucket = match proj.bucket_id {
        Some(bid) => storage_bucket::Entity::find_by_id(bid).one(&db).await?,
        None => None,
    };

    let fvars = file_variant::Entity::find()
        .filter(file_variant::Column::FileId.eq(f.id))
        .all(&db)
        .await?;

    let base_origin = request_base_origin(&headers);
    Ok(Json(present_file(
        f,
        fvars,
        &proj,
        bucket.as_ref(),
        base_origin.as_deref(),
    )))
}

#[utoipa::path(
    get,
    path = "/files/{id}/content",
    params(
        ("id" = Uuid, Path, description = "File ID"),
        ("variant" = Option<String>, Query, description = "Image variant name (e.g. 'thumbnail')")
    ),
    responses(
        (status = 307, description = "Temporary redirect to S3 URL"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "File not found"),
    ),
    security(("bearer_auth" = []), ("api_key" = [])),
    tag = "File Management"
)]
pub async fn get_file_content(
    Path(id): Path<Uuid>,
    Query(query): Query<ContentQuery>,
    Extension(auth): Extension<AuthSession>,
    State(db): State<DatabaseConnection>,
) -> Result<Redirect, AppError> {
    let f = file::Entity::find_by_id(id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("File not found".into()))?;

    authorize_project_resource(&db, &auth, f.project_id, KeyPermission::Read).await?;

    let (_proj, bucket, s3_service) = bucket_resolver()
        .resolve_for_project(&db, f.project_id)
        .await?;

    let key = if let Some(variant_name) = query.variant {
        if let Some(fv) = file_variant::Entity::find()
            .filter(file_variant::Column::FileId.eq(id))
            .filter(file_variant::Column::Name.eq(&variant_name))
            .one(&db)
            .await?
        {
            if fv.status != "ready" {
                return Err(AppError::NotFound(format!(
                    "Variant '{}' is not available",
                    variant_name
                )));
            }
            fv.object_key
        } else if let Some(variants) = f.variants_json.as_object() {
            if let Some(variant_path) = variants.get(&variant_name) {
                let variant_value = variant_path
                    .as_str()
                    .ok_or_else(|| AppError::NotFound("Invalid variant path".into()))?;
                extract_s3_key_for_bucket(variant_value, &bucket.bucket_name)
            } else {
                return Err(AppError::NotFound(format!(
                    "Variant '{}' not found",
                    variant_name
                )));
            }
        } else {
            return Err(AppError::NotFound(format!(
                "Variant '{}' not found",
                variant_name
            )));
        }
    } else {
        if f.original_status == "deleted" || f.original_status == "missing" {
            return Err(AppError::NotFound("Original file is unavailable".into()));
        }
        f.s3_key
    };

    let url = s3_service
        .get_presigned_url(&key, Duration::from_secs(3600))
        .await?;

    Ok(Redirect::temporary(&url))
}

#[utoipa::path(
    post,
    path = "/files/{id}/signed-url",
    params(("id" = Uuid, Path, description = "File ID")),
    request_body = SignedUrlRequest,
    responses(
        (status = 200, description = "Signed delivery URL issued", body = SignedUrlResponse),
        (status = 400, description = "Invalid expiry"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "File or variant not found"),
    ),
    security(("bearer_auth" = []), ("api_key" = [])),
    tag = "File Management"
)]
pub async fn create_signed_url(
    Path(id): Path<Uuid>,
    Extension(auth): Extension<AuthSession>,
    State(db): State<DatabaseConnection>,
    headers: HeaderMap,
    Json(payload): Json<SignedUrlRequest>,
) -> Result<Json<SignedUrlResponse>, AppError> {
    let f = file::Entity::find_by_id(id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("File not found".into()))?;

    authorize_project_resource(&db, &auth, f.project_id, KeyPermission::Read).await?;

    let expires_in = payload.expires_in.unwrap_or(3600);
    if expires_in == 0 || expires_in > 604_800 {
        return Err(AppError::BadRequest(
            "expires_in must be between 1 and 604800 seconds (7 days)".to_string(),
        ));
    }

    let proj = project::Entity::find_by_id(f.project_id)
        .filter(project::Column::DeletedAt.is_null())
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("Project not found".into()))?;

    if let Some(ref variant_name) = payload.variant {
        let fv = file_variant::Entity::find()
            .filter(file_variant::Column::FileId.eq(id))
            .filter(file_variant::Column::Name.eq(variant_name))
            .one(&db)
            .await?;
        match fv {
            Some(v) if v.status == "ready" => {}
            _ => {
                let has_legacy = f
                    .variants_json
                    .as_object()
                    .and_then(|m| m.get(variant_name))
                    .is_some();
                if !has_legacy {
                    return Err(AppError::NotFound(format!(
                        "Variant '{}' not found",
                        variant_name
                    )));
                }
            }
        }
    } else if f.original_status == "deleted" || f.original_status == "missing" {
        return Err(AppError::NotFound("Original file is unavailable".into()));
    }

    let expires_at = chrono::Utc::now().timestamp() + expires_in as i64;
    let sig = sign_media_grant(
        f.id,
        payload.variant.as_deref(),
        expires_at,
        proj.policy_version,
    )?;

    let base_origin = request_base_origin(&headers);
    let base_url = build_managed_url(base_origin.as_deref(), f.id, payload.variant.as_deref());
    let signed_url = format!(
        "{}?exp={}&pv={}&sig={}",
        base_url, expires_at, proj.policy_version, sig
    );

    Ok(Json(SignedUrlResponse {
        url: signed_url,
        expires_at,
        expires_in,
    }))
}

#[utoipa::path(
    delete,
    path = "/files/{id}",
    params(("id" = Uuid, Path, description = "File ID")),
    responses(
        (status = 200, description = "File deleted successfully"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "File not found"),
        (status = 409, description = "Project writes paused for migration"),
    ),
    security(("bearer_auth" = []), ("api_key" = [])),
    tag = "File Management"
)]
pub async fn delete_file(
    Path(id): Path<Uuid>,
    Extension(auth): Extension<AuthSession>,
    State(db): State<DatabaseConnection>,
) -> Result<Json<serde_json::Value>, AppError> {
    let f = file::Entity::find_by_id(id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("File not found".into()))?;

    authorize_project_resource(&db, &auth, f.project_id, KeyPermission::Delete).await?;
    ensure_project_writable(&db, f.project_id).await?;

    let (_proj, _bucket, s3_service) = bucket_resolver()
        .resolve_for_project(&db, f.project_id)
        .await?;

    let freed = delete_file_and_variants(&db, &s3_service, &f).await?;

    Ok(Json(serde_json::json!({
        "message": "File deleted successfully",
        "id": id,
        "freed_bytes": freed
    })))
}

#[utoipa::path(
    post,
    path = "/files/batch-delete",
    request_body = BatchDeleteRequestSchema,
    responses(
        (status = 200, description = "Batch files deleted", body = BatchDeleteResponse),
        (status = 400, description = "Too many files requested or empty"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
    ),
    security(("bearer_auth" = []), ("api_key" = [])),
    tag = "File Management"
)]
pub async fn batch_delete_files(
    Extension(auth): Extension<AuthSession>,
    State(db): State<DatabaseConnection>,
    Json(payload): Json<BatchDeleteRequest>,
) -> Result<Json<BatchDeleteResponse>, AppError> {
    require_session_permission(&auth, KeyPermission::Delete)?;

    if payload.ids.is_empty() {
        return Err(AppError::BadRequest("No file IDs provided".into()));
    }
    if payload.ids.len() > 100 {
        return Err(AppError::BadRequest(
            "Cannot delete more than 100 files in one request".into(),
        ));
    }

    let requested_count = payload.ids.len();
    let mut query = file::Entity::find().filter(file::Column::Id.is_in(payload.ids));
    if let AuthSession::ApiKey(ref ctx) = auth {
        query = query.filter(file::Column::ProjectId.eq(ctx.id));
    }
    let files = query.all(&db).await?;

    let mut deleted_count = 0usize;
    let mut failed_count = requested_count.saturating_sub(files.len());
    let mut freed_bytes: i64 = 0;

    for f in files {
        if authorize_project_resource(&db, &auth, f.project_id, KeyPermission::Delete)
            .await
            .is_err()
        {
            failed_count += 1;
            continue;
        }
        if ensure_project_writable(&db, f.project_id).await.is_err() {
            failed_count += 1;
            continue;
        }
        let Ok((_p, _b, s3_service)) = bucket_resolver()
            .resolve_for_project(&db, f.project_id)
            .await
        else {
            failed_count += 1;
            continue;
        };

        match delete_file_and_variants(&db, &s3_service, &f).await {
            Ok(freed) => {
                deleted_count += 1;
                freed_bytes += freed;
            }
            Err(_) => {
                failed_count += 1;
            }
        }
    }

    Ok(Json(BatchDeleteResponse {
        deleted_count,
        failed_count,
        freed_bytes,
    }))
}

/// Validate variant map against application, project, and API key limits.
pub fn validate_variant_requests_against_limits(
    requested: &HashMap<String, VariantConfig>,
    project_settings: &ProjectSettings,
    key_limits: Option<&ApiKeyVariantLimits>,
) -> Result<(), AppError> {
    if requested.is_empty() {
        return Err(AppError::BadRequest(
            "Variant map must not be empty".to_string(),
        ));
    }
    if requested.len() > APP_MAX_VARIANTS_BATCH {
        return Err(AppError::BadRequest(format!(
            "Cannot request more than {} variants at once",
            APP_MAX_VARIANTS_BATCH
        )));
    }

    let eff_max_width = [
        Some(APP_MAX_WIDTH),
        project_settings.max_variant_width,
        key_limits.map(|l| l.max_width),
    ]
    .into_iter()
    .flatten()
    .min()
    .unwrap_or(APP_MAX_WIDTH);

    let eff_max_height = [
        Some(APP_MAX_HEIGHT),
        project_settings.max_variant_height,
        key_limits.map(|l| l.max_height),
    ]
    .into_iter()
    .flatten()
    .min()
    .unwrap_or(APP_MAX_HEIGHT);

    for (name, cfg) in requested {
        validate_variant_name(name).map_err(AppError::BadRequest)?;
        cfg.validate()
            .map_err(|e| AppError::BadRequest(format!("variant '{}': {}", name, e)))?;

        if let Some(w) = cfg.width.or(cfg.max_width) {
            if w > eff_max_width {
                return Err(AppError::BadRequest(format!(
                    "variant '{}': width {} exceeds maximum allowed ({})",
                    name, w, eff_max_width
                )));
            }
        }
        if let Some(h) = cfg.height.or(cfg.max_height) {
            if h > eff_max_height {
                return Err(AppError::BadRequest(format!(
                    "variant '{}': height {} exceeds maximum allowed ({})",
                    name, h, eff_max_height
                )));
            }
        }
        if let (Some(w), Some(h)) = (cfg.width, cfg.height) {
            if (w as u64) * (h as u64) > APP_MAX_DECODED_PIXELS {
                return Err(AppError::BadRequest(format!(
                    "variant '{}': requested pixel count exceeds limit",
                    name
                )));
            }
        }

        if let Some(limits) = key_limits {
            let norm_limits = limits.normalized();
            let req_fmt = cfg
                .format
                .as_deref()
                .map(|f| {
                    let low = f.trim().to_ascii_lowercase();
                    if low == "jpeg" {
                        "jpg".to_string()
                    } else {
                        low
                    }
                })
                .unwrap_or_else(|| "original".to_string());

            if !norm_limits.allowed_formats.contains(&req_fmt) {
                return Err(AppError::BadRequest(format!(
                    "variant '{}': format '{}' is not allowed by API key limits",
                    name, req_fmt
                )));
            }
        }
    }

    Ok(())
}

#[utoipa::path(
    post,
    path = "/files/{id}/variants",
    params(("id" = Uuid, Path, description = "File ID")),
    request_body(content = HashMap<String, VariantConfig>),
    responses(
        (status = 200, description = "Matching variants already ready", body = GenerateVariantsResponse),
        (status = 202, description = "Variant generation queued or pending", body = GenerateVariantsResponse),
        (status = 400, description = "Validation error"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "File not found"),
        (status = 409, description = "Conflict (name collision or original unavailable)"),
    ),
    security(("bearer_auth" = []), ("api_key" = [])),
    tag = "File Management"
)]
pub async fn generate_file_variants(
    Path(id): Path<Uuid>,
    Extension(auth): Extension<AuthSession>,
    State(db): State<DatabaseConnection>,
    headers: HeaderMap,
    payload: Result<Json<HashMap<String, VariantConfig>>, JsonRejection>,
) -> Result<Response, AppError> {
    let Json(requested) = payload.map_err(|e| AppError::BadRequest(e.body_text()))?;

    let f = file::Entity::find_by_id(id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("File not found".into()))?;

    authorize_project_resource(&db, &auth, f.project_id, KeyPermission::CreateVariants).await?;
    let proj = ensure_project_writable(&db, f.project_id).await?;

    if !f.mime_type.starts_with("image/") || f.mime_type == "image/svg+xml" {
        return Err(AppError::BadRequest(
            "Dynamic variants are only supported for raster images".to_string(),
        ));
    }

    if f.original_status != "present" {
        return Err(AppError::Conflict(format!(
            "Cannot generate variants: original image is unavailable (status: {})",
            f.original_status
        )));
    }

    let proj_settings: ProjectSettings =
        serde_json::from_value(proj.settings.clone()).unwrap_or_default();

    let (api_key_id, key_limits, can_read) = match &auth {
        AuthSession::User(_) => (None, None, true),
        AuthSession::ApiKey(ctx) => (
            ctx.api_key.as_ref().map(|k| k.key_id),
            ctx.api_key.as_ref().and_then(|k| k.variant_limits.clone()),
            has_permission(ctx, KeyPermission::Read),
        ),
    };

    validate_variant_requests_against_limits(&requested, &proj_settings, key_limits.as_ref())?;

    // Lock the file row inside a transaction so concurrent identical requests serialize cleanly
    let txn = db.begin().await?;
    let _locked_row = txn
        .query_one(Statement::from_sql_and_values(
            txn.get_database_backend(),
            "SELECT id FROM files WHERE id = $1 FOR UPDATE",
            [id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::NotFound("File not found".into()))?;

    let existing_variants = file_variant::Entity::find()
        .filter(file_variant::Column::FileId.eq(id))
        .all(&txn)
        .await?;

    let mut existing_by_name: HashMap<String, file_variant::Model> = existing_variants
        .into_iter()
        .map(|v| (v.name.clone(), v))
        .collect();

    let existing_dynamic_count = existing_by_name
        .values()
        .filter(|v| v.source == "dynamic" && v.status != "failed")
        .count() as u32;

    let mut reused_ready: Vec<String> = Vec::new();
    let mut reused_pending_names: Vec<String> = Vec::new();
    let mut to_queue: HashMap<String, VariantConfig> = HashMap::new();
    let mut new_dynamic_slots: u32 = 0;

    for (name, raw_cfg) in &requested {
        let norm_cfg = raw_cfg.normalized();

        if let Some(existing) = existing_by_name.get(name) {
            let existing_cfg = existing
                .config_json
                .as_ref()
                .and_then(|v| serde_json::from_value::<VariantConfig>(v.clone()).ok())
                .map(|c| c.normalized());

            if existing_cfg.as_ref() != Some(&norm_cfg) {
                return Err(AppError::Conflict(format!(
                    "Variant '{}' already exists with different settings",
                    name
                )));
            }

            match existing.status.as_str() {
                "ready" => {
                    reused_ready.push(name.clone());
                    continue;
                }
                "pending" => {
                    reused_pending_names.push(name.clone());
                    continue;
                }
                _ => {
                    // failed/missing/unknown with identical config -> allow requeuing
                    to_queue.insert(name.clone(), norm_cfg);
                }
            }
        } else {
            new_dynamic_slots += 1;
            to_queue.insert(name.clone(), norm_cfg);
        }
    }

    // Check max_variants_per_image limit (stricter of project and API key limits)
    let eff_max_per_image = match (
        proj_settings.max_variants_per_image,
        key_limits.as_ref().map(|l| l.max_variants_per_image),
    ) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    if let Some(limit) = eff_max_per_image {
        if existing_dynamic_count + new_dynamic_slots > limit {
            return Err(AppError::BadRequest(format!(
                "Custom variants per image limit exceeded ({} + {} > {})",
                existing_dynamic_count, new_dynamic_slots, limit
            )));
        }
    }

    let mut job_refs: Vec<VariantJobRef> = Vec::new();

    if !reused_pending_names.is_empty() {
        let pending_jobs = job::Entity::find()
            .filter(job::Column::FileId.eq(id))
            .filter(job::Column::Status.is_in(["pending", "processing"]))
            .order_by_desc(job::Column::CreatedAt)
            .all(&txn)
            .await?;

        for pj in pending_jobs {
            if let Some(v_map) = pj.payload.get("variants").and_then(|v| v.as_object()) {
                let matching: Vec<String> = reused_pending_names
                    .iter()
                    .filter(|n| v_map.contains_key(n.as_str()))
                    .cloned()
                    .collect();
                if !matching.is_empty() {
                    job_refs.push(VariantJobRef {
                        id: pj.id,
                        status: pj.status,
                        variants: matching,
                    });
                }
            }
        }
    }

    let newly_queued = !to_queue.is_empty();
    if newly_queued {
        // Reserve project + key daily transforms atomically before inserting jobs
        reserve_transforms(
            &db,
            proj.id,
            api_key_id,
            key_limits.as_ref(),
            to_queue.len() as i64,
        )
        .await?;

        let now = chrono::Utc::now().naive_utc();
        let mut queued_names = Vec::with_capacity(to_queue.len());

        for (v_name, norm_cfg) in &to_queue {
            queued_names.push(v_name.clone());
            let cfg_val = serde_json::to_value(norm_cfg)
                .map_err(|e| AppError::InternalServerError(e.to_string()))?;

            if let Some(existing) = existing_by_name.remove(v_name) {
                let mut active: file_variant::ActiveModel = existing.into();
                active.status = Set("pending".to_string());
                active.config_json = Set(Some(cfg_val));
                active.updated_at = Set(now);
                active.update(&txn).await?;
            } else {
                let variant_id = Uuid::new_v4();
                let obj_key = format!(
                    "{}/variants/{}/{}.pending",
                    proj.id, id, variant_id
                );
                let fv = file_variant::ActiveModel {
                    id: Set(variant_id),
                    file_id: Set(id),
                    name: Set(v_name.clone()),
                    object_key: Set(obj_key),
                    bytes: Set(None),
                    mime_type: Set(None),
                    width: Set(None),
                    height: Set(None),
                    config_json: Set(Some(cfg_val)),
                    source: Set("dynamic".to_string()),
                    status: Set("pending".to_string()),
                    created_at: Set(now),
                    updated_at: Set(now),
                };
                fv.insert(&txn).await?;
            }
        }

        let job_id = Uuid::new_v4();
        let job_model = job::ActiveModel {
            id: Set(job_id),
            file_id: Set(id),
            status: Set("pending".to_string()),
            payload: Set(serde_json::json!({
                "type": "generate_variants",
                "source": "dynamic",
                "variants": to_queue
            })),
            attempt_count: Set(0),
            max_retries: Set(3),
            created_at: Set(now),
            updated_at: Set(now),
        };
        job_model.insert(&txn).await?;

        job_refs.push(VariantJobRef {
            id: job_id,
            status: "pending".to_string(),
            variants: queued_names,
        });
    }

    txn.commit().await?;

    let status_code = if newly_queued || !reused_pending_names.is_empty() {
        StatusCode::ACCEPTED
    } else {
        StatusCode::OK
    };

    let variants_payload = if can_read && !reused_ready.is_empty() {
        let bucket = match proj.bucket_id {
            Some(bid) => storage_bucket::Entity::find_by_id(bid).one(&db).await?,
            None => None,
        };
        let base_origin = request_base_origin(&headers);
        let ready_rows = file_variant::Entity::find()
            .filter(file_variant::Column::FileId.eq(id))
            .filter(file_variant::Column::Name.is_in(reused_ready.clone()))
            .filter(file_variant::Column::Status.eq("ready"))
            .all(&db)
            .await?;

        let mut map = serde_json::Map::new();
        for v in ready_rows {
            if let Some(u) = crate::services::file_presenter::build_object_url(
                &proj.url_mode,
                bucket.as_ref(),
                base_origin.as_deref(),
                id,
                &v.object_key,
                Some(&v.name),
            ) {
                map.insert(v.name, Value::String(u));
            }
        }
        Some(Value::Object(map))
    } else {
        None
    };

    let resp = GenerateVariantsResponse {
        status: if status_code == StatusCode::ACCEPTED {
            "queued".to_string()
        } else {
            "ready".to_string()
        },
        jobs: job_refs,
        reused_variants: reused_ready,
        variants: variants_payload,
    };

    Ok((status_code, Json(resp)).into_response())
}
