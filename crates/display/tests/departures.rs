// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The departures pane: other times from the server, picking lines, details.

mod common;

use std::time::Duration;

use common::{InfoPi, departure, departures_snapshot, wait};
use infopi_display::departures::DepartureRequest;
use infopi_protocol::{Departures, Layout, Product, StopLine};
use jiff::civil::date;
use tokio::sync::mpsc;

const BUS: &str = "16:19 300 Tiergarten, Philharmonie";

fn drain(received: &mut mpsc::UnboundedReceiver<DepartureRequest>) -> Vec<DepartureRequest> {
    std::iter::from_fn(|| received.try_recv().ok()).collect()
}

fn live() -> Departures {
    let Layout::Departures(departures) = departures_snapshot().pages[0].panes[0].layout.clone()
    else {
        unreachable!()
    };
    *departures
}

#[test]
fn lists_the_coming_departures() {
    let infopi = InfoPi::with_snapshot(departures_snapshot());
    assert!(infopi.has("S+U Musterplatz"));
    assert!(infopi.has(BUS));
    assert!(infopi.has("+3"));
    assert!(infopi.has("fällt aus"));
}

#[test]
fn pages_to_other_times_and_back_to_now() {
    let infopi = InfoPi::with_snapshot(departures_snapshot());
    let (requests, mut received) = mpsc::unbounded_channel();
    infopi.ui.set_departure_requests(requests);

    infopi.tap_on("+1 h");
    infopi.tap_on("+30 min");
    let at = date(2026, 12, 6).at(17, 48, 0, 0);
    // one request per step, the answers to the first are not shown anymore
    let requests = drain(&mut received);
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[1],
        DepartureRequest {
            pane: "stop".into(),
            at,
        }
    );
    assert!(infopi.has("S+U Musterplatz, ab 17:48"));
    assert!(infopi.has("Lädt …"));
    assert!(!infopi.has(BUS));

    let later = Departures {
        from: "2026-12-06T17:48".into(),
        departures: vec![departure("17:50", "U2", Product::Subway, "U Pankow")],
        ..live()
    };
    infopi.ui.add_departures(&requests[0], Some(&later));
    wait(Duration::from_millis(1));
    assert!(!infopi.has("17:50 U2 U Pankow"));
    infopi.ui.add_departures(&requests[1], Some(&later));
    wait(Duration::from_millis(1));
    assert!(infopi.has("17:50 U2 U Pankow"));
    assert!(!infopi.has("Lädt …"));

    infopi.tap_on("Jetzt");
    assert!(infopi.has(BUS));
    assert!(drain(&mut received).is_empty());

    // back to now by itself after a while
    infopi.tap_on("−30 min");
    let back = drain(&mut received);
    infopi.ui.add_departures(&back[0], None);
    wait(Duration::from_millis(1));
    assert!(infopi.has("Die Abfahrten konnten nicht geladen werden"));
    wait(Duration::from_secs(121));
    assert!(infopi.has(BUS));
}

#[test]
fn picked_lines_only_until_all_are_shown_again() {
    let infopi = InfoPi::with_snapshot(departures_snapshot());
    assert!(!infopi.has("Alle Linien"));
    infopi.tap_on("300");
    assert!(infopi.has(BUS));
    assert!(infopi.has("16:41 300 Tiergarten, Philharmonie"));
    assert!(!infopi.has("16:20 U2 U Pankow"));

    infopi.tap_on("U2");
    assert!(infopi.has(BUS));
    assert!(infopi.has("16:20 U2 U Pankow"));
    assert!(!infopi.has("16:21 M5 S+U Hauptbahnhof"));

    // also at other times
    let (requests, mut received) = mpsc::unbounded_channel();
    infopi.ui.set_departure_requests(requests);
    infopi.tap_on("+30 min");
    let request = drain(&mut received).remove(0);
    let later = Departures {
        departures: vec![
            departure("16:49", "300", Product::Bus, "Tiergarten, Philharmonie"),
            departure("16:50", "M5", Product::Tram, "S+U Hauptbahnhof"),
        ],
        ..live()
    };
    infopi.ui.add_departures(&request, Some(&later));
    wait(Duration::from_millis(1));
    assert!(infopi.has("16:49 300 Tiergarten, Philharmonie"));
    assert!(!infopi.has("16:50 M5 S+U Hauptbahnhof"));

    infopi.tap_on("Alle Linien");
    assert!(infopi.has("16:50 M5 S+U Hauptbahnhof"));
    assert!(!infopi.has("Alle Linien"));

    // the last picked line taken away again shows all, too
    infopi.tap_on("M5");
    assert!(!infopi.has("16:49 300 Tiergarten, Philharmonie"));
    infopi.tap_on("M5");
    assert!(infopi.has("16:49 300 Tiergarten, Philharmonie"));
}

#[test]
fn a_tap_opens_the_details() {
    let infopi = InfoPi::with_snapshot(departures_snapshot());
    infopi.tap_on("16:21 M5 S+U Hauptbahnhof");
    assert!(infopi.window().get_detail_open());
    assert!(infopi.has("M5 → S+U Hauptbahnhof"));
    assert!(infopi.has("Abfahrt 16:24 statt 16:21"));
    assert!(infopi.has("Bauarbeiten"));
}

const LAST: &str = "16:50 ICE 1004 München Hbf";

#[test]
fn a_drag_scrolls_the_list_to_its_end_then_the_page() {
    let mut snapshot = departures_snapshot();
    let lines = (1..=20)
        .map(|i| common::line(&format!("Zeile {i}")))
        .collect();
    snapshot.pages[0]
        .panes
        .push(common::pane("below", "Weiter unten", lines));
    let infopi = InfoPi::with_snapshot(snapshot);
    let y = |label: &str| infopi.labeled_y(label);
    let (buttons, first) = (y("+1 h"), y(BUS).unwrap());
    assert!(y(LAST).is_none());

    // a short one only moves the list
    infopi.drag((640., 600.), (640., 580.));
    assert_eq!(y("+1 h"), buttons);
    assert!(y(BUS).is_none_or(|bus| bus < first));

    infopi.drag((640., 600.), (640., 300.));
    assert!(y("+1 h").is_none());
    assert!(y("Weiter unten").is_some());
    assert!(y(LAST).is_some());

    // back up from the list's last row: the list to its start, then the page
    let last = y(LAST).unwrap() + 30.;
    infopi.drag((640., last), (640., last + 500.));
    assert_eq!(y("+1 h"), buttons);
    assert_eq!(y(BUS), Some(first));
}

#[test]
fn a_drag_beside_the_list_moves_only_the_page() {
    let mut snapshot = departures_snapshot();
    let lines = (1..=20)
        .map(|i| common::line(&format!("Zeile {i}")))
        .collect();
    snapshot.pages[0]
        .panes
        .push(common::pane("below", "Weiter unten", lines));
    let infopi = InfoPi::with_snapshot(snapshot);
    infopi.drag((640., 170.), (640., 70.));
    assert!(!infopi.has("+1 h"));
    assert!(infopi.has(BUS));
}

#[test]
fn the_line_chips_scroll_sideways_before_the_page_swipes() {
    let mut snapshot = departures_snapshot();
    let Layout::Departures(departures) = &mut snapshot.pages[0].panes[0].layout else {
        unreachable!()
    };
    departures.lines.extend((1..=10).map(|i| StopLine {
        name: format!("X{i}"),
        product: Product::Bus,
    }));
    let other = common::page(
        "other",
        "Andere",
        vec![common::pane("text", "Text", vec![])],
    );
    snapshot.pages.push(other);
    let infopi = InfoPi::with_snapshot(snapshot);
    assert!(!infopi.has("X10"));

    infopi.drag((900., 244.), (300., 244.));
    assert!(infopi.has("X10"));
    assert!(!infopi.has("S7"));
    assert_eq!(infopi.window().get_current_page(), 0);

    // at their end the page swipes
    infopi.drag((900., 244.), (300., 244.));
    assert_eq!(infopi.window().get_current_page(), 1);
}
