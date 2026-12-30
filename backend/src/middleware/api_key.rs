use axum::{
    extract::Request,
    http::{header, HeaderMap},
    middleware::Next,
    response::Response,
};
use jsonwebtoken::{decode, DecodingKey, Validation};
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::config::get_config;
use crate::entities::api_key::{self, Entity as ApiKey};
use crate::entities::project::{self, Entity as Project};
use crate::entities::user;
use crate::error::AppError;
use crate::middleware::auth::{AuthSession, AuthUser};
use crate::models::settings::{ApiKeyPermissions, ApiKeyVariantLimits, ProjectSettings};

#[derive(Clone, Debug)]
pub struct ApiKeyAuth {
    pub key_id: Uuid,
    pub permissions: ApiKeyPermissions,
    pub variant_limits: Option<ApiKeyVariantLimits>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ProjectContext {
    pub id: Uuid,
    pub name: String,
    pub bucket_id: Option<Uuid>,
    pub url_mode: String,
    pub access_policy: String,
    pub policy_version: i32,
    pub settings: ProjectSettings,
    pub api_key: Option<ApiKeyAuth>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPermission {
    Read,
    Write,
    Delete,
    CreateVariants,
}

impl KeyPermission {
    fn label(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Delete => "delete",
            Self::CreateVariants => "create_variants",
        }
    }
}

pub fn has_permission(ctx: &ProjectContext, perm: KeyPermission) -> bool {
    match &ctx.api_key {
        None => true, // Dashboard session authorized via ownership/role
        Some(key) => match perm {
            KeyPermission::Read => key.permissions.read,
            KeyPermission::Write => key.permissions.write,
            KeyPermission::Delete => key.permissions.delete,
            KeyPermission::CreateVariants => key.permissions.create_variants,
        },
    }
}

pub fn require_project_permission(ctx: &ProjectContext, perm: KeyPermission) -> Result<(), AppError> {
    if has_permission(ctx, perm) {
        Ok(())
    } else {
        Err(AppError::Forbidden(format!(
            "API key lacks required '{}' permission",
            perm.label()
        )))
    }
}

pub fn require_session_permission(auth: &AuthSession, perm: KeyPermission) -> Result<(), AppError> {
    match auth {
        AuthSession::User(_) => Ok(()),
        AuthSession::ApiKey(ctx) => require_project_permission(ctx, perm),
    }
}

/// Restrict every resource to the key's project (404 for out-of-project resources),
/// preserve dashboard ownership/role checks, then authorize the specific operation (403 if denied).
pub async fn authorize_project_resource(
    db: &DatabaseConnection,
    auth: &AuthSession,
    resource_project_id: Uuid,
    perm: KeyPermission,
) -> Result<(), AppError> {
    match auth {
        AuthSession::ApiKey(ctx) => {
            if resource_project_id != ctx.id {
                return Err(AppError::NotFound("Resource not found".to_string()));
            }
            require_project_permission(ctx, perm)
        }
        AuthSession::User(user) => {
            let proj = Project::find_by_id(resource_project_id)
                .filter(project::Column::DeletedAt.is_null())
                .one(db)
                .await
                .map_err(AppError::DatabaseError)?
                .ok_or_else(|| AppError::NotFound("Project not found".to_string()))?;

            if user.role != user::Role::Su && proj.owner_id != user.id {
                return Err(AppError::Forbidden("Access denied to this project".to_string()));
            }
            Ok(())
        }
    }
}

pub fn extract_api_key_credential(headers: &HeaderMap, uri: &axum::http::Uri) -> Option<String> {
    if let Some(header_val) = headers.get("x-api-key").and_then(|h| h.to_str().ok()) {
        let trimmed = header_val.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(query_str) = uri.query() {
        return query_str.split('&').find_map(|pair| {
            let mut parts = pair.splitn(2, '=');
            let key = parts.next()?;
            let value = parts.next()?;
            if (key == "api_key" || key == "key") && !value.is_empty() {
                Some(value.to_string())
            } else {
                None
            }
        });
    }
    None
}

pub fn extract_jwt_credential(headers: &HeaderMap, uri: &axum::http::Uri) -> Option<String> {
    if let Some(auth) = headers.get(header::AUTHORIZATION).and_then(|h| h.to_str().ok()) {
        if let Some(stripped) = auth.strip_prefix("Bearer ") {
            let trimmed = stripped.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    if let Some(query_str) = uri.query() {
        return query_str.split('&').find_map(|pair| {
            let mut parts = pair.splitn(2, '=');
            let key = parts.next()?;
            let value = parts.next()?;
            if key == "token" && !value.is_empty() {
                Some(value.to_string())
            } else {
                None
            }
        });
    }
    None
}

pub fn project_context_from_model(
    project: project::Model,
    api_key: Option<ApiKeyAuth>,
) -> ProjectContext {
    let settings: ProjectSettings = serde_json::from_value(project.settings.clone())
        .unwrap_or_default();
    ProjectContext {
        id: project.id,
        name: project.name,
        bucket_id: project.bucket_id,
        url_mode: project.url_mode,
        access_policy: project.access_policy,
        policy_version: project.policy_version,
        settings,
        api_key,
    }
}

pub async fn authenticate_api_key(
    db: &DatabaseConnection,
    key_str: &str,
) -> Result<ProjectContext, AppError> {
    let mut hasher = Sha256::new();
    hasher.update(key_str.as_bytes());
    let key_hash = format!("{:x}", hasher.finalize());

    let result = ApiKey::find()
        .filter(api_key::Column::KeyHash.eq(&key_hash))
        .find_also_related(Project)
        .one(db)
        .await
        .map_err(AppError::DatabaseError)?;

    let Some((key_model, project_opt)) = result else {
        return Err(AppError::Unauthorized("Invalid API Key".to_string()));
    };

    let Some(project) = project_opt else {
        return Err(AppError::InternalServerError("Orphaned API Key".to_string()));
    };

    if project.deleted_at.is_some() {
        return Err(AppError::Forbidden("Project has been deleted".to_string()));
    }

    if !key_model.is_active {
        return Err(AppError::Unauthorized("API Key is inactive".to_string()));
    }

    if let Some(expires_at) = key_model.expires_at {
        if expires_at < chrono::Utc::now().naive_utc() {
            return Err(AppError::Unauthorized("API Key has expired".to_string()));
        }
    }

    let permissions = ApiKeyPermissions {
        read: key_model.perm_read,
        write: key_model.perm_write,
        delete: key_model.perm_delete,
        create_variants: key_model.perm_create_variants,
    };

    let variant_limits: Option<ApiKeyVariantLimits> = key_model
        .variant_limits
        .as_ref()
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    Ok(project_context_from_model(
        project,
        Some(ApiKeyAuth {
            key_id: key_model.id,
            permissions,
            variant_limits,
        }),
    ))
}

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: String,
    exp: usize,
    role: user::Role,
    user_id: Uuid,
}

pub async fn api_key_auth(
    axum::extract::State(db): axum::extract::State<DatabaseConnection>,
    headers: HeaderMap,
    mut request: Request,
    next: Next,
) -> Result<Response, AppError> {
    // 1. Check for API Key
    if let Some(key_str) = extract_api_key_credential(&headers, request.uri()) {
        let ctx = authenticate_api_key(&db, &key_str).await?;
        request.extensions_mut().insert(ctx.clone());
        request.extensions_mut().insert(AuthSession::ApiKey(ctx));
        return Ok(next.run(request).await);
    }

    // 2. Check for Web Dashboard User Session
    if let Some(token) = extract_jwt_credential(&headers, request.uri()) {
        let token_data = decode::<Claims>(
            &token,
            &DecodingKey::from_secret(get_config().jwt_secret.as_ref()),
            &Validation::default(),
        )
        .map_err(|_| AppError::Unauthorized("Invalid or expired session token".to_string()))?;

        let user_id = token_data.claims.user_id;
        let user_role = token_data.claims.role.clone();
        let auth_user = AuthUser {
            id: user_id,
            username: token_data.claims.sub,
            role: user_role.clone(),
        };

        let query_str = request.uri().query().unwrap_or("");
        let target_project_id = headers
            .get("x-project-id")
            .and_then(|h| h.to_str().ok())
            .and_then(|s| Uuid::parse_str(s).ok())
            .or_else(|| {
                query_str.split('&').find_map(|pair| {
                    let mut parts = pair.split('=');
                    if parts.next() == Some("project_id") {
                        parts.next().and_then(|v| Uuid::parse_str(v).ok())
                    } else {
                        None
                    }
                })
            });

        let found_project = if let Some(proj_id) = target_project_id {
            let mut query = Project::find_by_id(proj_id).filter(project::Column::DeletedAt.is_null());
            if user_role != user::Role::Su {
                query = query.filter(project::Column::OwnerId.eq(user_id));
            }
            query.one(&db).await.map_err(AppError::DatabaseError)?
        } else {
            let mut query = Project::find().filter(project::Column::DeletedAt.is_null());
            if user_role != user::Role::Su {
                query = query.filter(project::Column::OwnerId.eq(user_id));
            }
            query.one(&db).await.map_err(AppError::DatabaseError)?
        };

        if let Some(project) = found_project {
            let ctx = project_context_from_model(project, None);
            request.extensions_mut().insert(ctx);
            request.extensions_mut().insert(auth_user.clone());
            request.extensions_mut().insert(AuthSession::User(auth_user));
            return Ok(next.run(request).await);
        } else {
            return Err(AppError::NotFound(
                "Project not found or access denied".to_string(),
            ));
        }
    }

    Err(AppError::Unauthorized(
        "Missing x-api-key header or valid session authorization".to_string(),
    ))
}
