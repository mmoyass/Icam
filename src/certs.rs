//! TLS certificate generation for secure LAN serving.
//!
//! iOS Safari requires a secure (HTTPS/WSS) context for `getUserMedia`
//! (camera access). We generate a self-signed certificate covering the
//! PC's LAN IPs + localhost and serve everything over HTTPS.
//!
//! The cert is saved to %APPDATA%/Icam/certs/. Because it is self-signed,
//! Safari will show a warning the first time; the app includes a
//! "Trust certificate" helper page and instructions.

use std::path::PathBuf;
use tracing::info;

pub struct CertPaths {
    pub cert_pem: PathBuf,
    pub key_pem: PathBuf,
}

pub fn cert_dir() -> PathBuf {
    crate::common::dirs_fallback().join("Icam").join("certs")
}

/// Get or create the LAN certificate. Regenerates if missing.
pub fn get_or_create_certs(hostnames: &[String]) -> Result<CertPaths, String> {
    let dir = cert_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("cert dir: {e}"))?;

    let cert_path = dir.join("icam-cert.pem");
    let key_path = dir.join("icam-key.pem");

    if cert_path.exists() && key_path.exists() {
        info!("Reusing existing Icam certificate");
        return Ok(CertPaths {
            cert_pem: cert_path,
            key_pem: key_path,
        });
    }

    info!("Generating Icam certificate for: {hostnames:?}");

    let mut params =
        rcgen::CertificateParams::new(hostnames.to_vec()).map_err(|e| format!("params: {e}"))?;

    // Validity: now-1day .. +2 years (OffsetDateTime from `time`)
    use time::Duration;
    let now = time::OffsetDateTime::now_utc();
    params.not_before = now - Duration::days(1);
    params.not_after = now + Duration::days(730);

    let key_pair = rcgen::KeyPair::generate().map_err(|e| format!("keygen: {e}"))?;
    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| format!("self-sign: {e}"))?;

    std::fs::write(&cert_path, cert.pem()).map_err(|e| format!("write cert: {e}"))?;
    std::fs::write(&key_path, key_pair.serialize_pem()).map_err(|e| format!("write key: {e}"))?;

    Ok(CertPaths {
        cert_pem: cert_path,
        key_pem: key_path,
    })
}

/// Collect hostnames for the certificate: localhost + all LAN IPv4s.
pub fn lan_hostnames() -> Vec<String> {
    let mut names = vec!["localhost".to_string()];
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = std::process::Command::new("ipconfig").output() {
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            for line in text.lines() {
                let line = line.trim();
                // "IPv4 Address. . . . . . . . . . . : 192.168.1.50"
                if let Some(rest) = line.strip_prefix("IPv4 Address") {
                    if let Some(ip) = rest.split(':').nth(1) {
                        let ip = ip.trim();
                        if !ip.is_empty() && ip != "0.0.0.0" {
                            names.push(ip.to_string());
                        }
                    }
                }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    names.retain(|n| seen.insert(n.clone()));
    names
}