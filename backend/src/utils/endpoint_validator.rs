use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use url::{Host, Url};

use crate::error::AppError;

const BLOCKED_METADATA_HOSTS: &[&str] = &[
    "metadata.google.internal",
    "metadata.goog",
    "metadata",
    "instance-data",
];

fn is_metadata_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            // Link-local 169.254.0.0/16 (AWS/GCP/Azure metadata 169.254.169.254)
            v4.is_link_local()
                // Alibaba Cloud metadata
                || v4 == Ipv4Addr::new(100, 100, 100, 200)
                // Unspecified 0.0.0.0/8
                || v4.octets()[0] == 0
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_metadata_ip(IpAddr::V4(mapped));
            }
            let segs = v6.segments();
            // Link-local fe80::/10
            (segs[0] & 0xffc0) == 0xfe80
                // AWS IPv6 metadata fd00:ec2::254
                || v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254)
                || v6.is_unspecified()
        }
    }
}

pub async fn validate_storage_endpoint(
    endpoint: Option<&str>,
    provider: &str,
) -> Result<(), AppError> {
    let Some(raw) = endpoint.map(str::trim).filter(|s| !s.is_empty()) else {
        if provider == "minio" || provider == "oracle" || provider == "compatible" {
            return Err(AppError::BadRequest(format!(
                "Endpoint URL is required for provider '{}'",
                provider
            )));
        }
        return Ok(());
    };

    let parsed = Url::parse(raw)
        .map_err(|e| AppError::BadRequest(format!("Invalid endpoint URL: {}", e)))?;

    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(AppError::BadRequest(
            "Endpoint URL must use http or https".to_string(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::BadRequest(
            "Endpoint URL must not contain embedded credentials".to_string(),
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(AppError::BadRequest(
            "Endpoint URL must not contain query parameters or fragments".to_string(),
        ));
    }

    let host_str = parsed
        .host_str()
        .ok_or_else(|| AppError::BadRequest("Endpoint URL is missing host".to_string()))?
        .to_ascii_lowercase();

    if BLOCKED_METADATA_HOSTS.contains(&host_str.as_str()) {
        return Err(AppError::BadRequest(
            "Endpoint host is blocked (metadata service)".to_string(),
        ));
    }

    let port = parsed.port_or_known_default();

    match parsed.host() {
        Some(Host::Ipv4(ip)) => {
            if is_metadata_ip(IpAddr::V4(ip)) {
                return Err(AppError::BadRequest(
                    "Endpoint IP is blocked (metadata/link-local address)".to_string(),
                ));
            }
        }
        Some(Host::Ipv6(ip)) => {
            if is_metadata_ip(IpAddr::V6(ip)) {
                return Err(AppError::BadRequest(
                    "Endpoint IP is blocked (metadata/link-local address)".to_string(),
                ));
            }
        }
        Some(Host::Domain(domain)) => {
            if let Some(p) = port {
                if let Ok(addrs) = tokio::net::lookup_host((domain, p)).await {
                    for addr in addrs {
                        if is_metadata_ip(addr.ip()) {
                            return Err(AppError::BadRequest(
                                "Endpoint resolves to a blocked metadata address".to_string(),
                            ));
                        }
                    }
                }
            }
        }
        None => {
            return Err(AppError::BadRequest("Endpoint URL has no host".to_string()));
        }
    }

    Ok(())
}

pub fn validate_public_base_url(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let parsed = Url::parse(s)
        .map_err(|e| AppError::BadRequest(format!("Invalid public_base_url: {}", e)))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(AppError::BadRequest(
            "public_base_url must use http or https".to_string(),
        ));
    }
    if let Some(host) = parsed.host_str() {
        if BLOCKED_METADATA_HOSTS.contains(&host.to_ascii_lowercase().as_str()) {
            return Err(AppError::BadRequest(
                "public_base_url host is blocked".to_string(),
            ));
        }
    }
    Ok(Some(s.trim_end_matches('/').to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_metadata_ips() {
        assert!(is_metadata_ip("169.254.169.254".parse().unwrap()));
        assert!(is_metadata_ip("100.100.100.200".parse().unwrap()));
        assert!(!is_metadata_ip("127.0.0.1".parse().unwrap()));
        assert!(!is_metadata_ip("10.0.0.5".parse().unwrap()));
        assert!(!is_metadata_ip("8.8.8.8".parse().unwrap()));
    }
}
