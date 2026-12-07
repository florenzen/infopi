// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use toml_edit::{DocumentMut, Item};

use super::edit::set_value;

type Migration = fn(&mut DocumentMut) -> Result<(), String>;

/// index n migrates version n to n + 1
const MIGRATIONS: [Migration; 1] = [v0_to_v1];

pub const CURRENT_VERSION: u32 = MIGRATIONS.len() as u32;

/// a missing `version` key means version 0
pub fn version_of(doc: &DocumentMut) -> Result<u32, String> {
    match doc.get("version") {
        None => Ok(0),
        Some(item) => item
            .as_integer()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| "`version` must be a non-negative integer".to_owned()),
    }
}

/// edits only what changed, so comments and formatting survive
pub fn migrate(doc: &mut DocumentMut, from: u32) -> Result<(), String> {
    for version in from..CURRENT_VERSION {
        let migration = MIGRATIONS[version as usize];
        migration(doc).map_err(|e| format!("v{version} → v{}: {e}", version + 1))?;
        set_value(&mut doc["version"], i64::from(version + 1));
    }
    Ok(())
}

// Version 0 is a config from before the `version` key existed, with the key
// `general.timezone` instead of `general.time_zone`. No such files exist; this
// migration exercises the mechanism until a real one is needed.
fn v0_to_v1(doc: &mut DocumentMut) -> Result<(), String> {
    let Some(general) = doc.get_mut("general").and_then(Item::as_table_like_mut) else {
        return Ok(());
    };
    if let Some(time_zone) = general.remove("timezone") {
        general.insert("time_zone", time_zone);
    }
    Ok(())
}
