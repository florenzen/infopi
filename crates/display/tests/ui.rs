// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod common;

use common::{InfoPi, center, line, page, pane, snapshot};
use infopi_display::state::Update;
use infopi_protocol::{DisplayEvent, Language, VersionMismatch};

#[test]
fn swipes_change_pages() {
    let infopi = InfoPi::with_snapshot(snapshot());
    assert_eq!(infopi.window().get_current_page(), 0);

    infopi.swipe_left();
    assert_eq!(infopi.window().get_current_page(), 1);
    assert!(infopi.has("Abfahrten"));
    infopi.swipe_left();
    assert_eq!(infopi.window().get_current_page(), 2);
    infopi.swipe_right();
    assert_eq!(infopi.window().get_current_page(), 1);
}

#[test]
fn short_swipes_snap_back() {
    let infopi = InfoPi::with_snapshot(snapshot());
    infopi.drag((700., 400.), (600., 400.));
    assert_eq!(infopi.window().get_current_page(), 0);
    assert!(infopi.has("Uhr"));
}

#[test]
fn first_and_last_page_stay_put() {
    let infopi = InfoPi::with_snapshot(snapshot());
    infopi.swipe_right();
    assert_eq!(infopi.window().get_current_page(), 0);

    infopi.swipe_left();
    infopi.swipe_left();
    infopi.swipe_left();
    assert_eq!(infopi.window().get_current_page(), 2);
    assert!(infopi.has("Stundenplan"));
}

#[test]
fn mostly_vertical_drags_scroll() {
    let infopi = InfoPi::with_snapshot(snapshot());
    assert!(!infopi.has("8. Stunde: Vertretung"));

    infopi.drag((640., 600.), (760., 250.));

    assert_eq!(infopi.window().get_current_page(), 0);
    assert!(infopi.has("8. Stunde: Vertretung"));
}

#[test]
fn tabs_switch_pages() {
    let infopi = InfoPi::with_snapshot(snapshot());
    infopi.tap_on("Schule");
    assert_eq!(infopi.window().get_current_page(), 2);
    infopi.tap_on("Heute");
    assert_eq!(infopi.window().get_current_page(), 0);
}

#[test]
fn details_open_and_close() {
    let infopi = InfoPi::with_snapshot(snapshot());

    infopi.tap_on("14:05");
    assert!(!infopi.window().get_detail_open(), "a line without details");

    infopi.tap_on("2. Stunde: Vertretung");
    assert!(infopi.window().get_detail_open());
    assert!(infopi.has("Raum 102"));

    infopi.tap_on("Raum 102");
    assert!(infopi.window().get_detail_open(), "a tap on the card");

    infopi.tap_on("Schließen");
    assert!(!infopi.window().get_detail_open());

    infopi.tap_on("3. Stunde: Vertretung");
    assert!(infopi.window().get_detail_open());
    infopi.tap((20., 700.));
    assert!(!infopi.window().get_detail_open(), "a tap outside the card");
}

#[test]
fn snapshot_builds_tabs_and_pages() {
    let mut infopi = InfoPi::new();
    assert!(infopi.has("Verbinde mit dem Server …"));
    assert_eq!(infopi.count("MainWindow::tab"), 0);

    infopi.event(DisplayEvent::LayoutChanged(snapshot()));

    assert!(!infopi.has("Verbinde mit dem Server …"));
    assert_eq!(infopi.count("MainWindow::tab"), 3);
    assert!(infopi.has("Stand: 14:05"));
    assert!(infopi.has("1. Stunde: Vertretung"));
}

#[test]
fn pane_updates_change_only_their_pane() {
    let mut infopi = InfoPi::with_snapshot(snapshot());
    infopi.drag((640., 600.), (640., 350.));
    let scrolled = center(&infopi.find("4. Stunde: Vertretung"));
    let plan_row = infopi.find("4. Stunde: Vertretung");

    let mut clock = snapshot().pages[0].panes[0].clone();
    clock.layout = infopi_protocol::Layout::Text {
        lines: vec![line("14:06"), line("Mo., 2. März")],
    };
    infopi.event(DisplayEvent::PaneUpdated(clock));

    assert!(plan_row.is_valid(), "the other pane was not rebuilt");
    assert_eq!(
        center(&infopi.find("4. Stunde: Vertretung")),
        scrolled,
        "scroll position kept"
    );

    // elements scrolled out of view are not searchable
    infopi.drag((640., 250.), (640., 650.));
    assert!(infopi.has("14:06"));
    assert!(!infopi.has("14:05"));
}

#[test]
fn layout_changes_rebuild_and_keep_the_page() {
    let mut infopi = InfoPi::with_snapshot(snapshot());
    infopi.tap_on("Verkehr");
    assert_eq!(infopi.window().get_current_page(), 1);

    let mut changed = snapshot();
    changed.pages.remove(0);
    changed.pages[1].title = "Hausaufgaben".into();
    changed
        .pages
        .push(page("extra", "Extra", vec![pane("x", "X", vec![])]));
    infopi.event(DisplayEvent::LayoutChanged(changed));

    assert_eq!(infopi.count("MainWindow::tab"), 3);
    assert!(infopi.has("Hausaufgaben"));
    assert!(!infopi.has("Heute"));
    assert_eq!(infopi.window().get_current_page(), 0, "still on Verkehr");
    assert!(infopi.has("Abfahrten"));

    let mut fewer = snapshot();
    fewer.pages.truncate(1);
    infopi.tap_on("Extra");
    infopi.event(DisplayEvent::LayoutChanged(fewer));
    assert_eq!(infopi.window().get_current_page(), 0, "clamped");
    assert_eq!(infopi.count("MainWindow::tab"), 1);

    let mut none = snapshot();
    none.pages.clear();
    infopi.event(DisplayEvent::LayoutChanged(none));
    assert!(infopi.has("Keine Seiten eingerichtet"));
}

#[test]
fn settings_switch_the_fixed_labels() {
    let mut infopi = InfoPi::with_snapshot(snapshot());
    infopi.tap_on("Verkehr");
    assert!(infopi.has("Stand: 13:58, veraltet"));

    let mut settings = snapshot().settings;
    settings.language = Language::En;
    infopi.event(DisplayEvent::SettingsChanged(settings.clone()));
    // the server's texts stay until it sends them translated
    assert!(infopi.has("Stand: 13:58, outdated"));

    settings.language = Language::De;
    infopi.event(DisplayEvent::SettingsChanged(settings));
    assert!(infopi.has("Stand: 13:58, veraltet"));
}

#[test]
fn connection_lost_marker_appears_and_clears() {
    let mut infopi = InfoPi::with_snapshot(snapshot());
    assert!(!infopi.window().get_connection_lost());

    infopi.apply(Update::Lost);
    assert!(infopi.window().get_connection_lost());
    assert!(infopi.has("Verbindung zum Server unterbrochen"));
    assert!(infopi.has("Uhr"), "the last state stays");

    infopi.event(DisplayEvent::LayoutChanged(snapshot()));
    assert!(!infopi.window().get_connection_lost());
    assert!(!infopi.has("Verbindung zum Server unterbrochen"));
}

#[test]
fn version_mismatch_is_shown() {
    let mut infopi = InfoPi::new();
    infopi.apply(Update::Incompatible(VersionMismatch {
        expected: 1,
        received: 2,
    }));
    assert!(infopi.has("Der Server nutzt Display-API v2, diese Anzeige braucht v1"));

    infopi.apply(Update::Lost);
    assert!(
        infopi.has("Der Server nutzt Display-API v2, diese Anzeige braucht v1"),
        "the more telling reason stays"
    );
}

#[test]
fn the_refresh_button_asks_for_its_pane_once_until_the_server_answers() {
    let mut snapshot = snapshot();
    let plan = &mut snapshot.pages[0].panes[1];
    plan.status.refreshable = true;
    let mut updated = plan.clone();
    let mut infopi = InfoPi::with_snapshot(snapshot);
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    infopi.window().on_refresh_pane({
        let asked = asked.clone();
        move |id| asked.borrow_mut().push(id.to_string())
    });
    // exactly one button: the clock on the same page has none
    infopi.tap_on("Aktualisieren");
    infopi.tap_on("Aktualisieren");
    assert_eq!(*asked.borrow(), ["plan"]);

    updated.status.updated_at_text = Some("Stand: 14:10".into());
    infopi.event(DisplayEvent::PaneUpdated(updated));
    infopi.tap_on("Aktualisieren");
    assert_eq!(*asked.borrow(), ["plan", "plan"]);
}
