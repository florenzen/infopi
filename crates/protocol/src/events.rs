// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use crate::{DisplaySettings, PaneView, Snapshot};

/// the events of the SSE stream at [`crate::paths::EVENTS`]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayEvent {
    PaneUpdated(PaneView),
    LayoutChanged(Snapshot),
    SettingsChanged(DisplaySettings),
}

#[derive(Debug, thiserror::Error)]
pub enum EventError {
    #[error("unknown display event {0:?}")]
    UnknownEvent(String),
    #[error("invalid data for display event {event:?}: {source}")]
    InvalidData {
        event: &'static str,
        #[source]
        source: serde_json::Error,
    },
}

impl DisplayEvent {
    pub const PANE_UPDATED: &str = "pane-updated";
    pub const LAYOUT_CHANGED: &str = "layout-changed";
    pub const SETTINGS_CHANGED: &str = "settings-changed";

    /// the SSE `event:` field
    pub fn name(&self) -> &'static str {
        match self {
            Self::PaneUpdated(_) => Self::PANE_UPDATED,
            Self::LayoutChanged(_) => Self::LAYOUT_CHANGED,
            Self::SettingsChanged(_) => Self::SETTINGS_CHANGED,
        }
    }

    /// the SSE `data:` field, single-line JSON
    pub fn data(&self) -> String {
        let data = match self {
            Self::PaneUpdated(pane) => serde_json::to_string(pane),
            Self::LayoutChanged(snapshot) => serde_json::to_string(snapshot),
            Self::SettingsChanged(settings) => serde_json::to_string(settings),
        };
        // the types contain only strings, numbers, bools and string-keyed structs
        data.expect("display API types always serialize")
    }

    pub fn parse(name: &str, data: &str) -> Result<Self, EventError> {
        fn json<T: serde::de::DeserializeOwned>(
            event: &'static str,
            data: &str,
        ) -> Result<T, EventError> {
            serde_json::from_str(data).map_err(|source| EventError::InvalidData { event, source })
        }

        match name {
            Self::PANE_UPDATED => json(Self::PANE_UPDATED, data).map(Self::PaneUpdated),
            Self::LAYOUT_CHANGED => json(Self::LAYOUT_CHANGED, data).map(Self::LayoutChanged),
            Self::SETTINGS_CHANGED => json(Self::SETTINGS_CHANGED, data).map(Self::SettingsChanged),
            other => Err(EventError::UnknownEvent(other.to_owned())),
        }
    }
}
