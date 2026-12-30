use axum::{
    extract::{rejection::JsonRejection, Path, Query, State},
    http::StatusCode,
    response::Json,
};
use base64::{engine::general_purpose, Engine as _};
use rand::{thread_rng, RngCore};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, IntoActiveModel,
    PaginatorTrait, QueryFilter, QueryOrder, Set,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::entities::{
    api_key::{self, Entity as ApiKey},
    project,
    user::Role,
};
use crate::error::AppError;
use crate::middleware::auth::AuthUser;
use crate::models::settings::{ApiKeyPermissions, ApiKeyVariantLimits};
use crate::pagination::{PaginatedResponse, Pagination};

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateApiKeyRequest {
    pub name: String,
    pub expires_at: Option<chrono::NaiveDateTime>,
    pub permissions: ApiKeyPermissions,
    pub variant_limits: Option<ApiKeyVariantLimits>,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateApiKeyRequest {
    pub is_active: Option<bool>,
    pub permissions: Option<ApiKeyPermissions>,
    pub variant_limits: Option<ApiKeyVariantLimits>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ApiKeyResponse {
    #[schema(value_type = String)]
    pub id: Uuid,
    #[schema(value_type = String)]
    pub project_id: Uuid,
    pub name: String,
    pub permissions: ApiKeyPermissions,
    pub variant_limits: Option<ApiKeyVariantLimits>,
    pub created_at: chrono::NaiveDateTime,
    pub expires_at: Option<chrono::NaiveDateTime>,
    pub is_active: bool,
    // Only returned on creation
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl From<api_key::Model> for ApiKeyResponse {
    fn from(model: api_key::Model) -> Self {
        let permissions = ApiKeyPermissions {
            read: model.perm_read,
            write: model.perm_write,
            delete: model.perm_delete,
            create_variants: model.perm_create_variants,
        };
        let variant_limits = model
            .variant_limits
            .as_ref()
            .and_then(|v| serde_json::from_value::<ApiKeyVariantLimits>(v.clone()).ok());

        ApiKeyResponse {
            id: model.id,
            project_id: model.project_id,
            name: model.name,
            permissions,
            variant_limits,
            created_at: model.created_at,
            expires_at: model.expires_at,
            is_active: model.is_active,
            key: None,
        }
    }
}

async fn find_owned_project(
    db: &DatabaseConnection,
    auth_user: &AuthUser,
    project_id: Uuid,
) -> Result<project::Model, AppError> {
    let mut query = project::Entity::find_by_id(project_id).filter(project::Column::DeletedAt.is_null());
    if auth_user.role != Role::Su {
        query = query.filter(project::Column::OwnerId.eq(auth_user.id));
    }
    query
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("Project not found".to_string()))
}

#[utoipa::path(
    post,
    path = "/projects/{id}/keys",
    params(
        ("id" = String, Path, description = "Project ID")
    ),
    request_body = CreateApiKeyRequest,
    responses(
        (status = 201, description = "API Key created successfully", body = ApiKeyResponse),
        (status = 400, description = "Invalid request payload"),
        (status = 404, description = "Project not found"),
        (status = 500, description = "Internal server error")
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "Project API Keys"
)]
pub async fn create_api_key(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
    payload: Result<Json<CreateApiKeyRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<ApiKeyResponse>), AppError> {
    let Json(payload) = payload.map_err(|e| AppError::BadRequest(e.body_text()))?;

    let name = payload.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::BadRequest("API key name must not be empty".to_string()));
    }

    let stored_limits = if payload.permissions.create_variants {
        if let Some(ref limits) = payload.variant_limits {
            limits.validate().map_err(AppError::BadRequest)?;
            Some(
                serde_json::to_value(limits.normalized())
                    .map_err(|e| AppError::InternalServerError(e.to_string()))?,
            )
        } else {
            None
        }
    } else {
        if payload.variant_limits.is_some() {
            return Err(AppError::BadRequest(
                "variant_limits cannot be set when create_variants permission is false"
                    .to_string(),
            ));
        }
        None
    };

    let p = find_owned_project(&db, &auth_user, project_id).await?;

    // Generate API Key
    let mut key_bytes = [0u8; 32];
    thread_rng().fill_bytes(&mut key_bytes);
    let raw_key = format!(
        "mbk_{}",
        general_purpose::URL_SAFE_NO_PAD.encode(key_bytes)
    );

    // Hash API Key
    let mut hasher = Sha256::new();
    hasher.update(raw_key.as_bytes());
    let key_hash = format!("{:x}", hasher.finalize());

    let api_key = api_key::ActiveModel {
        id: Set(Uuid::new_v4()),
        project_id: Set(p.id),
        name: Set(name),
        key_hash: Set(key_hash),
        perm_read: Set(payload.permissions.read),
        perm_write: Set(payload.permissions.write),
        perm_delete: Set(payload.permissions.delete),
        perm_create_variants: Set(payload.permissions.create_variants),
        variant_limits: Set(stored_limits),
        daily_transforms_used: Set(0),
        daily_transforms_date: Set(None),
        created_at: Set(chrono::Utc::now().naive_utc()),
        expires_at: Set(payload.expires_at),
        is_active: Set(true),
    };

    let created_key = api_key.insert(&db).await?;

    let mut response = ApiKeyResponse::from(created_key);
    response.key = Some(raw_key);
    tracing::info!(project_id = %project_id, user = %auth_user.username, "Created API key");
    Ok((StatusCode::CREATED, Json(response)))
}

#[utoipa::path(
    get,
    path = "/projects/{id}/keys",
    params(
        ("id" = String, Path, description = "Project ID"),
        ("page" = Option<u64>, Query, description = "Page number"),
        ("limit" = Option<u64>, Query, description = "Items per page")
    ),
    responses(
        (status = 200, description = "List of API Keys", body = PaginatedResponse<ApiKeyResponse>),
        (status = 404, description = "Project not found"),
        (status = 500, description = "Internal server error")
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "Project API Keys"
)]
pub async fn list_api_keys(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path(project_id): Path<Uuid>,
    Query(pagination): Query<Pagination>,
) -> Result<Json<PaginatedResponse<ApiKeyResponse>>, AppError> {
    let _p = find_owned_project(&db, &auth_user, project_id).await?;

    let page = pagination.page.unwrap_or(1).max(1);
    let limit = pagination.limit.unwrap_or(10).max(1);

    let paginator = ApiKey::find()
        .filter(api_key::Column::ProjectId.eq(project_id))
        .order_by_desc(api_key::Column::CreatedAt)
        .paginate(&db, limit);

    let total_items = paginator.num_items().await.map_err(AppError::DatabaseError)?;
    let api_keys = paginator
        .fetch_page(page - 1)
        .await
        .map_err(AppError::DatabaseError)?;

    let responses: Vec<ApiKeyResponse> = api_keys.into_iter().map(ApiKeyResponse::from).collect();

    Ok(Json(PaginatedResponse::new(
        responses,
        total_items,
        page,
        limit,
    )))
}

#[utoipa::path(
    patch,
    path = "/projects/{id}/keys/{key_id}",
    params(
        ("id" = String, Path, description = "Project ID"),
        ("key_id" = String, Path, description = "API Key ID")
    ),
    request_body = UpdateApiKeyRequest,
    responses(
        (status = 200, description = "API Key updated successfully", body = ApiKeyResponse),
        (status = 400, description = "Invalid request payload"),
        (status = 404, description = "Project or API Key not found"),
        (status = 500, description = "Internal server error")
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "Project API Keys"
)]
pub async fn update_api_key(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path((project_id, key_id)): Path<(Uuid, Uuid)>,
    payload: Result<Json<UpdateApiKeyRequest>, JsonRejection>,
) -> Result<Json<ApiKeyResponse>, AppError> {
    let Json(payload) = payload.map_err(|e| AppError::BadRequest(e.body_text()))?;

    if payload.is_active.is_none()
        && payload.permissions.is_none()
        && payload.variant_limits.is_none()
    {
        return Err(AppError::BadRequest(
            "At least one of is_active, permissions, or variant_limits must be provided"
                .to_string(),
        ));
    }

    let p = find_owned_project(&db, &auth_user, project_id).await?;
    let k = api_key::Entity::find_by_id(key_id)
        .filter(api_key::Column::ProjectId.eq(p.id))
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("API Key not found".to_string()))?;

    let effective_create_variants = payload
        .permissions
        .as_ref()
        .map(|perms| perms.create_variants)
        .unwrap_or(k.perm_create_variants);

    let mut active_key = k.into_active_model();

    if let Some(is_active) = payload.is_active {
        active_key.is_active = Set(is_active);
    }

    if let Some(ref perms) = payload.permissions {
        active_key.perm_read = Set(perms.read);
        active_key.perm_write = Set(perms.write);
        active_key.perm_delete = Set(perms.delete);
        active_key.perm_create_variants = Set(perms.create_variants);
        if !perms.create_variants {
            // Clear variant limits when create_variants permission is revoked
            active_key.variant_limits = Set(None);
        }
    }

    if let Some(ref limits) = payload.variant_limits {
        if !effective_create_variants {
            return Err(AppError::BadRequest(
                "variant_limits cannot be set when create_variants permission is false"
                    .to_string(),
            ));
        }
        limits.validate().map_err(AppError::BadRequest)?;
        let val = serde_json::to_value(limits.normalized())
            .map_err(|e| AppError::InternalServerError(e.to_string()))?;
        active_key.variant_limits = Set(Some(val));
    }

    let updated = active_key.update(&db).await?;
    Ok(Json(ApiKeyResponse::from(updated)))
}

#[utoipa::path(
    delete,
    path = "/projects/{id}/keys/{key_id}",
    params(
        ("id" = String, Path, description = "Project ID"),
        ("key_id" = String, Path, description = "API Key ID")
    ),
    responses(
        (status = 200, description = "API Key deleted successfully"),
        (status = 404, description = "Project or API Key not found"),
        (status = 500, description = "Internal server error")
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "Project API Keys"
)]
pub async fn delete_api_key(
    State(db): State<DatabaseConnection>,
    auth_user: axum::Extension<AuthUser>,
    Path((project_id, key_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let p = find_owned_project(&db, &auth_user, project_id).await?;
    let k = api_key::Entity::find_by_id(key_id)
        .filter(api_key::Column::ProjectId.eq(p.id))
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("API Key not found".to_string()))?;

    api_key::Entity::delete(k.into_active_model())
        .exec(&db)
        .await?;

    Ok(Json(serde_json::json!({
        "message": "API Key deleted successfully"
    })))
}
