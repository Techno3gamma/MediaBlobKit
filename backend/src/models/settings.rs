use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const APP_MAX_WIDTH: u32 = 10_000;
pub const APP_MAX_HEIGHT: u32 = 10_000;
pub const APP_MAX_DECODED_PIXELS: u64 = 100_000_000;
pub const APP_MAX_VARIANTS_BATCH: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiKeyPermissions {
    pub read: bool,
    pub write: bool,
    pub delete: bool,
    pub create_variants: bool,
}

impl ApiKeyPermissions {
    pub fn legacy_default() -> Self {
        Self {
            read: true,
            write: true,
            delete: false,
            create_variants: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiKeyVariantLimits {
    pub max_width: u32,
    pub max_height: u32,
    pub max_variants_per_image: u32,
    pub max_daily_transforms: u32,
    pub allowed_formats: Vec<String>,
}

impl ApiKeyVariantLimits {
    pub fn validate(&self) -> Result<(), String> {
        if self.max_width == 0 || self.max_width > APP_MAX_WIDTH {
            return Err(format!("max_width must be between 1 and {}", APP_MAX_WIDTH));
        }
        if self.max_height == 0 || self.max_height > APP_MAX_HEIGHT {
            return Err(format!("max_height must be between 1 and {}", APP_MAX_HEIGHT));
        }
        if self.max_variants_per_image == 0 {
            return Err("max_variants_per_image must be positive".to_string());
        }
        if self.max_daily_transforms == 0 {
            return Err("max_daily_transforms must be positive".to_string());
        }
        if self.allowed_formats.is_empty() {
            return Err("allowed_formats must be a non-empty list".to_string());
        }
        for fmt in &self.allowed_formats {
            let norm = fmt.trim().to_ascii_lowercase();
            if !VALID_FORMATS.contains(&norm.as_str()) {
                return Err(format!("invalid format '{}' in allowed_formats", fmt));
            }
        }
        Ok(())
    }

    pub fn normalized(&self) -> Self {
        let mut formats: Vec<String> = self
            .allowed_formats
            .iter()
            .map(|f| {
                let low = f.trim().to_ascii_lowercase();
                if low == "jpeg" { "jpg".to_string() } else { low }
            })
            .collect();
        formats.sort();
        formats.dedup();
        Self {
            max_width: self.max_width,
            max_height: self.max_height,
            max_variants_per_image: self.max_variants_per_image,
            max_daily_transforms: self.max_daily_transforms,
            allowed_formats: formats,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectSettings {
    pub variants: Option<HashMap<String, VariantConfig>>,
    /// If true (default), keep the original uploaded image in S3 permanently.
    /// If false, delete the original from S3 after all variants are successfully processed.
    #[serde(default = "default_keep_original")]
    pub keep_original: bool,
    /// Maximum upload size in bytes. None means use server default.
    #[serde(default)]
    pub max_upload_bytes: Option<i64>,
    /// Optional project-level max width for variants.
    #[serde(default)]
    pub max_variant_width: Option<u32>,
    /// Optional project-level max height for variants.
    #[serde(default)]
    pub max_variant_height: Option<u32>,
    /// Optional project-level max custom variants per image.
    #[serde(default)]
    pub max_variants_per_image: Option<u32>,
}

fn default_keep_original() -> bool {
    true
}

impl ProjectSettings {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(max) = self.max_upload_bytes {
            if max <= 0 {
                return Err("max_upload_bytes must be positive".to_string());
            }
        }
        if let Some(w) = self.max_variant_width {
            if w == 0 || w > APP_MAX_WIDTH {
                return Err(format!("max_variant_width must be between 1 and {}", APP_MAX_WIDTH));
            }
        }
        if let Some(h) = self.max_variant_height {
            if h == 0 || h > APP_MAX_HEIGHT {
                return Err(format!("max_variant_height must be between 1 and {}", APP_MAX_HEIGHT));
            }
        }
        if let Some(m) = self.max_variants_per_image {
            if m == 0 {
                return Err("max_variants_per_image must be positive".to_string());
            }
        }
        if let Some(ref variants) = self.variants {
            for (name, config) in variants {
                validate_variant_name(name)?;
                config.validate().map_err(|e| format!("variant '{}': {}", name, e))?;
            }
        }
        Ok(())
    }
}

pub fn validate_variant_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 64 {
        return Err("variant name must be between 1 and 64 characters".to_string());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(format!(
            "variant name '{}' may only contain ASCII letters, digits, '-' and '_'",
            name
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, utoipa::ToSchema)]
pub struct VariantConfig {
    pub format: Option<String>,
    pub quality: Option<u8>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub fit: Option<String>, // cover, contain, inside, fill
}

pub const VALID_FORMATS: &[&str] = &[
    "webp", "jpg", "jpeg", "png", "avif", "gif", "tiff", "bmp", "ico", "exr",
    "hdr", "tga", "qoi", "pnm", "ff", "original",
];
const VALID_FITS: &[&str] = &["cover", "contain", "fill", "inside"];

impl VariantConfig {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(q) = self.quality {
            if !(1..=100).contains(&q) {
                return Err("quality must be between 1 and 100".to_string());
            }
        }
        if let Some(w) = self.width {
            if !(1..=APP_MAX_WIDTH).contains(&w) {
                return Err(format!("width must be between 1 and {}", APP_MAX_WIDTH));
            }
        }
        if let Some(h) = self.height {
            if !(1..=APP_MAX_HEIGHT).contains(&h) {
                return Err(format!("height must be between 1 and {}", APP_MAX_HEIGHT));
            }
        }
        if let Some(w) = self.max_width {
            if !(1..=APP_MAX_WIDTH).contains(&w) {
                return Err(format!("max_width must be between 1 and {}", APP_MAX_WIDTH));
            }
        }
        if let Some(h) = self.max_height {
            if !(1..=APP_MAX_HEIGHT).contains(&h) {
                return Err(format!("max_height must be between 1 and {}", APP_MAX_HEIGHT));
            }
        }
        if let (Some(w), Some(h)) = (self.width, self.height) {
            if (w as u64) * (h as u64) > APP_MAX_DECODED_PIXELS {
                return Err("requested pixel area exceeds application limit".to_string());
            }
        }
        if let Some(ref fmt) = self.format {
            let low = fmt.to_ascii_lowercase();
            if !VALID_FORMATS.contains(&low.as_str()) {
                return Err(format!("format must be one of: {}", VALID_FORMATS.join(", ")));
            }
        }
        if let Some(ref fit) = self.fit {
            if !VALID_FITS.contains(&fit.as_str()) {
                return Err(format!("fit must be one of: {}", VALID_FITS.join(", ")));
            }
        }
        Ok(())
    }

    /// Normalize config for canonical comparison and persistence.
    pub fn normalized(&self) -> Self {
        let format = self.format.as_ref().map(|f| {
            let low = f.trim().to_ascii_lowercase();
            if low == "jpeg" {
                "jpg".to_string()
            } else {
                low
            }
        });
        Self {
            format,
            quality: Some(self.quality.unwrap_or(80)),
            width: self.width,
            height: self.height,
            max_width: self.max_width,
            max_height: self.max_height,
            fit: Some(self.fit.clone().unwrap_or_else(|| "contain".to_string())),
        }
    }
}
