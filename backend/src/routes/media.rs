use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    response::Response,
};
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::Deserialize;
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use crate::entities::{file, file_variant, project, user};
use crate::error::AppError;
use crate::middleware::api_key::{authenticate_api_key, KeyPermission, require_project_permission};
use crate::middleware::auth::decode_jwt_user;
use crate::services::s3::{bucket_resolver, HeadObjectOutcome};
use crate::utils::crypto::verify_media_grant;
use crate::utils::extract_s3_key_for_bucket;

#[derive(Deserialize, Default)]
pub struct SignedQuery {
    pub exp: Option<i64>,
    pub pv: Option<i32>,
    pub sig: Option<String>,
}

fn is_active_content_mime(mime: &str) -> bool {
    let m = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(
        m.as_str(),
        "text/html"
            | "application/xhtml+xml"
            | "text/javascript"
            | "application/javascript"
            | "application/x-javascript"
            | "image/svg+xml"
            | "application/xml"
            | "text/xml"
    )
}

fn must_force_download(mime: &str) -> bool {
    let m = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(
        m.as_str(),
        "text/html"
            | "application/xhtml+xml"
            | "text/javascript"
            | "application/javascript"
            | "application/x-javascript"
            | "application/xml"
            | "text/xml"
    )
}

fn sanitize_header_filename(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

fn parse_if_none_match(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
}

async fn authorize_media_request(
    db: &DatabaseConnection,
    headers: &HeaderMap,
    proj: &project::Model,
    file_id: Uuid,
    variant: Option<&str>,
    query: &SignedQuery,
) -> Result<(), AppError> {
    match proj.access_policy.as_str() {
        "public" => Ok(()),
        "authenticated" => {
            // Check x-api-key header (never query string for managed delivery)
            if let Some(key_str) = headers.get("x-api-key").and_then(|h| h.to_str().ok()) {
                let ctx = authenticate_api_key(db, key_str.trim()).await?;
                if ctx.id != proj.id {
                    return Err(AppError::NotFound("Media not found".to_string()));
                }
                return require_project_permission(&ctx, KeyPermission::Read);
            }

            // Check Bearer JWT
            if let Some(auth_hdr) = headers.get(header::AUTHORIZATION).and_then(|h| h.to_str().ok()) {
                if let Some(token) = auth_hdr.strip_prefix("Bearer ") {
                    let user = decode_jwt_user(token.trim())?;
                    if user.role == user::Role::Su || proj.owner_id == user.id {
                        return Ok(());
                    }
                    return Err(AppError::Forbidden("Access denied".to_string()));
                }
            }

            Err(AppError::Unauthorized(
                "Authentication required to access this media".to_string(),
            ))
        }
        "signed" => {
            if let (Some(exp), Some(pv), Some(sig)) = (query.exp, query.pv, query.sig.as_deref()) {
                if pv != proj.policy_version {
                    return Err(AppError::Unauthorized(
                        "Signed URL policy version is no longer valid".to_string(),
                    ));
                }
                let now = chrono::Utc::now().timestamp();
                if now > exp {
                    return Err(AppError::Unauthorized("Signed URL has expired".to_string()));
                }
                if !verify_media_grant(file_id, variant, exp, pv, sig) {
                    return Err(AppError::Unauthorized("Invalid signed URL".to_string()));
                }
                return Ok(());
            }

            // Allow authorized dashboard JWT for authenticated dashboard preview
            if let Some(auth_hdr) = headers.get(header::AUTHORIZATION).and_then(|h| h.to_str().ok()) {
                if let Some(token) = auth_hdr.strip_prefix("Bearer ") {
                    let user = decode_jwt_user(token.trim())?;
                    if user.role == user::Role::Su || proj.owner_id == user.id {
                        return Ok(());
                    }
                    return Err(AppError::Forbidden("Access denied".to_string()));
                }
            }

            Err(AppError::Unauthorized(
                "A valid signed URL is required to access this media".to_string(),
            ))
        }
        _ => Err(AppError::Forbidden("Unsupported delivery policy".to_string())),
    }
}

pub async fn serve_original(
    method: Method,
    State(db): State<DatabaseConnection>,
    Path(file_id): Path<Uuid>,
    Query(query): Query<SignedQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    serve_media_inner(method, db, file_id, None, query, headers).await
}

pub async fn serve_variant(
    method: Method,
    State(db): State<DatabaseConnection>,
    Path((file_id, variant_name)): Path<(Uuid, String)>,
    Query(query): Query<SignedQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    serve_media_inner(method, db, file_id, Some(variant_name), query, headers).await
}

async fn serve_media_inner(
    method: Method,
    db: DatabaseConnection,
    file_id: Uuid,
    variant_name: Option<String>,
    query: SignedQuery,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if method != Method::GET && method != Method::HEAD {
        return Err(AppError::BadRequest("Method not allowed".to_string()));
    }

    let file_model = file::Entity::find_by_id(file_id)
        .one(&db)
        .await?
        .ok_or_else(|| AppError::NotFound("Media not found".to_string()))?;

    let (proj, bucket, s3) = bucket_resolver()
        .resolve_for_project(&db, file_model.project_id)
        .await?;

    if proj.deleted_at.is_some() {
        return Err(AppError::NotFound("Media not found".to_string()));
    }

    authorize_media_request(
        &db,
        &headers,
        &proj,
        file_id,
        variant_name.as_deref(),
        &query,
    )
    .await?;

    let (object_key, content_type, download_name) = if let Some(ref v_name) = variant_name {
        let variant_opt = file_variant::Entity::find()
            .filter(file_variant::Column::FileId.eq(file_id))
            .filter(file_variant::Column::Name.eq(v_name))
            .one(&db)
            .await?;

        if let Some(v) = variant_opt {
            if v.status != "ready" {
                return Err(AppError::NotFound(format!(
                    "Variant '{}' is not available (status: {})",
                    v_name, v.status
                )));
            }
            let ct = v
                .mime_type
                .unwrap_or_else(|| file_model.mime_type.clone());
            let name = format!("{}_{}", v_name, file_model.filename);
            (v.object_key, ct, name)
        } else if let Some(legacy_val) = file_model
            .variants_json
            .as_object()
            .and_then(|m| m.get(v_name))
            .and_then(|v| v.as_str())
        {
            let key = extract_s3_key_for_bucket(legacy_val, &bucket.bucket_name);
            let name = format!("{}_{}", v_name, file_model.filename);
            (key, file_model.mime_type.clone(), name)
        } else {
            return Err(AppError::NotFound(format!(
                "Variant '{}' not found",
                v_name
            )));
        }
    } else {
        if file_model.original_status == "deleted" || file_model.original_status == "missing" {
            return Err(AppError::NotFound("Original media is unavailable".to_string()));
        }
        (
            file_model.s3_key.clone(),
            file_model.mime_type.clone(),
            file_model.filename.clone(),
        )
    };

    let range_hdr = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let if_none_match = parse_if_none_match(&headers);

    if method == Method::HEAD && range_hdr.is_none() {
        match s3.head_object(&object_key).await {
            HeadObjectOutcome::Found(info) => {
                let etag = info
                    .e_tag
                    .unwrap_or_else(|| format!("\"{}-{}\"", file_id, info.content_length));
                if let Some(inm) = if_none_match {
                    if inm == etag || inm == "*" {
                        let mut resp = Response::new(Body::empty());
                        *resp.status_mut() = StatusCode::NOT_MODIFIED;
                        apply_media_headers(
                            resp.headers_mut(),
                            &proj.access_policy,
                            &content_type,
                            &download_name,
                            &etag,
                            None,
                            None,
                        );
                        return Ok(resp);
                    }
                }
                let mut resp = Response::new(Body::empty());
                *resp.status_mut() = StatusCode::OK;
                apply_media_headers(
                    resp.headers_mut(),
                    &proj.access_policy,
                    &content_type,
                    &download_name,
                    &etag,
                    Some(info.content_length),
                    None,
                );
                return Ok(resp);
            }
            HeadObjectOutcome::Missing => {
                return Err(AppError::NotFound("Object not found in storage".to_string()));
            }
            HeadObjectOutcome::Unresolved(err) => {
                return Err(AppError::InternalServerError(err));
            }
        }
    }

    let output = match s3.get_object_stream(&object_key, range_hdr).await {
        Ok(o) => o,
        Err(AppError::NotFound(m)) => return Err(AppError::NotFound(m)),
        Err(e) => {
            if range_hdr.is_some() {
                // Could be 416 range error from S3
                return Err(e);
            }
            return Err(e);
        }
    };

    let etag = output
        .e_tag()
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("\"{}\"", file_id));

    if range_hdr.is_none() {
        if let Some(inm) = if_none_match {
            if inm == etag || inm == "*" {
                let mut resp = Response::new(Body::empty());
                *resp.status_mut() = StatusCode::NOT_MODIFIED;
                apply_media_headers(
                    resp.headers_mut(),
                    &proj.access_policy,
                    &content_type,
                    &download_name,
                    &etag,
                    None,
                    None,
                );
                return Ok(resp);
            }
        }
    }

    let content_length = output.content_length();
    let content_range = output.content_range().map(|s| s.to_string());
    let final_ct = output
        .content_type()
        .map(|s| s.to_string())
        .unwrap_or(content_type);

    let status = if content_range.is_some() {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };

    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        let stream = ReaderStream::new(output.body.into_async_read());
        Body::from_stream(stream)
    };

    let mut resp = Response::new(body);
    *resp.status_mut() = status;
    apply_media_headers(
        resp.headers_mut(),
        &proj.access_policy,
        &final_ct,
        &download_name,
        &etag,
        content_length,
        content_range.as_deref(),
    );

    Ok(resp)
}

fn apply_media_headers(
    headers: &mut HeaderMap,
    access_policy: &str,
    content_type: &str,
    filename: &str,
    etag: &str,
    content_length: Option<i64>,
    content_range: Option<&str>,
) {
    if let Ok(v) = HeaderValue::from_str(content_type) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    if let Some(len) = content_length {
        if let Ok(v) = HeaderValue::from_str(&len.to_string()) {
            headers.insert(header::CONTENT_LENGTH, v);
        }
    }
    if let Some(cr) = content_range {
        if let Ok(v) = HeaderValue::from_str(cr) {
            headers.insert(header::CONTENT_RANGE, v);
        }
    }
    if let Ok(v) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, v);
    }

    headers.insert(
        header::ACCEPT_RANGES,
        HeaderValue::from_static("bytes"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );

    let safe_name = sanitize_header_filename(filename);
    if is_active_content_mime(content_type) {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; sandbox"),
        );
        if must_force_download(content_type) {
            if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{}\"", safe_name)) {
                headers.insert(header::CONTENT_DISPOSITION, v);
            }
        } else if let Ok(v) = HeaderValue::from_str(&format!("inline; filename=\"{}\"", safe_name)) {
            headers.insert(header::CONTENT_DISPOSITION, v);
        }
    } else if let Ok(v) = HeaderValue::from_str(&format!("inline; filename=\"{}\"", safe_name)) {
        headers.insert(header::CONTENT_DISPOSITION, v);
    }

    if access_policy == "public" {
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=3600"),
        );
    } else {
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
        headers.insert(
            header::VARY,
            HeaderValue::from_static("Authorization, x-api-key"),
        );
    }
}
