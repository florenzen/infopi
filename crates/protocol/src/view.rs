use serde::{Deserialize, Serialize};

use crate::API_VERSION;

// Unknown fields are ignored rather than rejected, so a newer server can add
// fields within the same API version without breaking older clients.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub api_version: u32,
    pub settings: DisplaySettings,
    pub pages: Vec<Page>,
}

impl Snapshot {
    pub fn new(settings: DisplaySettings, pages: Vec<Page>) -> Self {
        Self {
            api_version: API_VERSION,
            settings,
            pages,
        }
    }

    pub fn check_version(&self) -> Result<(), VersionMismatch> {
        if self.api_version == API_VERSION {
            Ok(())
        } else {
            Err(VersionMismatch {
                expected: API_VERSION,
                received: self.api_version,
            })
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("display API version mismatch: expected v{expected}, received v{received}")]
pub struct VersionMismatch {
    pub expected: u32,
    pub received: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplaySettings {
    pub language: Language,
    pub blank_timeout_seconds: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    De,
    En,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PageId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct InstanceId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub id: PageId,
    pub title: String,
    pub panes: Vec<PaneView>,
}

/// all text already translated and formatted in the configured time zone
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneView {
    pub instance_id: InstanceId,
    pub title: String,
    pub status: PaneStatus,
    pub layout: Layout,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneStatus {
    pub updated_at_text: Option<String>,
    pub stale: bool,
    pub error_text: Option<String>,
}

/// one variant per layout kind the display client can draw; new kinds come with the panes that need them
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Layout {
    Text { lines: Vec<TextLine> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextLine {
    pub text: String,
    pub detail: Option<Detail>,
}

/// shown in the details overlay; part of the view model, so opening it needs no request
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    pub title: String,
    pub lines: Vec<String>,
}
