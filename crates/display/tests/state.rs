// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod common;

use common::{line, snapshot};
use infokiosk_display::state::{ClientState, Connection, Update};
use infokiosk_protocol::{DisplayEvent, InstanceId, Language, Layout, VersionMismatch};

fn connected() -> ClientState {
    let mut state = ClientState::default();
    state.apply(Update::Event(DisplayEvent::LayoutChanged(snapshot())));
    state
}

#[test]
fn starts_connecting_without_data() {
    let state = ClientState::default();
    assert_eq!(state.connection, Connection::Connecting);
    assert_eq!(state.snapshot, None);
}

#[test]
fn pane_updates_replace_only_their_pane() {
    let mut state = connected();
    let mut transit = snapshot().pages[1].panes[0].clone();
    transit.layout = Layout::Text {
        lines: vec![line("S1 Wannsee, 2 Min.")],
    };

    state.apply(Update::Event(DisplayEvent::PaneUpdated(transit.clone())));

    let mut expected = snapshot();
    expected.pages[1].panes[0] = transit;
    assert_eq!(state.snapshot, Some(expected));
}

#[test]
fn unknown_panes_and_early_settings_are_ignored() {
    let mut state = ClientState::default();
    state.apply(Update::Event(DisplayEvent::SettingsChanged(
        snapshot().settings,
    )));
    assert_eq!(state.snapshot, None);

    let mut state = connected();
    let mut stranger = snapshot().pages[0].panes[0].clone();
    stranger.instance_id = InstanceId("stranger".into());
    state.apply(Update::Event(DisplayEvent::PaneUpdated(stranger)));
    assert_eq!(state.snapshot, Some(snapshot()));
}

#[test]
fn settings_and_layout_replace_what_they_carry() {
    let mut state = connected();
    let mut settings = snapshot().settings;
    settings.language = Language::En;
    state.apply(Update::Event(DisplayEvent::SettingsChanged(
        settings.clone(),
    )));
    assert_eq!(state.snapshot.as_ref().unwrap().settings, settings);
    assert_eq!(state.snapshot.as_ref().unwrap().pages, snapshot().pages);

    let mut layout = snapshot();
    layout.pages.truncate(1);
    state.apply(Update::Event(DisplayEvent::LayoutChanged(layout.clone())));
    assert_eq!(state.snapshot, Some(layout));
}

#[test]
fn keeps_the_last_state_while_disconnected() {
    let mut state = connected();
    state.apply(Update::Lost);
    assert_eq!(state.connection, Connection::Lost);
    assert_eq!(state.snapshot, Some(snapshot()));

    state.apply(Update::Event(DisplayEvent::LayoutChanged(snapshot())));
    assert_eq!(state.connection, Connection::Connected);
}

#[test]
fn an_incompatible_server_stays_the_reason() {
    let mismatch = VersionMismatch {
        expected: 1,
        received: 2,
    };
    let mut state = connected();
    state.apply(Update::Incompatible(mismatch));
    state.apply(Update::Lost);
    assert_eq!(state.connection, Connection::Incompatible(mismatch));
    assert_eq!(state.snapshot, Some(snapshot()));

    state.apply(Update::Event(DisplayEvent::LayoutChanged(snapshot())));
    assert_eq!(state.connection, Connection::Connected);
}
