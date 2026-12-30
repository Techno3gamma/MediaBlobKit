pub mod crypto;
pub mod endpoint_validator;
pub mod image_processor;

use uuid::Uuid;
use crate::entities::storage_bucket;

pub fn sanitize_bucket_name(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
}

/// Build direct provider URL for a key given a bucket record.
pub fn build_bucket_direct_url(bucket: &storage_bucket::Model, s3_key: &str) -> String {
    let key = s3_key.trim_start_matches('/');
    if let Some(ref public_base) = bucket.public_base_url {
        return format!("{}/{}", public_base.trim_end_matches('/'), key);
    }
    if let Some(ref endpoint) = bucket.endpoint {
        let ep = endpoint.trim_end_matches('/');
        format!("{}/{}/{}", ep, bucket.bucket_name, key)
    } else {
        format!("https://{}.s3.{}.amazonaws.com/{}", bucket.bucket_name, bucket.region, key)
    }
}

/// Build managed media URL for a file or variant.
pub fn build_managed_url(base_origin: Option<&str>, file_id: Uuid, variant: Option<&str>) -> String {
    let prefix = base_origin
        .map(|b| b.trim_end_matches('/'))
        .or_else(|| crate::config::get_config().public_base_url.as_deref())
        .unwrap_or("");
    match variant {
        Some(v) => format!("{}/m/{}/{}", prefix, file_id, v),
        None => format!("{}/m/{}", prefix, file_id),
    }
}

/// Extract HTTP base origin (scheme + host) from request headers if PUBLIC_BASE_URL is unset.
pub fn request_base_origin(headers: &axum::http::HeaderMap) -> Option<String> {
    if let Some(ref configured) = crate::config::get_config().public_base_url {
        return Some(configured.clone());
    }
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(axum::http::header::HOST))
        .and_then(|h| h.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|h| h.to_str().ok())
        .map(str::trim)
        .filter(|s| *s == "http" || *s == "https")
        .unwrap_or("http");
    Some(format!("{}://{}", scheme, host))
}

pub fn extract_s3_key_for_bucket(url_or_key: &str, bucket_name: &str) -> String {
    crate::services::s3::S3Service::extract_s3_key(url_or_key, bucket_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::s3::S3Service;

    #[test]
    fn test_sanitize_bucket_name() {
        assert_eq!(sanitize_bucket_name("My Project_Name 123!"), "my-project-name-123-");
        assert_eq!(sanitize_bucket_name("clean-slug"), "clean-slug");
    }

    #[test]
    fn test_extract_s3_key() {
        let bucket = "my-bucket";
        assert_eq!(S3Service::extract_s3_key("some/s3/key.png", bucket), "some/s3/key.png");
        assert_eq!(
            S3Service::extract_s3_key("https://my-bucket.s3.us-east-1.amazonaws.com/images/thumb.webp", bucket),
            "images/thumb.webp"
        );
        assert_eq!(
            S3Service::extract_s3_key("https://minio.local/my-bucket/images/thumb.webp", bucket),
            "images/thumb.webp"
        );
    }

    #[test]
    fn test_build_managed_url() {
        let id = Uuid::nil();
        assert_eq!(
            build_managed_url(Some("http://localhost:3000"), id, None),
            "http://localhost:3000/m/00000000-0000-0000-0000-000000000000"
        );
        assert_eq!(
            build_managed_url(Some("http://localhost:3000/"), id, Some("thumb")),
            "http://localhost:3000/m/00000000-0000-0000-0000-000000000000/thumb"
        );
    }
}
