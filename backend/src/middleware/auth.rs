use axum::{
    extract::Request,
    http::{header, StatusCode},
    middleware::Next,
    response::Response,
};
use jsonwebtoken::{decode, DecodingKey, Validation};
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::get_config;
use crate::entities::user;
use crate::error::AppError;
use crate::middleware::api_key::{
    authenticate_api_key, extract_api_key_credential, extract_jwt_credential, ProjectContext,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthUser {
    pub id: Uuid,
    pub username: String,
    pub role: user::Role,
}

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: String,
    exp: usize,
    role: user::Role,
    user_id: Uuid,
}

#[derive(Debug, Clone)]
pub enum AuthSession {
    User(AuthUser),
    ApiKey(ProjectContext),
}

pub fn decode_jwt_user(token: &str) -> Result<AuthUser, AppError> {
    let token_data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(get_config().jwt_secret.as_ref()),
        &Validation::default(),
    )
    .map_err(|_| AppError::Unauthorized("Invalid or expired session token".to_string()))?;

    Ok(AuthUser {
        id: token_data.claims.user_id,
        username: token_data.claims.sub,
        role: token_data.claims.role,
    })
}

pub async fn dual_auth_middleware(
    axum::extract::State(db): axum::extract::State<DatabaseConnection>,
    headers: axum::http::HeaderMap,
    mut req: Request,
    next: Next,
) -> Result<Response, AppError> {
    if let Some(key_str) = extract_api_key_credential(&headers, req.uri()) {
        let project_ctx = authenticate_api_key(&db, &key_str).await?;
        req.extensions_mut().insert(project_ctx.clone());
        req.extensions_mut().insert(AuthSession::ApiKey(project_ctx));
        return Ok(next.run(req).await);
    }

    if let Some(token) = extract_jwt_credential(&headers, req.uri()) {
        let auth_user = decode_jwt_user(&token)?;
        req.extensions_mut().insert(auth_user.clone());
        req.extensions_mut().insert(AuthSession::User(auth_user));
        return Ok(next.run(req).await);
    }

    Err(AppError::Unauthorized(
        "Missing x-api-key header or valid session authorization".to_string(),
    ))
}

pub async fn auth_middleware(
    mut req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let token = if let Some(auth_header) = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
    {
        if !auth_header.starts_with("Bearer ") {
            return Err(StatusCode::UNAUTHORIZED);
        }
        auth_header[7..].trim().to_string()
    } else if let Some(query_str) = req.uri().query() {
        let token_param = query_str.split('&').find_map(|pair| {
            let mut parts = pair.splitn(2, '=');
            let key = parts.next()?;
            let value = parts.next()?;
            if key == "token" {
                Some(value.to_string())
            } else {
                None
            }
        });
        token_param.ok_or(StatusCode::UNAUTHORIZED)?
    } else {
        return Err(StatusCode::UNAUTHORIZED);
    };

    let auth_user = decode_jwt_user(&token).map_err(|_| StatusCode::UNAUTHORIZED)?;
    req.extensions_mut().insert(auth_user);

    Ok(next.run(req).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jsonwebtoken::{encode, EncodingKey, Header};

    #[test]
    fn test_jwt_claims_encode_decode() {
        let user_id = Uuid::new_v4();
        let claims = Claims {
            sub: "testuser".to_string(),
            exp: (chrono::Utc::now() + chrono::Duration::hours(1)).timestamp() as usize,
            role: user::Role::User,
            user_id,
        };

        let secret = "testsecret1234567890";
        let token = encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(secret.as_bytes()),
        )
        .expect("Failed to encode JWT");

        let decoded = decode::<Claims>(
            &token,
            &DecodingKey::from_secret(secret.as_bytes()),
            &Validation::default(),
        )
        .expect("Failed to decode JWT");

        assert_eq!(decoded.claims.sub, "testuser");
        assert_eq!(decoded.claims.user_id, user_id);
    }
}
