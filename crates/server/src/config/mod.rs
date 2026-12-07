// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod edit;
mod fs;
mod migrate;
mod model;
mod store;

pub use edit::set_value;
pub use fs::{create_private_dir, write_atomic};
pub use migrate::CURRENT_VERSION;
pub use model::{
    BLANK_TIMEOUT_RANGE, Config, FieldError, General, PageConfig, PaneInstance, Secrets, User,
    Users, ValidationErrors, is_valid_id, new_id,
};
pub use store::{
    BACKUP_DIR, CONFIG_FILE, ConfigError, ConfigStore, SECRETS_FILE, USERS_FILE, load_secrets,
    load_users, save_secrets, save_users,
};
