// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use subtle::ConstantTimeEq;

use crate::config::write_atomic;

pub const TOKEN_FILE: &str = "display-token";
/// readable by the display client through the group
const TOKEN_MODE: u32 = 0o640;

/// bearer token of the display API
pub struct DisplayToken(String);

impl DisplayToken {
    /// Reads the token file, creating it with a new random token on first
    /// start. Deleting the file and restarting the server rotates the token.
    pub fn load_or_create(data_dir: &Path) -> io::Result<Self> {
        let path = data_dir.join(TOKEN_FILE);
        match fs::read_to_string(&path) {
            Ok(text) if !text.trim().is_empty() => return Ok(Self(text.trim().to_owned())),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(io::Error::other)?;
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        write_atomic(&path, format!("{token}\n").as_bytes(), TOKEN_MODE)?;
        Ok(Self(token))
    }

    pub fn matches(&self, presented: &[u8]) -> bool {
        self.0.as_bytes().ct_eq(presented).into()
    }
}

impl fmt::Debug for DisplayToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DisplayToken(…)")
    }
}
