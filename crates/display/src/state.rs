// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use infokiosk_protocol::{Calendar, Departures, DisplayEvent, Snapshot, VersionMismatch};

use crate::calendar::RangeRequest;
use crate::departures::DepartureRequest;

/// what the connection reports to the UI
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    Event(DisplayEvent),
    Lost,
    Incompatible(VersionMismatch),
    /// the answer to a calendar view's request, `None` when it failed
    CalendarRange(RangeRequest, Option<Box<Calendar>>),
    /// the answer to a departures pane's request, `None` when it failed
    Departures(DepartureRequest, Option<Box<Departures>>),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Connecting,
    Connected,
    Lost,
    Incompatible(VersionMismatch),
}

/// the last known server state, kept while the connection is down
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientState {
    pub snapshot: Option<Snapshot>,
    pub connection: Connection,
}

impl ClientState {
    pub fn apply(&mut self, update: Update) {
        match update {
            Update::Event(event) => {
                self.connection = Connection::Connected;
                self.apply_event(event);
            }
            // keeps the more telling reason while the server stays incompatible
            Update::Lost if !matches!(self.connection, Connection::Incompatible(_)) => {
                self.connection = Connection::Lost;
            }
            Update::Lost => {}
            Update::Incompatible(mismatch) => self.connection = Connection::Incompatible(mismatch),
            // not part of the server's state, the UI keeps it
            Update::CalendarRange(..) | Update::Departures(..) => {}
        }
    }

    fn apply_event(&mut self, event: DisplayEvent) {
        match event {
            DisplayEvent::LayoutChanged(snapshot) => self.snapshot = Some(snapshot),
            DisplayEvent::SettingsChanged(settings) => {
                if let Some(snapshot) = &mut self.snapshot {
                    snapshot.settings = settings;
                }
            }
            DisplayEvent::PaneUpdated(pane) => {
                // an unknown pane would be a server bug, since the stream starts with the full snapshot
                let target = self
                    .snapshot
                    .iter_mut()
                    .flat_map(|snapshot| &mut snapshot.pages)
                    .flat_map(|page| &mut page.panes)
                    .find(|p| p.instance_id == pane.instance_id);
                if let Some(target) = target {
                    *target = pane;
                }
            }
        }
    }
}
