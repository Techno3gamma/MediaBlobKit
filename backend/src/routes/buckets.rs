use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, EntityTrait,
    IntoActiveModel, PaginatorTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::S3Provider;
use crate::entities::{
    bucket_access_grant::{self, Entity as BucketGrant},
    project, project_migration,
    storage_bucket::{self, Entity as StorageBucket},
    storage_reconciliation_task,
    user::{self, Role},
};
use crate::error::AppError;
use crate::middleware::auth::AuthUser;
use crate::services::s3::{bucket_resolver, S3Service};
use crate::utils::crypto::{encrypt_credentials, BucketCredentials};
use crate::utils::endpoint_validator::{validate_public_base_url, validate_storage_endpoint};

#[derive(Deserialize, utoipa::ToSchema)]
pub struct CreateBucketRequest {
    pub name: String,
    pub provider: String,
    pub endpoint: Option<String>,
    pub region: String,
    pub bucket_name: String,
    pub public_base_url: Option<String>,
    pub access_mode: String, // "private" | "public"
    pub visibility: Option<String>, // "private" | "shared"
    pub access_key_id: String,
    pub secret_access_key: String,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct UpdateBucketRequest {
    pub name: Option<String>,
    pub provider: Option<String>,
    pub endpoint: Option<String>,
    pub region: Option<String>,
    pub bucket_name: Option<String>,
    pub public_base_url: Option<String>,
    pub access_mode: Option<String>,
    pub visibility: Option<String>,
    pub access_key_id: Option<String>,
    pub secret_access_key: Option<String>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct BucketGrantRequest {
    pub user_id: Option<Uuid>,
    pub username: Option<String>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct MapLegacyRequest {
    pub bucket_id: Uuid,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BucketGrantResponse {
    pub id: Uuid,
    pub bucket_id: Uuid,
    pub user_id: Uuid,
    pub username: String,
    pub created_at: chrono::NaiveDateTime,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct StorageBucketResponse {
    pub id: Uuid,
    pub owner_id: Option<Uuid>,
    pub name: String,
    pub provider: String,
    pub endpoint: Option<String>,
    pub region: String,
    pub bucket_name: String,
    pub public_base_url: Option<String>,
    pub access_mode: String,
    pub visibility: String,
    pub connection_status: String,
    pub last_checked_at: Option<chrono::NaiveDateTime>,
    pub last_error: Option<String>,
    pub is_legacy_default: bool,
    pub assigned_project_count: u64,
    pub can_manage: bool,
    pub created_at: chrono::NaiveDateTime,
    pub updated_at: chrono::NaiveDateTime,
}

fn normalize_access_mode(mode: &str) -> Result<String, AppError> {
    match mode.trim().to_ascii_lowercase().as_str() {
        "private" => Ok("private".to_string()),
        "public" => Ok("public".to_string()),
        _ => Err(AppError::BadRequest(
            "access_mode must be 'private' or 'public'".to_string(),
        )),
    }
}

fn normalize_visibility(vis: &str) -> Result<String, AppError> {
    match vis.trim().to_ascii_lowercase().as_str() {
        "private" => Ok("private".to_string()),
        "shared" => Ok("shared".to_string()),
        _ => Err(AppError::BadRequest(
            "visibility must be 'private' or 'shared'".to_string(),
        )),
    }
}

fn can_manage_bucket(user: &AuthUser, bucket: &storage_bucket::Model) -> bool {
    if user.role == Role::Su {
        return true;
    }
    if bucket.owner_id == Some(user.id) {
        return true;
    }
    if bucket.owner_id.is_none() && user.role == Role::Admin {
        return true;
    }
    false
}

pub async fn can_user_use_bucket(
    db: &DatabaseConnection,
    user: &AuthUser,
    bucket_id: Uuid,
) -> Result<storage_bucket::Model, AppError> {
    let bucket = StorageBucket::find_by_id(bucket_id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("Storage bucket not found".to_string()))?;

    if can_manage_bucket(user, &bucket) || bucket.visibility == "shared" {
        return Ok(bucket);
    }

    let grant = BucketGrant::find()
        .filter(bucket_access_grant::Column::BucketId.eq(bucket_id))
        .filter(bucket_access_grant::Column::UserId.eq(user.id))
        .one(db)
        .await?;

    if grant.is_some() {
        return Ok(bucket);
    }

    Err(AppError::Forbidden(
        "You do not have permission to use this storage bucket".to_string(),
    ))
}

async fn to_bucket_response(
    db: &DatabaseConnection,
    user: &AuthUser,
    bucket: storage_bucket::Model,
) -> Result<StorageBucketResponse, AppError> {
    let count = project::Entity::find()
        .filter(project::Column::BucketId.eq(bucket.id))
        .count(db)
        .await?;

    let can_manage = can_manage_bucket(user, &bucket);

    Ok(StorageBucketResponse {
        id: bucket.id,
        owner_id: bucket.owner_id,
        name: bucket.name,
        provider: bucket.provider,
        endpoint: bucket.endpoint,
        region: bucket.region,
        bucket_name: bucket.bucket_name,
        public_base_url: bucket.public_base_url,
        access_mode: bucket.access_mode,
        visibility: bucket.visibility,
        connection_status: bucket.connection_status,
        last_checked_at: bucket.last_checked_at,
        last_error: bucket.last_error,
        is_legacy_default: bucket.is_legacy_default,
        assigned_project_count: count,
        can_manage,
        created_at: bucket.created_at,
        updated_at: bucket.updated_at,
    })
}

#[utoipa::path(
    get,
    path = "/buckets",
    responses(
        (status = 200, description = "List accessible storage buckets", body = Vec<StorageBucketResponse>),
    ),
    security(("bearer_auth" = [])),
    tag = "Storage Buckets"
)]
pub async fn list_buckets(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
) -> Result<Json<Vec<StorageBucketResponse>>, AppError> {
    let buckets = if auth_user.role == Role::Su {
        StorageBucket::find()
            .order_by_asc(storage_bucket::Column::CreatedAt)
            .all(&db)
            .await?
    } else {
        let granted_ids: Vec<Uuid> = BucketGrant::find()
            .filter(bucket_access_grant::Column::UserId.eq(auth_user.id))
            .all(&db)
            .await?
            .into_iter()
            .map(|g| g.bucket_id)
            .collect();

        let mut cond = Condition::any()
            .add(storage_bucket::Column::OwnerId.eq(auth_user.id))
            .add(storage_bucket::Column::Visibility.eq("shared"));
        if !granted_ids.is_empty() {
            cond = cond.add(storage_bucket::Column::Id.is_in(granted_ids));
        }
        if auth_user.role == Role::Admin {
            cond = cond.add(storage_bucket::Column::OwnerId.is_null());
        }

        StorageBucket::find()
            .filter(cond)
            .order_by_asc(storage_bucket::Column::CreatedAt)
            .all(&db)
            .await?
    };

    let mut resp = Vec::with_capacity(buckets.len());
    for b in buckets {
        resp.push(to_bucket_response(&db, &auth_user, b).await?);
    }
    Ok(Json(resp))
}

#[utoipa::path(
    post,
    path = "/buckets",
    request_body = CreateBucketRequest,
    responses(
        (status = 201, description = "Storage bucket registered and verified", body = StorageBucketResponse),
        (status = 400, description = "Invalid configuration or connection check failed"),
    ),
    security(("bearer_auth" = [])),
    tag = "Storage Buckets"
)]
pub async fn create_bucket(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Json(payload): Json<CreateBucketRequest>,
) -> Result<(StatusCode, Json<StorageBucketResponse>), AppError> {
    let name = payload.name.trim().to_string();
    let bucket_name = payload.bucket_name.trim().to_string();
    let region = payload.region.trim().to_string();
    let access_key_id = payload.access_key_id.trim().to_string();
    let secret_access_key = payload.secret_access_key.trim().to_string();

    if name.is_empty() || bucket_name.is_empty() || region.is_empty() {
        return Err(AppError::BadRequest(
            "name, bucket_name, and region are required".to_string(),
        ));
    }
    if access_key_id.is_empty() || secret_access_key.is_empty() {
        return Err(AppError::BadRequest(
            "access_key_id and secret_access_key are required".to_string(),
        ));
    }

    let provider = S3Provider::parse(&payload.provider).map_err(|e| AppError::BadRequest(e.to_string()))?;
    let endpoint = payload
        .endpoint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    validate_storage_endpoint(endpoint.as_deref(), provider.as_str()).await?;
    let public_base_url = validate_public_base_url(payload.public_base_url.as_deref())?;
    let access_mode = normalize_access_mode(&payload.access_mode)?;
    let visibility = match payload.visibility.as_deref() {
        Some(v) => normalize_visibility(v)?,
        None => "private".to_string(),
    };

    // Verify connection before registering
    let temp_client = S3Service::build_client(
        &access_key_id,
        &secret_access_key,
        &region,
        endpoint.as_deref(),
        provider,
    );
    let now = chrono::Utc::now().naive_utc();
    let encrypted = encrypt_credentials(&BucketCredentials {
        access_key_id,
        secret_access_key,
    })?;

    let temp_svc = S3Service {
        client: temp_client,
        bucket_id: Uuid::nil(),
        bucket_name: bucket_name.clone(),
        provider,
        endpoint: endpoint.clone(),
        region: region.clone(),
        public_base_url: public_base_url.clone(),
        access_mode: access_mode.clone(),
        updated_at: now,
        encryption_key_version: 1,
    };
    temp_svc.check_connection().await?;

    let model = storage_bucket::ActiveModel {
        id: Set(Uuid::new_v4()),
        owner_id: Set(Some(auth_user.id)),
        name: Set(name),
        provider: Set(provider.as_str().to_string()),
        endpoint: Set(endpoint),
        region: Set(region),
        bucket_name: Set(bucket_name),
        public_base_url: Set(public_base_url),
        access_mode: Set(access_mode),
        visibility: Set(visibility),
        encrypted_credentials: Set(encrypted),
        encryption_key_version: Set(1),
        connection_status: Set("connected".to_string()),
        last_checked_at: Set(Some(now)),
        last_error: Set(None),
        is_legacy_default: Set(false),
        created_at: Set(now),
        updated_at: Set(now),
    };

    let created = model.insert(&db).await?;
    let resp = to_bucket_response(&db, &auth_user, created).await?;
    Ok((StatusCode::CREATED, Json(resp)))
}

#[utoipa::path(
    put,
    path = "/buckets/{id}",
    params(("id" = Uuid, Path, description = "Bucket ID")),
    request_body = UpdateBucketRequest,
    responses(
        (status = 200, description = "Storage bucket updated", body = StorageBucketResponse),
        (status = 409, description = "Cannot redirect storage location while projects are assigned"),
    ),
    security(("bearer_auth" = [])),
    tag = "Storage Buckets"
)]
pub async fn update_bucket(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(bucket_id): Path<Uuid>,
    Json(payload): Json<UpdateBucketRequest>,
) -> Result<Json<StorageBucketResponse>, AppError> {
    let bucket = StorageBucket::find_by_id(bucket_id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("Storage bucket not found".to_string()))?;

    if !can_manage_bucket(&auth_user, &bucket) {
        return Err(AppError::Forbidden(
            "Only the bucket owner or an administrator can edit this bucket".to_string(),
        ));
    }

    let assigned_count = project::Entity::find()
        .filter(project::Column::BucketId.eq(bucket_id))
        .count(&db)
        .await?;

    // Prevent silently redirecting existing projects to different physical storage
    if assigned_count > 0 {
        if let Some(ref bn) = payload.bucket_name {
            if bn.trim() != bucket.bucket_name {
                return Err(AppError::Conflict(
                    "Cannot change bucket_name while projects are assigned; migrate projects to another bucket instead".to_string(),
                ));
            }
        }
        if let Some(ref prov) = payload.provider {
            let p = S3Provider::parse(prov).map_err(|e| AppError::BadRequest(e.to_string()))?;
            if p.as_str() != bucket.provider {
                return Err(AppError::Conflict(
                    "Cannot change provider while projects are assigned; migrate projects instead".to_string(),
                ));
            }
        }
        if let Some(ref reg) = payload.region {
            if reg.trim() != bucket.region {
                return Err(AppError::Conflict(
                    "Cannot change region while projects are assigned; migrate projects instead".to_string(),
                ));
            }
        }
        if let Some(ref ep) = payload.endpoint {
            let norm_ep = Some(ep.trim().to_string()).filter(|s| !s.is_empty());
            if norm_ep != bucket.endpoint {
                return Err(AppError::Conflict(
                    "Cannot change endpoint while projects are assigned; migrate projects instead".to_string(),
                ));
            }
        }
    }

    let new_provider = match payload.provider.as_deref() {
        Some(p) => S3Provider::parse(p).map_err(|e| AppError::BadRequest(e.to_string()))?,
        None => S3Provider::parse(&bucket.provider).map_err(|e| AppError::InternalServerError(e.to_string()))?,
    };
    let new_endpoint = match payload.endpoint.as_deref() {
        Some(s) => {
            let t = s.trim();
            if t.is_empty() { None } else { Some(t.to_string()) }
        }
        None => bucket.endpoint.clone(),
    };
    validate_storage_endpoint(new_endpoint.as_deref(), new_provider.as_str()).await?;

    let new_public_base = match payload.public_base_url.as_deref() {
        Some(s) => validate_public_base_url(Some(s))?,
        None => bucket.public_base_url.clone(),
    };

    let new_access_mode = match payload.access_mode.as_deref() {
        Some(m) => normalize_access_mode(m)?,
        None => bucket.access_mode.clone(),
    };
    let new_visibility = match payload.visibility.as_deref() {
        Some(v) => normalize_visibility(v)?,
        None => bucket.visibility.clone(),
    };

    let new_region = payload
        .region
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| bucket.region.clone());

    let new_bucket_name = payload
        .bucket_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| bucket.bucket_name.clone());

    let ak_input = payload
        .access_key_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let sk_input = payload
        .secret_access_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let creds_changed = ak_input.is_some() || sk_input.is_some();
    let new_encrypted_creds = if creds_changed {
        let (ak, sk) = match (ak_input, sk_input) {
            (Some(ak), Some(sk)) => (ak, sk),
            (ak_opt, sk_opt) => {
                let existing =
                    crate::utils::crypto::decrypt_credentials(&bucket.encrypted_credentials)?;
                (
                    ak_opt.unwrap_or(existing.access_key_id),
                    sk_opt.unwrap_or(existing.secret_access_key),
                )
            }
        };

        let test_client = S3Service::build_client(
            &ak,
            &sk,
            &new_region,
            new_endpoint.as_deref(),
            new_provider,
        );
        let now = chrono::Utc::now().naive_utc();
        let test_svc = S3Service {
            client: test_client,
            bucket_id: bucket.id,
            bucket_name: new_bucket_name.clone(),
            provider: new_provider,
            endpoint: new_endpoint.clone(),
            region: new_region.clone(),
            public_base_url: new_public_base.clone(),
            access_mode: new_access_mode.clone(),
            updated_at: now,
            encryption_key_version: bucket.encryption_key_version,
        };
        test_svc.check_connection().await?;
        encrypt_credentials(&BucketCredentials {
            access_key_id: ak,
            secret_access_key: sk,
        })?
    } else {
        bucket.encrypted_credentials.clone()
    };

    let now = chrono::Utc::now().naive_utc();
    let mut active = bucket.into_active_model();
    if let Some(ref name) = payload.name {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(AppError::BadRequest("Bucket name must not be empty".to_string()));
        }
        active.name = Set(trimmed.to_string());
    }
    active.provider = Set(new_provider.as_str().to_string());
    active.endpoint = Set(new_endpoint);
    active.region = Set(new_region);
    active.bucket_name = Set(new_bucket_name);
    active.public_base_url = Set(new_public_base);
    active.access_mode = Set(new_access_mode);
    active.visibility = Set(new_visibility);
    active.encrypted_credentials = Set(new_encrypted_creds);
    if creds_changed {
        active.connection_status = Set("connected".to_string());
        active.last_checked_at = Set(Some(now));
        active.last_error = Set(None);
    }
    active.updated_at = Set(now);

    let updated = active.update(&db).await?;
    bucket_resolver().invalidate(bucket_id).await;

    Ok(Json(to_bucket_response(&db, &auth_user, updated).await?))
}

#[utoipa::path(
    post,
    path = "/buckets/{id}/check",
    params(("id" = Uuid, Path, description = "Bucket ID")),
    responses(
        (status = 200, description = "Connection check result", body = StorageBucketResponse),
    ),
    security(("bearer_auth" = [])),
    tag = "Storage Buckets"
)]
pub async fn check_bucket_connection(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(bucket_id): Path<Uuid>,
) -> Result<Json<StorageBucketResponse>, AppError> {
    let bucket = can_user_use_bucket(&db, &auth_user, bucket_id).await?;
    bucket_resolver().invalidate(bucket_id).await;
    let svc = bucket_resolver().resolve_bucket(&db, bucket_id).await?;
    let check_res = svc.check_connection().await;

    let now = chrono::Utc::now().naive_utc();
    let mut active = bucket.into_active_model();
    active.last_checked_at = Set(Some(now));
    active.updated_at = Set(now);
    match check_res {
        Ok(()) => {
            active.connection_status = Set("connected".to_string());
            active.last_error = Set(None);
        }
        Err(e) => {
            active.connection_status = Set("error".to_string());
            active.last_error = Set(Some(e.to_string()));
        }
    }
    let updated = active.update(&db).await?;
    Ok(Json(to_bucket_response(&db, &auth_user, updated).await?))
}

#[utoipa::path(
    delete,
    path = "/buckets/{id}",
    params(("id" = Uuid, Path, description = "Bucket ID")),
    responses(
        (status = 200, description = "Bucket deleted"),
        (status = 409, description = "Bucket is still referenced by projects or migrations"),
    ),
    security(("bearer_auth" = [])),
    tag = "Storage Buckets"
)]
pub async fn delete_bucket(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(bucket_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    let bucket = StorageBucket::find_by_id(bucket_id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("Storage bucket not found".to_string()))?;

    if !can_manage_bucket(&auth_user, &bucket) {
        return Err(AppError::Forbidden(
            "Only the bucket owner or an administrator can delete this bucket".to_string(),
        ));
    }

    let proj_count = project::Entity::find()
        .filter(project::Column::BucketId.eq(bucket_id))
        .count(&db)
        .await?;
    if proj_count > 0 {
        return Err(AppError::Conflict(format!(
            "Cannot delete bucket: {} project(s) still reference it",
            proj_count
        )));
    }

    let mig_count = project_migration::Entity::find()
        .filter(
            Condition::any()
                .add(project_migration::Column::SourceBucketId.eq(bucket_id))
                .add(project_migration::Column::DestinationBucketId.eq(bucket_id)),
        )
        .count(&db)
        .await?;
    if mig_count > 0 {
        return Err(AppError::Conflict(
            "Cannot delete bucket while project migration records reference it".to_string(),
        ));
    }

    StorageBucket::delete_by_id(bucket_id).exec(&db).await?;
    bucket_resolver().invalidate(bucket_id).await;

    Ok(Json(serde_json::json!({
        "message": "Storage bucket deleted successfully"
    })))
}

#[utoipa::path(
    get,
    path = "/buckets/{id}/grants",
    params(("id" = Uuid, Path, description = "Bucket ID")),
    responses(
        (status = 200, description = "List bucket access grants", body = Vec<BucketGrantResponse>),
    ),
    security(("bearer_auth" = [])),
    tag = "Storage Buckets"
)]
pub async fn list_bucket_grants(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(bucket_id): Path<Uuid>,
) -> Result<Json<Vec<BucketGrantResponse>>, AppError> {
    let bucket = StorageBucket::find_by_id(bucket_id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("Storage bucket not found".to_string()))?;

    if !can_manage_bucket(&auth_user, &bucket) {
        return Err(AppError::Forbidden("Access denied".to_string()));
    }

    let grants = BucketGrant::find()
        .filter(bucket_access_grant::Column::BucketId.eq(bucket_id))
        .find_also_related(user::Entity)
        .all(&db)
        .await?;

    let items = grants
        .into_iter()
        .filter_map(|(g, u)| {
            u.map(|usr| BucketGrantResponse {
                id: g.id,
                bucket_id: g.bucket_id,
                user_id: g.user_id,
                username: usr.username,
                created_at: g.created_at,
            })
        })
        .collect();

    Ok(Json(items))
}

#[utoipa::path(
    post,
    path = "/buckets/{id}/grants",
    params(("id" = Uuid, Path, description = "Bucket ID")),
    request_body = BucketGrantRequest,
    responses(
        (status = 201, description = "Access grant added", body = BucketGrantResponse),
    ),
    security(("bearer_auth" = [])),
    tag = "Storage Buckets"
)]
pub async fn add_bucket_grant(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(bucket_id): Path<Uuid>,
    Json(payload): Json<BucketGrantRequest>,
) -> Result<(StatusCode, Json<BucketGrantResponse>), AppError> {
    let bucket = StorageBucket::find_by_id(bucket_id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("Storage bucket not found".to_string()))?;

    if !can_manage_bucket(&auth_user, &bucket) {
        return Err(AppError::Forbidden("Access denied".to_string()));
    }

    let target_user = if let Some(uid) = payload.user_id {
        user::Entity::find_by_id(uid).one(&db).await?
    } else if let Some(ref uname) = payload.username {
        user::Entity::find()
            .filter(user::Column::Username.eq(uname.trim()))
            .one(&db)
            .await?
    } else {
        return Err(AppError::BadRequest(
            "user_id or username is required".to_string(),
        ));
    }
    .ok_or_else(|| AppError::NotFound("Target user not found".to_string()))?;

    if let Some(existing) = BucketGrant::find()
        .filter(bucket_access_grant::Column::BucketId.eq(bucket_id))
        .filter(bucket_access_grant::Column::UserId.eq(target_user.id))
        .one(&db)
        .await?
    {
        return Ok((
            StatusCode::OK,
            Json(BucketGrantResponse {
                id: existing.id,
                bucket_id: existing.bucket_id,
                user_id: existing.user_id,
                username: target_user.username,
                created_at: existing.created_at,
            }),
        ));
    }

    let grant = bucket_access_grant::ActiveModel {
        id: Set(Uuid::new_v4()),
        bucket_id: Set(bucket_id),
        user_id: Set(target_user.id),
        created_at: Set(chrono::Utc::now().naive_utc()),
    };
    let created = grant.insert(&db).await?;

    Ok((
        StatusCode::CREATED,
        Json(BucketGrantResponse {
            id: created.id,
            bucket_id: created.bucket_id,
            user_id: created.user_id,
            username: target_user.username,
            created_at: created.created_at,
        }),
    ))
}

#[utoipa::path(
    delete,
    path = "/buckets/{id}/grants/{user_id}",
    params(
        ("id" = Uuid, Path, description = "Bucket ID"),
        ("user_id" = Uuid, Path, description = "User ID")
    ),
    responses(
        (status = 200, description = "Grant removed"),
    ),
    security(("bearer_auth" = [])),
    tag = "Storage Buckets"
)]
pub async fn remove_bucket_grant(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path((bucket_id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let bucket = StorageBucket::find_by_id(bucket_id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("Storage bucket not found".to_string()))?;

    if !can_manage_bucket(&auth_user, &bucket) {
        return Err(AppError::Forbidden("Access denied".to_string()));
    }

    BucketGrant::delete_many()
        .filter(bucket_access_grant::Column::BucketId.eq(bucket_id))
        .filter(bucket_access_grant::Column::UserId.eq(user_id))
        .exec(&db)
        .await?;

    Ok(Json(serde_json::json!({ "message": "Access grant removed" })))
}

#[utoipa::path(
    post,
    path = "/buckets/map-legacy",
    request_body = MapLegacyRequest,
    responses(
        (status = 200, description = "Legacy unassigned projects bound to selected bucket"),
    ),
    security(("bearer_auth" = [])),
    tag = "Storage Buckets"
)]
pub async fn map_legacy_projects(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Json(payload): Json<MapLegacyRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    if auth_user.role != Role::Su && auth_user.role != Role::Admin {
        return Err(AppError::Forbidden(
            "Only administrators can map legacy projects".to_string(),
        ));
    }

    let bucket = can_user_use_bucket(&db, &auth_user, payload.bucket_id).await?;
    let svc = bucket_resolver().resolve_bucket(&db, bucket.id).await?;
    svc.check_connection().await?;

    let txn = db.begin().await?;
    let unassigned = project::Entity::find()
        .filter(project::Column::BucketId.is_null())
        .all(&txn)
        .await?;

    let mut mapped_count = 0u64;
    let now = chrono::Utc::now().naive_utc();
    for p in unassigned {
        let pid = p.id;
        let mut active = p.into_active_model();
        active.bucket_id = Set(Some(bucket.id));
        active.updated_at = Set(now);
        active.update(&txn).await?;

        let has_task = storage_reconciliation_task::Entity::find()
            .filter(storage_reconciliation_task::Column::ProjectId.eq(pid))
            .one(&txn)
            .await?
            .is_some();
        if !has_task {
            let task = storage_reconciliation_task::ActiveModel {
                id: Set(Uuid::new_v4()),
                project_id: Set(pid),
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
            task.insert(&txn).await?;
        }
        mapped_count += 1;
    }

    txn.execute_unprepared("ALTER TABLE projects ALTER COLUMN bucket_id SET NOT NULL")
        .await?;
    txn.commit().await?;

    Ok(Json(serde_json::json!({
        "message": format!("Bound {} legacy project(s) to bucket '{}'", mapped_count, bucket.name),
        "mapped_projects": mapped_count,
        "bucket_id": bucket.id
    })))
}
