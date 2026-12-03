//! Request and response types of the admin API, used by the server and the web frontend.

use serde::{Deserialize, Serialize};

pub mod paths {
    pub const PREFIX: &str = "/api/v1/admin";
    pub const INFO: &str = "/api/v1/admin/info";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    pub version: String,
    pub display_api_version: u32,
}

/// The body of every error answer. `fields` names the invalid fields of the request,
/// so a form can show each message next to its field.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldError {
    /// dotted path such as `general.time_zone`
    pub field: String,
    pub message: String,
}
