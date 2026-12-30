use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::entities::{file, file_variant, project, storage_bucket};
use crate::utils::{build_bucket_direct_url, build_managed_url, extract_s3_key_for_bucket};

#[derive(Serialize, utoipa::ToSchema, Clone)]
pub struct FileStorageSummary {
    pub original_bytes: i64,
    pub variants_bytes: i64,
    pub total_bytes: i64,
}

#[derive(Serialize, utoipa::ToSchema, Clone)]
pub struct FileVariantDetail {
    pub name: String,
    pub status: String, // pending, ready, failed, missing, unknown
    pub bytes: Option<i64>,
    pub mime_type: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub source: String, // preset, dynamic, legacy
    pub url: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub config: Option<Value>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct FileResponse {
    pub id: Uuid,
    pub project_id: Uuid,
    pub filename: String,
    pub mime_type: String,
    pub size: i64,
    pub status: String,
    pub original_exists: bool,
    pub original_status: String,
    pub url: Option<String>,
    #[schema(value_type = Object)]
    pub variants: Value,
    pub variant_details: Vec<FileVariantDetail>,
    pub storage: FileStorageSummary,
    pub created_at: String,
}

pub fn build_object_url(
    url_mode: &str,
    bucket: Option<&storage_bucket::Model>,
    base_origin: Option<&str>,
    file_id: Uuid,
    object_key: &str,
    variant_name: Option<&str>,
) -> Option<String> {
    if url_mode == "managed" {
        Some(build_managed_url(base_origin, file_id, variant_name))
    } else {
        bucket.map(|b| build_bucket_direct_url(b, object_key))
    }
}

pub fn present_file(
    model: file::Model,
    variants_rows: Vec<file_variant::Model>,
    proj: &project::Model,
    bucket: Option<&storage_bucket::Model>,
    base_origin: Option<&str>,
) -> FileResponse {
    let original_exists = model.original_status == "present";
    // Never return a known-deleted or missing original as a usable link
    let url = if model.original_status == "deleted" || model.original_status == "missing" {
        None
    } else {
        build_object_url(
            &proj.url_mode,
            bucket,
            base_origin,
            model.id,
            &model.s3_key,
            None,
        )
    };

    let original_bytes = if model.original_status == "present" {
        model.original_bytes.unwrap_or(model.size)
    } else {
        0
    };

    let mut variants_map = serde_json::Map::new();
    let mut variant_details = Vec::new();
    let mut variants_bytes: i64 = 0;

    if !variants_rows.is_empty() {
        for v in variants_rows {
            let v_url = if v.status == "ready" {
                build_object_url(
                    &proj.url_mode,
                    bucket,
                    base_origin,
                    model.id,
                    &v.object_key,
                    Some(&v.name),
                )
            } else {
                None
            };

            if v.status == "ready" {
                variants_bytes += v.bytes.unwrap_or(0);
                if let Some(ref u) = v_url {
                    variants_map.insert(v.name.clone(), Value::String(u.clone()));
                }
            }

            variant_details.push(FileVariantDetail {
                name: v.name,
                status: v.status,
                bytes: v.bytes,
                mime_type: v.mime_type,
                width: v.width,
                height: v.height,
                source: v.source,
                url: v_url,
                config: v.config_json,
            });
        }
    } else if let Some(legacy_obj) = model.variants_json.as_object() {
        // Fallback for pre-reconciliation legacy records
        let b_name = bucket.map(|b| b.bucket_name.as_str()).unwrap_or("");
        for (k, val) in legacy_obj {
            if let Some(s) = val.as_str() {
                let key = extract_s3_key_for_bucket(s, b_name);
                let v_url = build_object_url(
                    &proj.url_mode,
                    bucket,
                    base_origin,
                    model.id,
                    &key,
                    Some(k),
                );
                if model.status == "ready" {
                    if let Some(ref u) = v_url {
                        variants_map.insert(k.clone(), Value::String(u.clone()));
                    }
                }
                variant_details.push(FileVariantDetail {
                    name: k.clone(),
                    status: if model.status == "ready" {
                        "unknown".to_string()
                    } else {
                        "pending".to_string()
                    },
                    bytes: None,
                    mime_type: None,
                    width: None,
                    height: None,
                    source: "legacy".to_string(),
                    url: v_url,
                    config: None,
                });
            }
        }
    }

    FileResponse {
        id: model.id,
        project_id: model.project_id,
        filename: model.filename,
        mime_type: model.mime_type,
        size: model.size,
        status: model.status,
        original_exists,
        original_status: model.original_status,
        url,
        variants: Value::Object(variants_map),
        variant_details,
        storage: FileStorageSummary {
            original_bytes,
            variants_bytes,
            total_bytes: original_bytes + variants_bytes,
        },
        created_at: model.created_at.to_string(),
    }
}
