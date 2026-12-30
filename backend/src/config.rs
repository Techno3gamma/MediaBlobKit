use std::env;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum S3Provider {
    Minio,
    Oracle,
    Aws,
    Compatible,
}

impl S3Provider {
    pub fn parse(value: &str) -> Result<Self, &'static str> {
        match value.trim().to_ascii_lowercase().as_str() {
            "minio" => Ok(Self::Minio),
            "oracle" => Ok(Self::Oracle),
            "aws" => Ok(Self::Aws),
            "compatible" | "s3_compatible" | "s3-compatible" => Ok(Self::Compatible),
            _ => Err("provider must be aws, minio, oracle, or compatible"),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Minio => "minio",
            Self::Oracle => "oracle",
            Self::Aws => "aws",
            Self::Compatible => "compatible",
        }
    }
}

#[derive(Debug, Clone)]
pub struct LegacyS3Config {
    pub aws_region: String,
    pub aws_access_key_id: String,
    pub aws_secret_access_key: String,
    pub s3_bucket_name: String,
    pub s3_endpoint: Option<String>,
    pub s3_provider: S3Provider,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub database_url: String,
    pub jwt_secret: String,
    pub signing_secret: String,
    pub storage_encryption_key: Option<String>,
    pub approved_storage_endpoints: Vec<String>,
    pub public_base_url: Option<String>,
    pub legacy_s3: Option<LegacyS3Config>,
    pub worker_concurrency: usize,
    pub auto_migrate: bool,
    pub su_username: Option<String>,
    pub su_password: Option<String>,
    pub allowed_origins: Vec<String>,
}

fn non_empty_env(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

impl Config {
    pub fn from_env() -> Self {
        let host = env::var("HOST")
            .or_else(|_| env::var("APP_HOST"))
            .unwrap_or_else(|_| "0.0.0.0".to_string());
        let port = env::var("PORT")
            .or_else(|_| env::var("APP_PORT"))
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3000);
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let jwt_secret = env::var("JWT_SECRET").expect("JWT_SECRET must be set");
        let signing_secret = non_empty_env("SIGNING_SECRET")
            .unwrap_or_else(|| format!("mbk-media-signing:{}", jwt_secret));
        let storage_encryption_key =
            non_empty_env("STORAGE_ENCRYPTION_KEY").or_else(|| non_empty_env("MBK_ENCRYPTION_KEY"));

        let approved_storage_endpoints = env::var("APPROVED_STORAGE_ENDPOINTS")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let public_base_url = non_empty_env("PUBLIC_BASE_URL").map(|u| u.trim_end_matches('/').to_string());

        let legacy_s3 = match (
            non_empty_env("AWS_REGION"),
            non_empty_env("AWS_ACCESS_KEY_ID"),
            non_empty_env("AWS_SECRET_ACCESS_KEY"),
            non_empty_env("S3_BUCKET_NAME"),
        ) {
            (Some(aws_region), Some(aws_access_key_id), Some(aws_secret_access_key), Some(s3_bucket_name)) => {
                let s3_endpoint = non_empty_env("S3_ENDPOINT");
                let s3_provider = S3Provider::parse(
                    &non_empty_env("S3_PROVIDER").unwrap_or_else(|| "minio".to_string()),
                )
                .expect("Invalid S3_PROVIDER: expected minio, oracle, aws, or compatible");
                Some(LegacyS3Config {
                    aws_region,
                    aws_access_key_id,
                    aws_secret_access_key,
                    s3_bucket_name,
                    s3_endpoint,
                    s3_provider,
                })
            }
            _ => None,
        };

        let su_username = non_empty_env("SU_USERNAME");
        let su_password = non_empty_env("SU_PASSWORD");

        let allowed_origins = env::var("ALLOWED_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        Self {
            host,
            port,
            database_url,
            jwt_secret,
            signing_secret,
            storage_encryption_key,
            approved_storage_endpoints,
            public_base_url,
            legacy_s3,
            worker_concurrency: env::var("WORKER_CONCURRENCY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1),
            auto_migrate: env::var("AUTO_MIGRATE")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(true),
            su_username,
            su_password,
            allowed_origins,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::S3Provider;

    #[test]
    fn parses_storage_provider() {
        assert_eq!(S3Provider::parse("minio"), Ok(S3Provider::Minio));
        assert_eq!(S3Provider::parse("oracle"), Ok(S3Provider::Oracle));
        assert_eq!(S3Provider::parse("aws"), Ok(S3Provider::Aws));
        assert_eq!(S3Provider::parse("compatible"), Ok(S3Provider::Compatible));
        assert!(S3Provider::parse("other").is_err());
    }
}

pub static CONFIG: OnceLock<Config> = OnceLock::new();

pub fn get_config() -> &'static Config {
    CONFIG.get_or_init(Config::from_env)
}
