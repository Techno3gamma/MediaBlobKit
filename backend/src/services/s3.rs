use aws_sdk_s3::config::BehaviorVersion;
use aws_sdk_s3::operation::get_object::GetObjectOutput;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::Client;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    Set, TransactionTrait,
};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::config::{get_config, S3Provider};
use crate::entities::{project, storage_bucket, storage_reconciliation_task, user};
use crate::error::AppError;
use crate::utils::crypto::{decrypt_credentials, encrypt_credentials, BucketCredentials};

#[derive(Debug, Clone)]
pub struct HeadObjectInfo {
    pub content_length: i64,
    pub content_type: Option<String>,
    pub e_tag: Option<String>,
}

#[derive(Debug, Clone)]
pub enum HeadObjectOutcome {
    Found(HeadObjectInfo),
    Missing,
    Unresolved(String),
}

#[derive(Clone)]
pub struct S3Service {
    pub client: Client,
    pub bucket_id: Uuid,
    pub bucket_name: String,
    pub provider: S3Provider,
    pub endpoint: Option<String>,
    pub region: String,
    pub public_base_url: Option<String>,
    pub access_mode: String,
    pub updated_at: chrono::NaiveDateTime,
    pub encryption_key_version: i32,
}

impl S3Service {
    pub fn from_bucket_model(model: &storage_bucket::Model) -> Result<Self, AppError> {
        let creds = decrypt_credentials(&model.encrypted_credentials)?;
        let provider = S3Provider::parse(&model.provider)
            .map_err(|e| AppError::InternalServerError(e.to_string()))?;

        let client = Self::build_client(
            &creds.access_key_id,
            &creds.secret_access_key,
            &model.region,
            model.endpoint.as_deref(),
            provider,
        );

        Ok(Self {
            client,
            bucket_id: model.id,
            bucket_name: model.bucket_name.clone(),
            provider,
            endpoint: model.endpoint.clone(),
            region: model.region.clone(),
            public_base_url: model.public_base_url.clone(),
            access_mode: model.access_mode.clone(),
            updated_at: model.updated_at,
            encryption_key_version: model.encryption_key_version,
        })
    }

    pub fn build_client(
        access_key_id: &str,
        secret_access_key: &str,
        region_str: &str,
        endpoint: Option<&str>,
        provider: S3Provider,
    ) -> Client {
        let credentials = aws_sdk_s3::config::Credentials::new(
            access_key_id.to_string(),
            secret_access_key.to_string(),
            None,
            None,
            "mbk_bucket_config",
        );

        let region = aws_sdk_s3::config::Region::new(region_str.to_string());

        let mut builder = aws_sdk_s3::config::Builder::new()
            .behavior_version(BehaviorVersion::latest())
            .region(region)
            .credentials_provider(credentials);

        if let Some(ep) = endpoint.map(str::trim).filter(|s| !s.is_empty()) {
            builder = builder.endpoint_url(ep).force_path_style(true);
        } else if provider != S3Provider::Aws {
            builder = builder.force_path_style(true);
        }

        Client::from_conf(builder.build())
    }

    pub async fn check_connection(&self) -> Result<(), AppError> {
        self.client
            .head_bucket()
            .bucket(&self.bucket_name)
            .send()
            .await
            .map_err(|e| {
                AppError::BadRequest(format!(
                    "Failed to access bucket '{}': {}",
                    self.bucket_name, e
                ))
            })?;
        Ok(())
    }

    pub async fn put_object(
        &self,
        key: &str,
        data: Vec<u8>,
        content_type: &str,
    ) -> Result<(), AppError> {
        self.client
            .put_object()
            .bucket(&self.bucket_name)
            .key(key)
            .body(ByteStream::from(data))
            .content_type(content_type)
            .send()
            .await
            .map_err(|e| {
                tracing::error!(bucket = %self.bucket_name, key = %key, error = ?e, "S3 upload error");
                AppError::InternalServerError(format!("Failed to upload file to storage: {}", e))
            })?;
        Ok(())
    }

    pub async fn put_object_stream(
        &self,
        key: &str,
        body: ByteStream,
        content_length: Option<i64>,
        content_type: Option<&str>,
    ) -> Result<(), AppError> {
        let mut req = self
            .client
            .put_object()
            .bucket(&self.bucket_name)
            .key(key)
            .body(body);
        if let Some(len) = content_length {
            req = req.content_length(len);
        }
        if let Some(ct) = content_type {
            req = req.content_type(ct);
        }
        req.send().await.map_err(|e| {
            tracing::error!(bucket = %self.bucket_name, key = %key, error = ?e, "S3 stream upload error");
            AppError::InternalServerError(format!("Failed to upload stream to storage: {}", e))
        })?;
        Ok(())
    }

    pub async fn get_object(&self, key: &str) -> Result<Vec<u8>, AppError> {
        let resp = self
            .client
            .get_object()
            .bucket(&self.bucket_name)
            .key(key)
            .send()
            .await
            .map_err(|e| {
                if Self::is_not_found_sdk_err(&e) {
                    AppError::NotFound(format!("Object '{}' not found in storage", key))
                } else {
                    tracing::error!(bucket = %self.bucket_name, key = %key, error = ?e, "S3 download error");
                    AppError::InternalServerError(format!("Failed to download file from storage: {}", e))
                }
            })?;

        let data = resp.body.collect().await.map_err(|e| {
            tracing::error!(bucket = %self.bucket_name, key = %key, error = ?e, "S3 body read error");
            AppError::InternalServerError("Failed to read object body from storage".to_string())
        })?;

        Ok(data.into_bytes().to_vec())
    }

    pub async fn get_object_stream(
        &self,
        key: &str,
        range: Option<&str>,
    ) -> Result<GetObjectOutput, AppError> {
        let mut req = self
            .client
            .get_object()
            .bucket(&self.bucket_name)
            .key(key);
        if let Some(r) = range {
            req = req.range(r);
        }
        req.send().await.map_err(|e| {
            if Self::is_not_found_sdk_err(&e) {
                AppError::NotFound(format!("Object '{}' not found in storage", key))
            } else {
                tracing::error!(bucket = %self.bucket_name, key = %key, error = ?e, "S3 stream get error");
                AppError::InternalServerError(format!("Failed to read object from storage: {}", e))
            }
        })
    }

    pub async fn head_object(&self, key: &str) -> HeadObjectOutcome {
        let res = tokio::time::timeout(
            Duration::from_secs(15),
            self.client
                .head_object()
                .bucket(&self.bucket_name)
                .key(key)
                .send(),
        )
        .await;

        match res {
            Err(_) => HeadObjectOutcome::Unresolved("S3 HEAD timed out".to_string()),
            Ok(Ok(out)) => HeadObjectOutcome::Found(HeadObjectInfo {
                content_length: out.content_length().unwrap_or(0),
                content_type: out.content_type().map(|s| s.to_string()),
                e_tag: out.e_tag().map(|s| s.to_string()),
            }),
            Ok(Err(sdk_err)) => {
                if Self::is_not_found_sdk_err(&sdk_err) {
                    HeadObjectOutcome::Missing
                } else {
                    HeadObjectOutcome::Unresolved(format!("S3 HEAD error: {}", sdk_err))
                }
            }
        }
    }

    pub async fn delete_object(&self, key: &str) -> Result<(), AppError> {
        self.client
            .delete_object()
            .bucket(&self.bucket_name)
            .key(key)
            .send()
            .await
            .map_err(|e| {
                tracing::error!(bucket = %self.bucket_name, key = %key, error = ?e, "S3 delete error");
                AppError::InternalServerError("Failed to delete file from storage".to_string())
            })?;
        Ok(())
    }

    pub async fn copy_object_from(
        &self,
        source_bucket_name: &str,
        source_key: &str,
        dest_key: &str,
    ) -> Result<(), AppError> {
        let copy_source = format!(
            "{}/{}",
            source_bucket_name,
            source_key.trim_start_matches('/')
        );
        self.client
            .copy_object()
            .bucket(&self.bucket_name)
            .key(dest_key)
            .copy_source(copy_source)
            .send()
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!("Server-side copy failed: {}", e))
            })?;
        Ok(())
    }

    pub fn shares_provider_endpoint(&self, other: &S3Service) -> bool {
        self.provider == other.provider
            && self.endpoint.as_deref().map(|s| s.trim_end_matches('/'))
                == other.endpoint.as_deref().map(|s| s.trim_end_matches('/'))
            && self.region == other.region
    }

    pub async fn get_presigned_url(
        &self,
        key: &str,
        expires_in: Duration,
    ) -> Result<String, AppError> {
        let presigning_config = aws_sdk_s3::presigning::PresigningConfig::expires_in(expires_in)
            .map_err(|e| {
                tracing::error!("Presigning Config Error: {}", e);
                AppError::InternalServerError("Failed to configure presigner".to_string())
            })?;

        let presigned_req = self
            .client
            .get_object()
            .bucket(&self.bucket_name)
            .key(key)
            .presigned(presigning_config)
            .await
            .map_err(|e| {
                tracing::error!("Presigning Error: {}", e);
                AppError::InternalServerError("Failed to generate presigned URL".to_string())
            })?;

        Ok(presigned_req.uri().to_string())
    }

    fn is_not_found_sdk_err<E: std::fmt::Debug, R: std::fmt::Debug>(
        err: &aws_sdk_s3::error::SdkError<E, R>,
    ) -> bool {
        let dbg = format!("{:?}", err);
        dbg.contains("status: 404")
            || dbg.contains("StatusCode(404)")
            || dbg.contains("NoSuchKey")
            || dbg.contains("NotFound")
    }

    pub fn extract_s3_key(url_or_key: &str, bucket: &str) -> String {
        let trimmed = url_or_key.trim();
        if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
            return trimmed.to_string();
        }

        if let Some(idx) = trimmed.find(&format!("/{}/", bucket)) {
            trimmed[idx + bucket.len() + 2..].to_string()
        } else if let Ok(parsed) = url::Url::parse(trimmed) {
            parsed.path().trim_start_matches('/').to_string()
        } else {
            trimmed.to_string()
        }
    }
}

/// Thread-safe cache of bucket ID -> S3Service clients, invalidated when bucket credentials or mappings change.
pub struct BucketResolver {
    cache: RwLock<HashMap<Uuid, Arc<S3Service>>>,
}

impl BucketResolver {
    pub fn new() -> Self {
        Self {
            cache: RwLock::new(HashMap::new()),
        }
    }

    pub async fn resolve_bucket(
        &self,
        db: &DatabaseConnection,
        bucket_id: Uuid,
    ) -> Result<Arc<S3Service>, AppError> {
        let model = storage_bucket::Entity::find_by_id(bucket_id)
            .one(db)
            .await
            .map_err(AppError::DatabaseError)?
            .ok_or_else(|| AppError::NotFound("Storage bucket not found".to_string()))?;

        {
            let guard = self.cache.read().await;
            if let Some(cached) = guard.get(&bucket_id) {
                if cached.updated_at == model.updated_at
                    && cached.encryption_key_version == model.encryption_key_version
                {
                    return Ok(cached.clone());
                }
            }
        }

        let service = Arc::new(S3Service::from_bucket_model(&model)?);
        let mut guard = self.cache.write().await;
        guard.insert(bucket_id, service.clone());
        Ok(service)
    }

    pub async fn resolve_for_project(
        &self,
        db: &DatabaseConnection,
        project_id: Uuid,
    ) -> Result<(project::Model, storage_bucket::Model, Arc<S3Service>), AppError> {
        let proj = project::Entity::find_by_id(project_id)
            .one(db)
            .await
            .map_err(AppError::DatabaseError)?
            .ok_or_else(|| AppError::NotFound("Project not found".to_string()))?;

        let bucket_id = proj.bucket_id.ok_or_else(|| {
            AppError::Conflict(
                "Project has no storage bucket assigned. Map legacy storage in Settings before continuing."
                    .to_string(),
            )
        })?;

        let bucket = storage_bucket::Entity::find_by_id(bucket_id)
            .one(db)
            .await
            .map_err(AppError::DatabaseError)?
            .ok_or_else(|| AppError::NotFound("Assigned storage bucket not found".to_string()))?;

        let svc = self.resolve_bucket(db, bucket_id).await?;
        Ok((proj, bucket, svc))
    }

    pub async fn invalidate(&self, bucket_id: Uuid) {
        let mut guard = self.cache.write().await;
        guard.remove(&bucket_id);
    }
}

static RESOLVER: OnceLock<BucketResolver> = OnceLock::new();

pub fn bucket_resolver() -> &'static BucketResolver {
    RESOLVER.get_or_init(BucketResolver::new)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyImportOutcome {
    NothingToImport,
    ImportedOrBound { bucket_id: Uuid, bound_projects: u64 },
    AwaitingManualMapping { unassigned_projects: u64 },
}

/// Idempotent across replicas via PostgreSQL advisory lock.
/// Imports legacy S3 env vars into "Default Storage" ONLY if unassigned projects exist.
/// Fresh installations start with no buckets and require no S3 environment variables.
pub async fn import_legacy_bucket_if_needed(
    db: &DatabaseConnection,
) -> Result<LegacyImportOutcome, AppError> {
    let txn = db.begin().await.map_err(AppError::DatabaseError)?;
    txn.execute_unprepared("SELECT pg_advisory_xact_lock(98237461)")
        .await
        .map_err(AppError::DatabaseError)?;

    let unassigned = project::Entity::find()
        .filter(project::Column::BucketId.is_null())
        .all(&txn)
        .await
        .map_err(AppError::DatabaseError)?;

    if unassigned.is_empty() {
        // Ensure NOT NULL constraint if all rows are mapped
        let _ = txn
            .execute_unprepared("ALTER TABLE projects ALTER COLUMN bucket_id SET NOT NULL")
            .await;
        txn.commit().await.map_err(AppError::DatabaseError)?;
        return Ok(LegacyImportOutcome::NothingToImport);
    }

    // Check if an existing legacy default bucket was already imported
    let existing_legacy = storage_bucket::Entity::find()
        .filter(storage_bucket::Column::IsLegacyDefault.eq(true))
        .one(&txn)
        .await
        .map_err(AppError::DatabaseError)?;

    let bucket_model = if let Some(b) = existing_legacy {
        b
    } else {
        let Some(ref legacy) = get_config().legacy_s3 else {
            txn.commit().await.map_err(AppError::DatabaseError)?;
            tracing::warn!(
                unassigned_projects = unassigned.len(),
                "Legacy S3 environment variables unavailable; projects remain unassigned until an administrator maps a bucket"
            );
            return Ok(LegacyImportOutcome::AwaitingManualMapping {
                unassigned_projects: unassigned.len() as u64,
            });
        };

        // Validate custom endpoint if configured
        crate::utils::endpoint_validator::validate_storage_endpoint(
            legacy.s3_endpoint.as_deref(),
            legacy.s3_provider.as_str(),
        )
        .await?;

        let encrypted = encrypt_credentials(&BucketCredentials {
            access_key_id: legacy.aws_access_key_id.clone(),
            secret_access_key: legacy.aws_secret_access_key.clone(),
        })?;

        let su_user = user::Entity::find()
            .filter(user::Column::Role.eq(user::Role::Su))
            .one(&txn)
            .await
            .map_err(AppError::DatabaseError)?;

        let now = chrono::Utc::now().naive_utc();
        let access_mode = std::env::var("LEGACY_S3_ACCESS_MODE")
            .ok()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| s == "public" || s == "private")
            .unwrap_or_else(|| "private".to_string());

        let new_bucket = storage_bucket::ActiveModel {
            id: Set(Uuid::new_v4()),
            owner_id: Set(su_user.map(|u| u.id)),
            name: Set("Default Storage".to_string()),
            provider: Set(legacy.s3_provider.as_str().to_string()),
            endpoint: Set(legacy.s3_endpoint.clone()),
            region: Set(legacy.aws_region.clone()),
            bucket_name: Set(legacy.s3_bucket_name.clone()),
            public_base_url: Set(None),
            access_mode: Set(access_mode),
            visibility: Set("shared".to_string()),
            encrypted_credentials: Set(encrypted),
            encryption_key_version: Set(1),
            connection_status: Set("unknown".to_string()),
            last_checked_at: Set(None),
            last_error: Set(None),
            is_legacy_default: Set(true),
            created_at: Set(now),
            updated_at: Set(now),
        };
        new_bucket.insert(&txn).await.map_err(AppError::DatabaseError)?
    };

    let mut bound_count = 0u64;
    let now = chrono::Utc::now().naive_utc();
    for p in unassigned {
        let proj_id = p.id;
        let mut active: project::ActiveModel = p.into();
        active.bucket_id = Set(Some(bucket_model.id));
        active.updated_at = Set(now);
        active.update(&txn).await.map_err(AppError::DatabaseError)?;

        // Ensure reconciliation task exists for each bound project
        let has_task = storage_reconciliation_task::Entity::find()
            .filter(storage_reconciliation_task::Column::ProjectId.eq(proj_id))
            .one(&txn)
            .await
            .map_err(AppError::DatabaseError)?
            .is_some();
        if !has_task {
            let task = storage_reconciliation_task::ActiveModel {
                id: Set(Uuid::new_v4()),
                project_id: Set(proj_id),
                status: Set("pending".to_string()),
                last_file_id: Set(None),
                total_files: Set(0),
                scanned_files: Set(0),
                unresolved_count: Set(0),
                missing_count: Set(0),
                last_error: Set(None),
                started_at: Set(None),
                completed_at: Set(None),
                created_at: Set(now),
                updated_at: Set(now),
            };
            task.insert(&txn).await.map_err(AppError::DatabaseError)?;
        }

        bound_count += 1;
    }

    // Enforce NOT NULL on bucket_id now that all existing projects are bound
    txn.execute_unprepared("ALTER TABLE projects ALTER COLUMN bucket_id SET NOT NULL")
        .await
        .map_err(AppError::DatabaseError)?;

    txn.commit().await.map_err(AppError::DatabaseError)?;
    bucket_resolver().invalidate(bucket_model.id).await;

    tracing::info!(
        bucket_id = %bucket_model.id,
        bound_projects = bound_count,
        "Imported legacy S3 settings into Default Storage and bound projects"
    );

    Ok(LegacyImportOutcome::ImportedOrBound {
        bucket_id: bucket_model.id,
        bound_projects: bound_count,
    })
}
