use axum::{
    extract::{Multipart, Query, State},
    http::HeaderMap,
    response::Json,
    Extension,
};
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set, TransactionTrait};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use crate::entities::{file, file_variant, job};
use crate::error::AppError;
use crate::middleware::api_key::{has_permission, require_project_permission, KeyPermission, ProjectContext};
use crate::models::settings::{ProjectSettings, VariantConfig};
use crate::routes::files::validate_variant_requests_against_limits;
use crate::services::file_presenter::build_object_url;
use crate::services::s3::bucket_resolver;
use crate::services::storage_accounting::{
    commit_storage_reservation, ensure_project_writable, release_storage_reservation,
    reserve_storage, reserve_transforms,
};
use crate::utils::request_base_origin;

#[derive(Deserialize, utoipa::IntoParams)]
pub struct UploadImageQuery {
    /// Comma-separated variant names to generate (e.g. 'thumbnail,card'). Omit to generate all project variants.
    #[param(inline)]
    pub variants: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct FileUploadResponse {
    /// True when an identical file was reused within the project.
    pub duplicate: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ImageUploadResponse {
    /// True when an identical file was reused within the project.
    pub duplicate: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variants: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_id: Option<Uuid>,
}

fn get_extension(filename: &str) -> String {
    std::path::Path::new(filename)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("bin")
        .to_lowercase()
}

fn compute_content_hash(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    format!("{:x}", hasher.finalize())
}

const DUPLICATE_MESSAGE: &str =
    "File already exists. Returning the same URLs without processing it again.";
const WRITE_ONLY_ACK_MESSAGE: &str = "Upload acknowledged.";

async fn find_duplicate(
    db: &DatabaseConnection,
    project_id: Uuid,
    content_hash: &str,
) -> Result<Option<file::Model>, AppError> {
    file::Entity::find()
        .filter(file::Column::ProjectId.eq(project_id))
        .filter(file::Column::ContentHash.eq(content_hash))
        .one(db)
        .await
        .map_err(AppError::DatabaseError)
}

#[utoipa::path(
    post,
    path = "/upload/file",
    tag = "File Upload",
    request_body(content = Vec<u8>, content_type = "multipart/form-data"),
    responses(
        (status = 200, description = "File uploaded or reused without additional processing", body = FileUploadResponse),
        (status = 400, description = "Bad Request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 409, description = "Project writes paused for migration"),
    ),
    security(("api_key" = []), ("bearer_auth" = []))
)]
pub async fn upload_file(
    State(db): State<DatabaseConnection>,
    Extension(project): Extension<ProjectContext>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<Json<FileUploadResponse>, AppError> {
    require_project_permission(&project, KeyPermission::Write)?;
    let proj_model = ensure_project_writable(&db, project.id).await?;
    let can_read = has_permission(&project, KeyPermission::Read);
    let base_origin = request_base_origin(&headers);

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| AppError::BadRequest("Invalid multipart data".to_string()))?
    {
        if field.name() == Some("file") {
            let filename = field.file_name().unwrap_or("unknown").to_string();
            let content_type = field
                .content_type()
                .unwrap_or("application/octet-stream")
                .to_string();
            let data = field
                .bytes()
                .await
                .map_err(|_| AppError::InternalServerError("Failed to read file bytes".to_string()))?;
            let size = data.len() as i64;
            if let Some(max_bytes) = project.settings.max_upload_bytes {
                if size > max_bytes {
                    return Err(AppError::BadRequest(format!(
                        "File size {} exceeds project max_upload_bytes ({})",
                        size, max_bytes
                    )));
                }
            }
            let ext = get_extension(&filename);

            let content_hash = compute_content_hash(&data);
            if let Some(existing) = find_duplicate(&db, project.id, &content_hash).await? {
                if !can_read {
                    return Ok(Json(FileUploadResponse {
                        duplicate: true,
                        message: Some(WRITE_ONLY_ACK_MESSAGE.to_owned()),
                        id: None,
                        url: None,
                        filename: None,
                        mime_type: None,
                        size: None,
                    }));
                }

                let (_p, bucket, _) = bucket_resolver()
                    .resolve_for_project(&db, project.id)
                    .await?;
                let url = if existing.original_status == "deleted" || existing.original_status == "missing" {
                    None
                } else {
                    build_object_url(
                        &proj_model.url_mode,
                        Some(&bucket),
                        base_origin.as_deref(),
                        existing.id,
                        &existing.s3_key,
                        None,
                    )
                };

                return Ok(Json(FileUploadResponse {
                    duplicate: true,
                    message: Some(DUPLICATE_MESSAGE.to_owned()),
                    id: Some(existing.id),
                    url,
                    filename: Some(existing.filename),
                    mime_type: Some(existing.mime_type),
                    size: Some(existing.size),
                }));
            }

            let (_p, bucket, s3_service) = bucket_resolver()
                .resolve_for_project(&db, project.id)
                .await?;

            // Reserve quota before writing to storage
            reserve_storage(&db, project.id, size).await?;

            let file_id = Uuid::new_v4();
            // Immutable ID-based key for new uploads
            let s3_key = format!("{}/files/{}.{}", project.id, file_id, ext);

            if let Err(e) = s3_service.put_object(&s3_key, data.to_vec(), &content_type).await {
                let _ = release_storage_reservation(&db, project.id, size).await;
                return Err(e);
            }

            let now = chrono::Utc::now().naive_utc();
            let txn_res: Result<file::Model, AppError> = async {
                let txn = db.begin().await?;
                let file_active = file::ActiveModel {
                    id: Set(file_id),
                    project_id: Set(project.id),
                    s3_key: Set(s3_key.clone()),
                    filename: Set(filename.clone()),
                    mime_type: Set(content_type.clone()),
                    size: Set(size),
                    original_status: Set("present".to_string()),
                    original_bytes: Set(Some(size)),
                    original_width: Set(None),
                    original_height: Set(None),
                    status: Set("ready".to_string()),
                    variants_json: Set(serde_json::json!({})),
                    content_hash: Set(Some(content_hash)),
                    created_at: Set(now),
                    updated_at: Set(now),
                };
                let saved = file_active.insert(&txn).await?;
                commit_storage_reservation(&txn, project.id, size, size).await?;
                txn.commit().await?;
                Ok(saved)
            }
            .await;

            let saved_file = match txn_res {
                Ok(s) => s,
                Err(e) => {
                    let _ = s3_service.delete_object(&s3_key).await;
                    let _ = release_storage_reservation(&db, project.id, size).await;
                    return Err(e);
                }
            };

            let expose_urls = can_read || proj_model.access_policy == "public";
            let url = if expose_urls {
                build_object_url(
                    &proj_model.url_mode,
                    Some(&bucket),
                    base_origin.as_deref(),
                    saved_file.id,
                    &s3_key,
                    None,
                )
            } else {
                None
            };

            return Ok(Json(FileUploadResponse {
                duplicate: false,
                message: None,
                id: Some(saved_file.id),
                url,
                filename: if can_read { Some(saved_file.filename) } else { None },
                mime_type: if can_read { Some(saved_file.mime_type) } else { None },
                size: if can_read { Some(saved_file.size) } else { None },
            }));
        }
    }

    Err(AppError::BadRequest("No file field found".to_string()))
}

#[utoipa::path(
    post,
    path = "/upload/image",
    tag = "File Upload",
    params(
        ("variants" = Option<String>, Query, description = "Comma-separated list of variant names to generate (e.g. 'thumbnail,card')")
    ),
    request_body(content = Vec<u8>, content_type = "multipart/form-data"),
    responses(
        (status = 200, description = "Image uploaded or reused without additional processing", body = ImageUploadResponse),
        (status = 400, description = "Bad Request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 409, description = "Conflict / Project writes paused"),
    ),
    security(("api_key" = []), ("bearer_auth" = []))
)]
pub async fn upload_image(
    State(db): State<DatabaseConnection>,
    Extension(project): Extension<ProjectContext>,
    headers: HeaderMap,
    Query(query): Query<UploadImageQuery>,
    mut multipart: Multipart,
) -> Result<Json<ImageUploadResponse>, AppError> {
    require_project_permission(&project, KeyPermission::Write)?;
    let proj_model = ensure_project_writable(&db, project.id).await?;
    let can_read = has_permission(&project, KeyPermission::Read);
    let base_origin = request_base_origin(&headers);

    let requested_set: Option<HashSet<String>> = query.variants.as_deref().map(|s| {
        s.split(',')
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .collect()
    });

    let mut file_payload: Option<(String, String, Vec<u8>)> = None;
    let mut custom_variants_raw: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| AppError::BadRequest("Invalid multipart data".to_string()))?
    {
        match field.name() {
            Some("file") => {
                let filename = field.file_name().unwrap_or("unknown").to_string();
                let ct = field
                    .content_type()
                    .unwrap_or("application/octet-stream")
                    .to_string();
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|_| AppError::InternalServerError("Failed to read file bytes".to_string()))?
                    .to_vec();
                file_payload = Some((filename, ct, bytes));
            }
            Some("custom_variants") => {
                let text = field
                    .text()
                    .await
                    .map_err(|_| AppError::BadRequest("Invalid custom_variants field".to_string()))?;
                if !text.trim().is_empty() {
                    custom_variants_raw = Some(text);
                }
            }
            _ => {}
        }
    }

    let (filename, mut content_type, data) =
        file_payload.ok_or_else(|| AppError::BadRequest("No file field found".to_string()))?;

    // Parse & authorize inline custom_variants if supplied
    let custom_variants: HashMap<String, VariantConfig> = if let Some(ref raw) = custom_variants_raw {
        let parsed: HashMap<String, VariantConfig> = serde_json::from_str(raw)
            .map_err(|e| AppError::BadRequest(format!("Invalid custom_variants JSON: {}", e)))?;
        if !parsed.is_empty() {
            require_project_permission(&project, KeyPermission::CreateVariants)?;
        }
        parsed
    } else {
        HashMap::new()
    };

    let ext = get_extension(&filename);
    if ext == "svg" {
        content_type = "image/svg+xml".to_string();
    } else if ext == "webp" && !content_type.starts_with("image/") {
        content_type = "image/webp".to_string();
    } else if ext == "avif" && !content_type.starts_with("image/") {
        content_type = "image/avif".to_string();
    }

    if !content_type.starts_with("image/")
        && !matches!(
            ext.as_str(),
            "svg" | "webp" | "avif" | "png" | "jpg" | "jpeg"
        )
    {
        return Err(AppError::BadRequest("File is not an image".to_string()));
    }

    let size = data.len() as i64;
    if let Some(max_bytes) = project.settings.max_upload_bytes {
        if size > max_bytes {
            return Err(AppError::BadRequest(format!(
                "Image size {} exceeds project max_upload_bytes ({})",
                size, max_bytes
            )));
        }
    }

    // Duplicate check (skip all processing even if custom_variants provided)
    let content_hash = compute_content_hash(&data);
    if let Some(existing) = find_duplicate(&db, project.id, &content_hash).await? {
        if !can_read {
            return Ok(Json(ImageUploadResponse {
                duplicate: true,
                message: Some(WRITE_ONLY_ACK_MESSAGE.to_owned()),
                id: None,
                original_url: None,
                variants: None,
                job_id: None,
            }));
        }

        let (_p, bucket, _) = bucket_resolver()
            .resolve_for_project(&db, project.id)
            .await?;
        let fvars = file_variant::Entity::find()
            .filter(file_variant::Column::FileId.eq(existing.id))
            .all(&db)
            .await?;
        let presented = crate::services::file_presenter::present_file(
            existing,
            fvars,
            &proj_model,
            Some(&bucket),
            base_origin.as_deref(),
        );

        return Ok(Json(ImageUploadResponse {
            duplicate: true,
            message: Some(DUPLICATE_MESSAGE.to_owned()),
            id: Some(presented.id),
            original_url: presented.url,
            variants: Some(presented.variants),
            job_id: None,
        }));
    }

    let is_svg = content_type == "image/svg+xml" || ext == "svg";
    let proj_settings: ProjectSettings =
        serde_json::from_value(proj_model.settings.clone()).unwrap_or_default();

    let (api_key_id, key_limits) = match &project.api_key {
        Some(k) => (Some(k.key_id), k.variant_limits.clone()),
        None => (None, None),
    };

    if !is_svg && !custom_variants.is_empty() {
        validate_variant_requests_against_limits(
            &custom_variants,
            &proj_settings,
            key_limits.as_ref(),
        )?;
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
            if custom_variants.len() as u32 > limit {
                return Err(AppError::BadRequest(format!(
                    "Custom variants count {} exceeds limit ({})",
                    custom_variants.len(),
                    limit
                )));
            }
        }
    }

    let file_id = Uuid::new_v4();
    let s3_key = format!("{}/images/original/{}.{}", project.id, file_id, ext);

    let mut combined_variants: HashMap<String, VariantConfig> = HashMap::new();
    let mut variant_sources: HashMap<String, String> = HashMap::new();
    let mut planned_variant_records: Vec<(Uuid, String, String, VariantConfig, String)> = Vec::new();

    if !is_svg {
        if let Some(variants_config) = &project.settings.variants {
            for (variant_name, config) in variants_config {
                if let Some(ref set) = requested_set {
                    if !set.contains(variant_name) {
                        continue;
                    }
                }
                let variant_ext =
                    crate::utils::image_processor::variant_extension(config.format.as_deref(), &data)?;
                let norm = config.normalized();
                let variant_id = Uuid::new_v4();
                let variant_key = format!("{}/variants/{}/{}.{}", project.id, file_id, variant_id, variant_ext);

                combined_variants.insert(variant_name.clone(), norm.clone());
                variant_sources.insert(variant_name.clone(), "preset".to_string());
                planned_variant_records.push((
                    variant_id,
                    variant_name.clone(),
                    variant_key,
                    norm,
                    "preset".to_string(),
                ));
            }
        }

        for (variant_name, config) in &custom_variants {
            let norm = config.normalized();
            if let Some(existing_preset) = combined_variants.get(variant_name) {
                if existing_preset != &norm {
                    return Err(AppError::Conflict(format!(
                        "Custom variant '{}' collides with selected preset using different settings",
                        variant_name
                    )));
                }
                continue;
            }
            let variant_ext =
                crate::utils::image_processor::variant_extension(config.format.as_deref(), &data)?;
            let variant_id = Uuid::new_v4();
            let variant_key = format!("{}/variants/{}/{}.{}", project.id, file_id, variant_id, variant_ext);

            combined_variants.insert(variant_name.clone(), norm.clone());
            variant_sources.insert(variant_name.clone(), "dynamic".to_string());
            planned_variant_records.push((
                variant_id,
                variant_name.clone(),
                variant_key,
                norm,
                "dynamic".to_string(),
            ));
        }
    }

    let (_p, bucket, s3_service) = bucket_resolver()
        .resolve_for_project(&db, project.id)
        .await?;

    // Reserve storage quota before writing to S3
    reserve_storage(&db, project.id, size).await?;

    // Reserve transforms quota (only charge API key daily transforms for custom/dynamic or all? Reserve for dynamic count for key daily limit, and all for project quota)
    let total_transforms = combined_variants.len() as i64;
    if total_transforms > 0 {
        let dynamic_count = variant_sources.values().filter(|s| *s == "dynamic").count() as i64;
        // Project transforms quota covers all transforms; API key daily limit covers dynamic transforms
        if dynamic_count > 0 {
            if let Err(e) = reserve_transforms(
                &db,
                project.id,
                api_key_id,
                key_limits.as_ref(),
                dynamic_count,
            )
            .await
            {
                let _ = release_storage_reservation(&db, project.id, size).await;
                return Err(e);
            }
        }
        let preset_count = total_transforms - dynamic_count;
        if preset_count > 0 {
            if let Err(e) = reserve_transforms(&db, project.id, None, None, preset_count).await {
                let _ = release_storage_reservation(&db, project.id, size).await;
                return Err(e);
            }
        }
    }

    if let Err(e) = s3_service
        .put_object(&s3_key, data.to_vec(), &content_type)
        .await
    {
        let _ = release_storage_reservation(&db, project.id, size).await;
        return Err(e);
    }

    let file_status = if is_svg || combined_variants.is_empty() {
        "ready"
    } else {
        "processing"
    };

    let now = chrono::Utc::now().naive_utc();
    let mut queued_job_id = None;

    let txn_res: Result<(), AppError> = async {
        let txn = db.begin().await?;

        let file_active = file::ActiveModel {
            id: Set(file_id),
            project_id: Set(project.id),
            s3_key: Set(s3_key.clone()),
            filename: Set(filename),
            mime_type: Set(content_type),
            size: Set(size),
            original_status: Set("present".to_string()),
            original_bytes: Set(Some(size)),
            original_width: Set(None),
            original_height: Set(None),
            status: Set(file_status.to_string()),
            variants_json: Set(serde_json::json!({})),
            content_hash: Set(Some(content_hash)),
            created_at: Set(now),
            updated_at: Set(now),
        };
        file_active.insert(&txn).await?;

        for (v_id, v_name, v_key, v_cfg, v_src) in &planned_variant_records {
            let cfg_val = serde_json::to_value(v_cfg)
                .map_err(|e| AppError::InternalServerError(e.to_string()))?;
            let fv = file_variant::ActiveModel {
                id: Set(*v_id),
                file_id: Set(file_id),
                name: Set(v_name.clone()),
                object_key: Set(v_key.clone()),
                bytes: Set(None),
                mime_type: Set(None),
                width: Set(None),
                height: Set(None),
                config_json: Set(Some(cfg_val)),
                source: Set(v_src.clone()),
                status: Set("pending".to_string()),
                created_at: Set(now),
                updated_at: Set(now),
            };
            fv.insert(&txn).await?;
        }

        if !is_svg && !combined_variants.is_empty() {
            let j_id = Uuid::new_v4();
            queued_job_id = Some(j_id);
            let job_active = job::ActiveModel {
                id: Set(j_id),
                file_id: Set(file_id),
                status: Set("pending".to_string()),
                payload: Set(serde_json::json!({
                    "type": "generate_variants",
                    "variants": combined_variants,
                    "sources": variant_sources
                })),
                attempt_count: Set(0),
                max_retries: Set(3),
                created_at: Set(now),
                updated_at: Set(now),
            };
            job_active.insert(&txn).await?;
        }

        commit_storage_reservation(&txn, project.id, size, size).await?;
        txn.commit().await?;
        Ok(())
    }
    .await;

    if let Err(e) = txn_res {
        let _ = s3_service.delete_object(&s3_key).await;
        let _ = release_storage_reservation(&db, project.id, size).await;
        return Err(e);
    }

    let expose_urls = can_read || proj_model.access_policy == "public";
    let original_url = if expose_urls {
        build_object_url(
            &proj_model.url_mode,
            Some(&bucket),
            base_origin.as_deref(),
            file_id,
            &s3_key,
            None,
        )
    } else {
        None
    };

    let variants_value = if expose_urls {
        let mut vmap = serde_json::Map::new();
        for (_vid, vname, vkey, _cfg, _src) in &planned_variant_records {
            if let Some(u) = build_object_url(
                &proj_model.url_mode,
                Some(&bucket),
                base_origin.as_deref(),
                file_id,
                vkey,
                Some(vname),
            ) {
                vmap.insert(vname.clone(), serde_json::Value::String(u));
            }
        }
        Some(serde_json::Value::Object(vmap))
    } else {
        None
    };

    Ok(Json(ImageUploadResponse {
        duplicate: false,
        message: None,
        id: Some(file_id),
        original_url,
        variants: variants_value,
        job_id: queued_job_id,
    }))
}
