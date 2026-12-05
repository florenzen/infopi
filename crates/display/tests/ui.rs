mod common;

use common::{Kiosk, center, line, page, pane, snapshot};
use infokiosk_display::state::Update;
use infokiosk_protocol::{DisplayEvent, Language, VersionMismatch};

#[test]
fn swipes_change_pages() {
    let kiosk = Kiosk::with_snapshot(snapshot());
    assert_eq!(kiosk.window().get_current_page(), 0);

    kiosk.swipe_left();
    assert_eq!(kiosk.window().get_current_page(), 1);
    assert!(kiosk.has("Abfahrten"));
    kiosk.swipe_left();
    assert_eq!(kiosk.window().get_current_page(), 2);
    kiosk.swipe_right();
    assert_eq!(kiosk.window().get_current_page(), 1);
}

#[test]
fn short_swipes_snap_back() {
    let kiosk = Kiosk::with_snapshot(snapshot());
    kiosk.drag((700., 400.), (600., 400.));
    assert_eq!(kiosk.window().get_current_page(), 0);
    assert!(kiosk.has("Uhr"));
}

#[test]
fn first_and_last_page_stay_put() {
    let kiosk = Kiosk::with_snapshot(snapshot());
    kiosk.swipe_right();
    assert_eq!(kiosk.window().get_current_page(), 0);

    kiosk.swipe_left();
    kiosk.swipe_left();
    kiosk.swipe_left();
    assert_eq!(kiosk.window().get_current_page(), 2);
    assert!(kiosk.has("Stundenplan"));
}

#[test]
fn mostly_vertical_drags_scroll() {
    let kiosk = Kiosk::with_snapshot(snapshot());
    let before = center(&kiosk.find("Meldung 4"));

    kiosk.drag((640., 600.), (760., 250.));

    assert_eq!(kiosk.window().get_current_page(), 0);
    let after = center(&kiosk.find("Meldung 4"));
    assert!(after.1 < before.1 - 200., "{before:?} → {after:?}");
}

#[test]
fn tabs_switch_pages() {
    let kiosk = Kiosk::with_snapshot(snapshot());
    kiosk.tap_on("Schule");
    assert_eq!(kiosk.window().get_current_page(), 2);
    kiosk.tap_on("Heute");
    assert_eq!(kiosk.window().get_current_page(), 0);
}

#[test]
fn details_open_and_close() {
    let kiosk = Kiosk::with_snapshot(snapshot());

    kiosk.tap_on("14:05");
    assert!(!kiosk.window().get_detail_open(), "a line without details");

    kiosk.tap_on("Meldung 2");
    assert!(kiosk.window().get_detail_open());
    assert!(kiosk.has("Zeile 2 von 12"));

    kiosk.tap_on("Zeile 2 von 12");
    assert!(kiosk.window().get_detail_open(), "a tap on the card");

    kiosk.tap_on("Schließen");
    assert!(!kiosk.window().get_detail_open());

    kiosk.tap_on("Meldung 3");
    assert!(kiosk.window().get_detail_open());
    kiosk.tap((20., 700.));
    assert!(!kiosk.window().get_detail_open(), "a tap outside the card");
}

#[test]
fn snapshot_builds_tabs_and_pages() {
    let mut kiosk = Kiosk::new();
    assert!(kiosk.has("Verbinde mit dem Server …"));
    assert_eq!(kiosk.count("MainWindow::tab"), 0);

    kiosk.event(DisplayEvent::LayoutChanged(snapshot()));

    assert!(!kiosk.has("Verbinde mit dem Server …"));
    assert_eq!(kiosk.count("MainWindow::tab"), 3);
    assert!(kiosk.has("Stand: 14:05"));
    assert!(kiosk.has("Meldung 1"));
}

#[test]
fn pane_updates_change_only_their_pane() {
    let mut kiosk = Kiosk::with_snapshot(snapshot());
    kiosk.drag((640., 600.), (640., 350.));
    let scrolled = center(&kiosk.find("Meldung 4"));
    let news_row = kiosk.find("Meldung 4");

    let mut clock = snapshot().pages[0].panes[0].clone();
    clock.layout = infokiosk_protocol::Layout::Text {
        lines: vec![line("14:06"), line("Mo., 2. März")],
    };
    kiosk.event(DisplayEvent::PaneUpdated(clock));

    assert!(news_row.is_valid(), "the other pane was not rebuilt");
    assert_eq!(
        center(&kiosk.find("Meldung 4")),
        scrolled,
        "scroll position kept"
    );

    // elements scrolled out of view are not searchable
    kiosk.drag((640., 250.), (640., 650.));
    assert!(kiosk.has("14:06"));
    assert!(!kiosk.has("14:05"));
}

#[test]
fn layout_changes_rebuild_and_keep_the_page() {
    let mut kiosk = Kiosk::with_snapshot(snapshot());
    kiosk.tap_on("Verkehr");
    assert_eq!(kiosk.window().get_current_page(), 1);

    let mut changed = snapshot();
    changed.pages.remove(0);
    changed.pages[1].title = "Hausaufgaben".into();
    changed
        .pages
        .push(page("extra", "Extra", vec![pane("x", "X", vec![])]));
    kiosk.event(DisplayEvent::LayoutChanged(changed));

    assert_eq!(kiosk.count("MainWindow::tab"), 3);
    assert!(kiosk.has("Hausaufgaben"));
    assert!(!kiosk.has("Heute"));
    assert_eq!(kiosk.window().get_current_page(), 0, "still on Verkehr");
    assert!(kiosk.has("Abfahrten"));

    let mut fewer = snapshot();
    fewer.pages.truncate(1);
    kiosk.tap_on("Extra");
    kiosk.event(DisplayEvent::LayoutChanged(fewer));
    assert_eq!(kiosk.window().get_current_page(), 0, "clamped");
    assert_eq!(kiosk.count("MainWindow::tab"), 1);

    let mut none = snapshot();
    none.pages.clear();
    kiosk.event(DisplayEvent::LayoutChanged(none));
    assert!(kiosk.has("Keine Seiten eingerichtet"));
}

#[test]
fn settings_switch_the_fixed_labels() {
    let mut kiosk = Kiosk::with_snapshot(snapshot());
    kiosk.tap_on("Verkehr");
    assert!(kiosk.has("Stand: 13:58, veraltet"));

    let mut settings = snapshot().settings;
    settings.language = Language::En;
    kiosk.event(DisplayEvent::SettingsChanged(settings.clone()));
    // the server's texts stay until it sends them translated
    assert!(kiosk.has("Stand: 13:58, outdated"));

    settings.language = Language::De;
    kiosk.event(DisplayEvent::SettingsChanged(settings));
    assert!(kiosk.has("Stand: 13:58, veraltet"));
}

#[test]
fn connection_lost_marker_appears_and_clears() {
    let mut kiosk = Kiosk::with_snapshot(snapshot());
    assert!(!kiosk.window().get_connection_lost());

    kiosk.apply(Update::Lost);
    assert!(kiosk.window().get_connection_lost());
    assert!(kiosk.has("Verbindung zum Server unterbrochen"));
    assert!(kiosk.has("Uhr"), "the last state stays");

    kiosk.event(DisplayEvent::LayoutChanged(snapshot()));
    assert!(!kiosk.window().get_connection_lost());
    assert!(!kiosk.has("Verbindung zum Server unterbrochen"));
}

#[test]
fn version_mismatch_is_shown() {
    let mut kiosk = Kiosk::new();
    kiosk.apply(Update::Incompatible(VersionMismatch {
        expected: 1,
        received: 2,
    }));
    assert!(kiosk.has("Der Server nutzt Display-API v2, diese Anzeige braucht v1"));

    kiosk.apply(Update::Lost);
    assert!(
        kiosk.has("Der Server nutzt Display-API v2, diese Anzeige braucht v1"),
        "the more telling reason stays"
    );
}

#[test]
fn the_refresh_button_asks_for_its_pane_once_until_the_server_answers() {
    let mut snapshot = snapshot();
    let news = &mut snapshot.pages[0].panes[1];
    news.status.refreshable = true;
    let mut updated = news.clone();
    let mut kiosk = Kiosk::with_snapshot(snapshot);
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    kiosk.window().on_refresh_pane({
        let asked = asked.clone();
        move |id| asked.borrow_mut().push(id.to_string())
    });
    // exactly one button: the clock on the same page has none
    kiosk.tap_on("Aktualisieren");
    kiosk.tap_on("Aktualisieren");
    assert_eq!(*asked.borrow(), ["news"]);

    updated.status.updated_at_text = Some("Stand: 14:10".into());
    kiosk.event(DisplayEvent::PaneUpdated(updated));
    kiosk.tap_on("Aktualisieren");
    assert_eq!(*asked.borrow(), ["news", "news"]);
}
