use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose, Engine as _};
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::config::get_config;
use crate::error::AppError;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BucketCredentials {
    pub access_key_id: String,
    pub secret_access_key: String,
}

fn derive_encryption_key(raw_secret: &str) -> [u8; 32] {
    let trimmed = raw_secret.trim();
    if trimmed.len() == 64 {
        if let Ok(decoded) = hex::decode(trimmed) {
            if decoded.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&decoded);
                return key;
            }
        }
    }
    if let Ok(decoded) = general_purpose::STANDARD.decode(trimmed) {
        if decoded.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&decoded);
            return key;
        }
    }
    let mut hasher = Sha256::new();
    hasher.update(b"mbk:storage-encryption-v1:");
    hasher.update(trimmed.as_bytes());
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn get_configured_secret() -> Result<&'static str, AppError> {
    get_config()
        .storage_encryption_key
        .as_deref()
        .ok_or_else(|| {
            AppError::InternalServerError(
                "STORAGE_ENCRYPTION_KEY environment variable is required for bucket credentials"
                    .to_string(),
            )
        })
}

fn cipher_from_secret(secret: &str) -> Result<Aes256Gcm, AppError> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return Err(AppError::BadRequest(
            "Encryption key must not be empty".to_string(),
        ));
    }
    let key_bytes = derive_encryption_key(trimmed);
    Aes256Gcm::new_from_slice(&key_bytes)
        .map_err(|e| AppError::InternalServerError(format!("Failed to initialize cipher: {}", e)))
}

/// Encrypt bucket credentials using an explicit secret string.
pub fn encrypt_credentials_with_secret(
    creds: &BucketCredentials,
    secret: &str,
) -> Result<String, AppError> {
    let cipher = cipher_from_secret(secret)?;
    let plaintext = serde_json::to_vec(creds)
        .map_err(|e| AppError::InternalServerError(format!("Serialization error: {}", e)))?;
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_ref())
        .map_err(|e| AppError::InternalServerError(format!("Encryption failed: {}", e)))?;

    let mut payload = Vec::with_capacity(12 + ciphertext.len());
    payload.extend_from_slice(&nonce_bytes);
    payload.extend_from_slice(&ciphertext);
    Ok(format!("v1:{}", general_purpose::STANDARD.encode(payload)))
}

/// Decrypt bucket credentials using an explicit secret string.
pub fn decrypt_credentials_with_secret(
    encrypted: &str,
    secret: &str,
) -> Result<BucketCredentials, AppError> {
    let cipher = cipher_from_secret(secret)?;
    let encoded = encrypted.strip_prefix("v1:").ok_or_else(|| {
        AppError::InternalServerError("Unsupported credential encryption version".to_string())
    })?;
    let payload = general_purpose::STANDARD.decode(encoded).map_err(|_| {
        AppError::InternalServerError("Corrupted encrypted credentials".to_string())
    })?;
    if payload.len() < 13 {
        return Err(AppError::InternalServerError(
            "Invalid encrypted credential payload".to_string(),
        ));
    }
    let (nonce_bytes, ciphertext) = payload.split_at(12);
    let nonce = Nonce::from_slice(nonce_bytes);
    let plaintext = cipher.decrypt(nonce, ciphertext).map_err(|_| {
        AppError::InternalServerError(
            "Failed to decrypt storage credentials (check STORAGE_ENCRYPTION_KEY)".to_string(),
        )
    })?;
    serde_json::from_slice(&plaintext).map_err(|_| {
        AppError::InternalServerError("Invalid decrypted credential structure".to_string())
    })
}

pub fn encrypt_credentials(creds: &BucketCredentials) -> Result<String, AppError> {
    encrypt_credentials_with_secret(creds, get_configured_secret()?)
}

pub fn decrypt_credentials(encrypted: &str) -> Result<BucketCredentials, AppError> {
    decrypt_credentials_with_secret(encrypted, get_configured_secret()?)
}

fn signing_payload(file_id: Uuid, variant: Option<&str>, expires_at: i64, policy_version: i32) -> String {
    format!(
        "{}:{}:{}:{}",
        file_id,
        variant.unwrap_or(""),
        expires_at,
        policy_version
    )
}

pub fn sign_media_grant(
    file_id: Uuid,
    variant: Option<&str>,
    expires_at: i64,
    policy_version: i32,
) -> Result<String, AppError> {
    let secret = get_config().signing_secret.as_bytes();
    let mut mac = <HmacSha256 as Mac>::new_from_slice(secret)
        .map_err(|e| AppError::InternalServerError(format!("HMAC init failed: {}", e)))?;
    mac.update(signing_payload(file_id, variant, expires_at, policy_version).as_bytes());
    let result = mac.finalize().into_bytes();
    Ok(general_purpose::URL_SAFE_NO_PAD.encode(result))
}

pub fn verify_media_grant(
    file_id: Uuid,
    variant: Option<&str>,
    expires_at: i64,
    policy_version: i32,
    sig: &str,
) -> bool {
    let Ok(sig_bytes) = general_purpose::URL_SAFE_NO_PAD.decode(sig) else {
        return false;
    };
    let secret = get_config().signing_secret.as_bytes();
    let Ok(mut mac) = <HmacSha256 as Mac>::new_from_slice(secret) else {
        return false;
    };
    mac.update(signing_payload(file_id, variant, expires_at, policy_version).as_bytes());
    mac.verify_slice(&sig_bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_key_derivation_is_deterministic() {
        let k1 = derive_encryption_key("my-secret");
        let k2 = derive_encryption_key("my-secret");
        assert_eq!(k1, k2);
        let hex_key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let k3 = derive_encryption_key(hex_key);
        assert_eq!(k3[0], 0x01);
        assert_eq!(k3[31], 0xef);
    }

    #[test]
    fn credential_rotation_round_trip() {
        let old_secret = "3fcf7f70a65a17d453880c28ccab57624e4d8329bc517d3c00c088520cad9cc3";
        let new_secret = "new-passphrase-secret";
        let creds = BucketCredentials {
            access_key_id: "AKIA_TEST".to_string(),
            secret_access_key: "SECRET_TEST".to_string(),
        };
        let encrypted_old = encrypt_credentials_with_secret(&creds, old_secret).unwrap();
        assert!(decrypt_credentials_with_secret(&encrypted_old, new_secret).is_err());

        let decrypted = decrypt_credentials_with_secret(&encrypted_old, old_secret).unwrap();
        let encrypted_new = encrypt_credentials_with_secret(&decrypted, new_secret).unwrap();
        let final_creds = decrypt_credentials_with_secret(&encrypted_new, new_secret).unwrap();
        assert_eq!(final_creds.access_key_id, "AKIA_TEST");
        assert_eq!(final_creds.secret_access_key, "SECRET_TEST");
    }
}
