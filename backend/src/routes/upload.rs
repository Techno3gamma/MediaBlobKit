use axum::{
    extract::{Multipart, State, Query},
    response::Json,
    Extension,
};
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use crate::entities::{file, job};
use crate::error::AppError;
use crate::middleware::api_key::ProjectContext;
use crate::services::s3::S3Service;
use sha2::{Digest, Sha256};

#[derive(Deserialize, utoipa::IntoParams)]
pub struct UploadImageQuery {
    /// Comma-separated variant names to generate (e.g. 'thumbnail,card'). Omit to generate all project variants.
    #[param(inline)]
    pub variants: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct FileUploadResponse {
    /// True when an identical file was reused within the project.
    duplicate: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    id: Uuid,
    url: String,
    filename: String,
    mime_type: String,
    size: i64,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ImageUploadResponse {
    /// True when an identical file was reused within the project.
    duplicate: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    id: Uuid,
    original_url: String,
    variants: serde_json::Value,
}

// Helper to get file extension
fn get_extension(filename: &str) -> String {
    std::path::Path::new(filename)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("bin")
        .to_lowercase()
}

// Helper to sanitize bucket name
fn sanitize_bucket_name(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
}

/// Check storage quota for a project. Returns error if quota exceeded.
async fn check_storage_quota(
    db: &DatabaseConnection,
    project: &ProjectContext,
    upload_size: i64,
) -> Result<(), AppError> {
    use crate::entities::project;
    let proj = project::Entity::find_by_id(project.id)
        .one(db)
        .await
        .map_err(AppError::DatabaseError)?
        .ok_or_else(|| AppError::NotFound("Project not found".to_string()))?;

    if proj.storage_limit_bytes != -1 && proj.storage_used_bytes + upload_size > proj.storage_limit_bytes {
        return Err(AppError::BadRequest(format!(
            "Storage quota exceeded: used {} + upload {} > limit {}",
            proj.storage_used_bytes, upload_size, proj.storage_limit_bytes
        )));
    }
    Ok(())
}

/// Check transforms quota for a project. Returns error if quota exceeded.
async fn check_transforms_quota(
    db: &DatabaseConnection,
    project: &ProjectContext,
    transform_count: i64,
) -> Result<(), AppError> {
    use crate::entities::project;
    let proj = project::Entity::find_by_id(project.id)
        .one(db)
        .await
        .map_err(AppError::DatabaseError)?
        .ok_or_else(|| AppError::NotFound("Project not found".to_string()))?;

    if proj.transforms_limit != -1 && proj.transforms_used + transform_count > proj.transforms_limit {
        return Err(AppError::BadRequest(format!(
            "Transform quota exceeded: used {} + requested {} > limit {}",
            proj.transforms_used, transform_count, proj.transforms_limit
        )));
    }
    Ok(())
}

/// Compute SHA-256 hash of data and return hex string.
fn compute_content_hash(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    format!("{:x}", hasher.finalize())
}

const DUPLICATE_MESSAGE: &str =
    "File already exists. Returning the same URLs without processing it again.";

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
        (status = 500, description = "Internal Server Error")
    ),
    security(
        ("api_key" = [])
    )
)]
pub async fn upload_file(
    State(db): State<DatabaseConnection>,
    Extension(project): Extension<ProjectContext>,
    mut multipart: Multipart,
) -> Result<Json<FileUploadResponse>, AppError> {
    while let Some(field) = multipart.next_field().await.map_err(|_| AppError::BadRequest("Invalid multipart data".to_string()))? {
        if field.name() == Some("file") {
            let filename = field.file_name().unwrap_or("unknown").to_string();
            let content_type = field.content_type().unwrap_or("application/octet-stream").to_string();
            let data = field.bytes().await.map_err(|_| AppError::InternalServerError("Failed to read file bytes".to_string()))?;
            let size = data.len() as i64;
            let ext = get_extension(&filename);
            
            let content_hash = compute_content_hash(&data);
            if let Some(existing) = find_duplicate(&db, project.id, &content_hash).await? {
                return Ok(Json(FileUploadResponse {
                    duplicate: true,
                    message: Some(DUPLICATE_MESSAGE.to_owned()),
                    id: existing.id,
                    url: crate::utils::build_s3_url(&existing.s3_key),
                    filename: existing.filename,
                    mime_type: existing.mime_type,
                    size: existing.size,
                }));
            }

            check_storage_quota(&db, &project, size).await?;
            let file_id = Uuid::new_v4();
            // Format: {project_name}-{project_id}/files/{file_id}.{ext}
            let s3_key = format!("{}-{}/files/{}.{}", sanitize_bucket_name(&project.name), project.id, file_id, ext);
            
            // Ensure bucket exists
            let s3_service = S3Service::new().await;
            s3_service.ensure_bucket_exists().await?;

            // Upload to S3
            s3_service.put_object(&s3_key, data.to_vec(), &content_type).await?;
            
            // Save to DB
            let file = file::ActiveModel {
                id: Set(file_id),
                project_id: Set(project.id),
                s3_key: Set(s3_key.clone()),
                filename: Set(filename.clone()),
                mime_type: Set(content_type.clone()),
                size: Set(size),
                status: Set("ready".to_string()),
                variants_json: Set(serde_json::json!({})),
                content_hash: Set(Some(content_hash)),
                created_at: Set(chrono::Utc::now().naive_utc()),
                updated_at: Set(chrono::Utc::now().naive_utc()),
            };
            
            let saved_file = file.insert(&db).await.map_err(AppError::DatabaseError)?;
            
            // Update storage quota tracking for project using parameterized update
            use sea_orm::sea_query::Expr;
            crate::entities::project::Entity::update_many()
                .col_expr(
                    crate::entities::project::Column::StorageUsedBytes,
                    Expr::col(crate::entities::project::Column::StorageUsedBytes).add(size),
                )
                .filter(crate::entities::project::Column::Id.eq(project.id))
                .exec(&db)
                .await
                .map_err(AppError::DatabaseError)?;

            // Construct URL
            let url = crate::utils::build_s3_url(&s3_key);

            println!("Upload | POST /upload/file | project={} | file={} | res=200", project.name, saved_file.filename);
            return Ok(Json(FileUploadResponse {
                duplicate: false,
                message: None,
                id: saved_file.id,
                url,
                filename: saved_file.filename,
                mime_type: saved_file.mime_type,
                size: saved_file.size,
            }));
        }
    }
    
    println!("Upload | POST /upload/file | project={} | res=400 | No file field found", project.name);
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
        (status = 500, description = "Internal Server Error")
    ),
    security(
        ("api_key" = [])
    )
)]
pub async fn upload_image(
    State(db): State<DatabaseConnection>,
    Extension(project): Extension<ProjectContext>,
    Query(query): Query<UploadImageQuery>,
    mut multipart: Multipart,
) -> Result<Json<ImageUploadResponse>, AppError> {
    // Parse requested variant filter (if specified)
    let requested_set: Option<std::collections::HashSet<String>> = query.variants.as_deref().map(|s| {
        s.split(',')
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .collect()
    });

    while let Some(field) = multipart.next_field().await.map_err(|_| AppError::BadRequest("Invalid multipart data".to_string()))? {
        if field.name() == Some("file") {
            let filename = field.file_name().unwrap_or("unknown").to_string();
            let mut content_type = field.content_type().unwrap_or("application/octet-stream").to_string();
            let ext = get_extension(&filename);
            
            // Normalize SVG and modern image content types
            if ext == "svg" {
                content_type = "image/svg+xml".to_string();
            } else if ext == "webp" && !content_type.starts_with("image/") {
                content_type = "image/webp".to_string();
            } else if ext == "avif" && !content_type.starts_with("image/") {
                content_type = "image/avif".to_string();
            }

            // Basic validation for image type
            if !content_type.starts_with("image/") && ext != "svg" && ext != "webp" && ext != "avif" && ext != "png" && ext != "jpg" && ext != "jpeg" {
                println!("Upload | POST /upload/image | project={} | res=400 | File is not an image", project.name);
                return Err(AppError::BadRequest("File is not an image".to_string()));
            }

            let data = field.bytes().await.map_err(|_| AppError::InternalServerError("Failed to read file bytes".to_string()))?;
            let size = data.len() as i64;

            let content_hash = compute_content_hash(&data);
            if let Some(existing) = find_duplicate(&db, project.id, &content_hash).await? {
                return Ok(Json(ImageUploadResponse {
                    duplicate: true,
                    message: Some(DUPLICATE_MESSAGE.to_owned()),
                    id: existing.id,
                    original_url: crate::utils::build_s3_url(&existing.s3_key),
                    variants: crate::utils::format_variants_json(&existing.variants_json),
                }));
            }

            check_storage_quota(&db, &project, size).await?;
            let file_id = Uuid::new_v4();
            // Format: {project_name}-{project_id}/images/original/{file_id}.{ext}
            let s3_key = format!("{}-{}/images/original/{}.{}", sanitize_bucket_name(&project.name), project.id, file_id, ext);

            let is_svg = content_type == "image/svg+xml" || ext == "svg";

            // Calculate future variant URLs
            let mut variants_map = serde_json::Map::new();
            let mut filtered_variants_config = std::collections::HashMap::new();

            if !is_svg {
                if let Some(variants_config) = &project.settings.variants {
                    for (variant_name, config) in variants_config {
                        if let Some(ref set) = requested_set {
                            if !set.contains(variant_name) {
                                continue;
                            }
                        }

                        filtered_variants_config.insert(variant_name.clone(), config.clone());

                        let variant_ext = crate::utils::image_processor::variant_extension(config.format.as_deref(), &data)?;
                        
                        let variant_key = format!("{}-{}/images/{}/{}.{}", 
                            sanitize_bucket_name(&project.name), 
                            project.id, 
                            variant_name, 
                            file_id, 
                            variant_ext
                        );

                        let variant_url = crate::utils::build_s3_url(&variant_key);
                        variants_map.insert(variant_name.clone(), serde_json::Value::String(variant_url));
                    }
                }
            }

            // Check transforms quota before queuing
            let transform_count = filtered_variants_config.len() as i64;
            if transform_count > 0 {
                check_transforms_quota(&db, &project, transform_count).await?;
            }

            // Only write the original after variant formats and quotas are validated.
            let s3_service = S3Service::new().await;
            s3_service.ensure_bucket_exists().await?;
            s3_service.put_object(&s3_key, data.to_vec(), &content_type).await?;
            
            let variants = serde_json::Value::Object(variants_map);

            // Save to DB (SVGs are immediately marked ready, raster images queued for processing)
            let file_status = if is_svg || filtered_variants_config.is_empty() {
                "ready"
            } else {
                "processing"
            };

            let file = file::ActiveModel {
                id: Set(file_id),
                project_id: Set(project.id),
                s3_key: Set(s3_key.clone()),
                filename: Set(filename),
                mime_type: Set(content_type),
                size: Set(size),
                status: Set(file_status.to_string()),
                variants_json: Set(variants.clone()),
                content_hash: Set(Some(content_hash)),
                created_at: Set(chrono::Utc::now().naive_utc()),
                updated_at: Set(chrono::Utc::now().naive_utc()),
            };

            let saved_file = file.insert(&db).await.map_err(AppError::DatabaseError)?;

            // Update storage quota tracking for project using parameterized update
            use sea_orm::sea_query::Expr;
            crate::entities::project::Entity::update_many()
                .col_expr(
                    crate::entities::project::Column::StorageUsedBytes,
                    Expr::col(crate::entities::project::Column::StorageUsedBytes).add(size),
                )
                .filter(crate::entities::project::Column::Id.eq(project.id))
                .exec(&db)
                .await
                .map_err(AppError::DatabaseError)?;

            // Only enqueue worker job if raster transformations are configured
            if !is_svg && !filtered_variants_config.is_empty() {
                let job = job::ActiveModel {
                    id: Set(Uuid::new_v4()),
                    file_id: Set(saved_file.id),
                    status: Set("pending".to_string()),
                    payload: Set(serde_json::json!({
                        "variants": filtered_variants_config
                    })),
                    attempt_count: Set(0),
                    max_retries: Set(3),
                    created_at: Set(chrono::Utc::now().naive_utc()),
                    updated_at: Set(chrono::Utc::now().naive_utc()),
                };

                job.insert(&db).await.map_err(AppError::DatabaseError)?;
            }

            // Construct URL
            let url = crate::utils::build_s3_url(&s3_key);

            println!("Upload | POST /upload/image | project={} | file={} | res=200", project.name, file_id);
            return Ok(Json(ImageUploadResponse {
                duplicate: false,
                message: None,
                id: file_id,
                original_url: url,
                variants,
            }));
        }
    }

    println!("Upload | POST /upload/image | project={} | res=400 | No file field found", project.name);
    Err(AppError::BadRequest("No file field found".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, extract::FromRequest, http::Request};
    use sea_orm::{ConnectOptions, ConnectionTrait, Database, Schema};

    async fn renamed_upload() -> Multipart {
        let request = Request::post("/")
            .header("Content-Type", "multipart/form-data; boundary=test")
            .body(Body::from(concat!(
                "--test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"renamed.png\"\r\n",
                "Content-Type: image/png\r\n\r\ncontent\r\n--test--\r\n"
            )))
            .unwrap();
        Multipart::from_request(request, &()).await.unwrap()
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL (PostgreSQL) and application configuration"]
    async fn duplicate_uploads_reuse_stored_metadata_without_quota_checks_or_jobs() {
        let mut options = ConnectOptions::new(std::env::var("TEST_DATABASE_URL").unwrap());
        options.max_connections(1);
        let db = Database::connect(options).await.unwrap();
        let backend = db.get_database_backend();
        let mut table = Schema::new(backend).create_table_from_entity(file::Entity);
        db.execute_unprepared("CREATE TEMP TABLE projects (id UUID PRIMARY KEY)")
            .await
            .unwrap();
        table.temporary();
        db.execute(backend.build(&table)).await.unwrap();

        let project = ProjectContext {
            id: Uuid::new_v4(),
            name: "test".into(),
            settings: Default::default(),
        };
        db.execute_unprepared(&format!("INSERT INTO projects VALUES ('{}')", project.id))
            .await
            .unwrap();
        let id = Uuid::new_v4();
        let now = chrono::Utc::now().naive_utc();
        let hash = compute_content_hash(b"content");
        let variants = serde_json::json!({"thumb": crate::utils::build_s3_url("thumb.png")});
        file::ActiveModel {
            id: Set(id),
            project_id: Set(project.id),
            filename: Set("original.png".into()),
            s3_key: Set("original.png".into()),
            mime_type: Set("image/png".into()),
            size: Set(7),
            status: Set("ready".into()),
            content_hash: Set(Some(hash.clone())),
            variants_json: Set(variants.clone()),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&db)
        .await
        .unwrap();
        assert!(find_duplicate(&db, Uuid::new_v4(), &hash)
            .await
            .unwrap()
            .is_none());

        let Json(raw) = upload_file(
            State(db.clone()),
            Extension(project.clone()),
            renamed_upload().await,
        )
        .await
        .unwrap();
        assert!(raw.duplicate);
        assert_eq!(raw.message.as_deref(), Some(DUPLICATE_MESSAGE));
        assert_eq!(raw.id, id);
        assert_eq!(raw.filename, "original.png");
        assert_eq!(raw.url, crate::utils::build_s3_url("original.png"));

        let Json(image) = upload_image(
            State(db),
            Extension(project),
            Query(UploadImageQuery {
                variants: Some("other".into()),
            }),
            renamed_upload().await,
        )
        .await
        .unwrap();
        assert!(image.duplicate);
        assert_eq!(image.message, raw.message);
        assert_eq!(image.id, id);
        assert_eq!(image.original_url, raw.url);
        assert_eq!(image.variants, variants);
    }
}
