// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::io;
use std::path::{Path, PathBuf};

use crate::config::{create_private_dir, write_atomic};

pub const DEV_CERT_DIR: &str = "dev-tls";

#[derive(Debug, Clone)]
pub struct TlsFiles {
    pub cert: PathBuf,
    pub key: PathBuf,
}

/// A self-signed certificate for localhost, created once in the data directory, so the
/// browser exception made for it survives restarts.
pub fn dev_certificate(data_dir: &Path) -> io::Result<TlsFiles> {
    let dir = data_dir.join(DEV_CERT_DIR);
    let files = TlsFiles {
        cert: dir.join("cert.pem"),
        key: dir.join("key.pem"),
    };
    if files.cert.exists() && files.key.exists() {
        return Ok(files);
    }
    create_private_dir(&dir)?;
    let names = ["localhost", "127.0.0.1", "::1"].map(String::from).to_vec();
    let rcgen::CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(names).map_err(io::Error::other)?;
    write_atomic(&files.key, signing_key.serialize_pem().as_bytes(), 0o600)?;
    write_atomic(&files.cert, cert.pem().as_bytes(), 0o644)?;
    tracing::info!(cert = %files.cert.display(), "created a self-signed dev certificate");
    Ok(files)
}
