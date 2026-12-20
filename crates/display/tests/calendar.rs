// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The calendar pane's views, paging and loading of months the snapshot lacks.

mod common;

use std::time::Duration;

use common::{InfoPi, all_day, calendar_snapshot, settle, wait};
use infopi_display::calendar::RangeRequest;
use infopi_protocol::{Calendar, Layout};
use jiff::civil::date;
use tokio::sync::mpsc;

const THIS_WEEK: &str = "30. November – 6. Dezember 2026";

fn drain(received: &mut mpsc::UnboundedReceiver<RangeRequest>) -> Vec<RangeRequest> {
    std::iter::from_fn(|| received.try_recv().ok()).collect()
}

#[test]
fn pages_through_weeks_and_back_to_today() {
    let infopi = InfoPi::with_snapshot(calendar_snapshot());
    assert!(infopi.has(THIS_WEEK));
    assert!(infopi.has("Elternsprechtag 16:00–19:00"));

    infopi.tap_on("Weiter");
    assert!(infopi.has("7.–13. Dezember 2026"));
    assert!(infopi.has("Chor 18:00–19:45"));
    assert!(!infopi.has("Elternsprechtag 16:00–19:00"));

    infopi.tap_on("Heute");
    assert!(infopi.has(THIS_WEEK));

    infopi.tap_on("Zurück");
    infopi.tap_on("Zurück");
    assert!(infopi.has("16.–22. November 2026"));
    // back to today by itself after a while
    wait(Duration::from_secs(121));
    assert!(infopi.has(THIS_WEEK));
}

#[test]
fn month_view_pages_by_month_and_opens_days() {
    let infopi = InfoPi::with_snapshot(calendar_snapshot());
    infopi.tap_on("Monat");
    assert!(infopi.has("Dezember 2026"));
    // three events on the 1st, two fit
    assert!(infopi.has("16:00 Turnen"));
    assert!(!infopi.has("19:30 Elternabend"));
    assert!(infopi.has("+1"));

    infopi.tap_on("Weiter");
    assert!(infopi.has("Januar 2027"));
    infopi.tap_on("13");
    assert!(infopi.has("Mi., 13. Januar 2027"));
    assert!(infopi.has("Chor 18:00–19:45"));
}

#[test]
fn switching_a_calendar_off_hides_its_events() {
    let infopi = InfoPi::with_snapshot(calendar_snapshot());
    infopi.tap_on("Schule");
    assert!(!infopi.has("Elternsprechtag 16:00–19:00"));
    assert!(!infopi.has("Klassenfahrt"));
    assert!(infopi.has("Zahnarzt 10:00–11:00"));

    infopi.tap_on("Schule");
    assert!(infopi.has("Elternsprechtag 16:00–19:00"));
}

#[test]
fn months_outside_the_snapshot_are_asked_for() {
    let infopi = InfoPi::with_snapshot(calendar_snapshot());
    let (requests, mut received) = mpsc::unbounded_channel();
    infopi.ui.set_calendar_requests(requests);
    infopi.tap_on("Monat");
    for _ in 0..4 {
        infopi.tap_on("Weiter");
    }
    assert!(infopi.has("April 2027"));
    assert!(infopi.has("Lädt …"));
    // February's grid reaches into March, April's from 29 March to 9 May
    let requests = drain(&mut received);
    let month = |m: i8| RangeRequest {
        pane: "calendar".into(),
        from: date(2027, m, 1),
        to: date(2027, m + 1, 1),
    };
    assert_eq!(requests, [month(3), month(4), month(5)]);
    // asked once, not on every redraw
    wait(Duration::from_millis(100));
    assert!(drain(&mut received).is_empty());

    let Layout::Calendar(answer) = calendar_snapshot().pages[0].panes[0].layout.clone() else {
        unreachable!()
    };
    for request in &requests {
        let events = if request.from.month() == 4 {
            vec![all_day(0, "Ostereiersuche", "2027-04-04", "2027-04-05")]
        } else {
            Vec::new()
        };
        let answer = Calendar {
            from: request.from.to_string(),
            to: request.to.to_string(),
            events,
            ..*answer.clone()
        };
        infopi.ui.add_calendar_range(request, Some(&answer));
    }
    wait(Duration::from_millis(1));
    assert!(infopi.has("Ostereiersuche"));
    assert!(!infopi.has("Lädt …"));
}

#[test]
fn a_failed_month_is_not_asked_for_again_right_away() {
    let infopi = InfoPi::with_snapshot(calendar_snapshot());
    let (requests, mut received) = mpsc::unbounded_channel();
    infopi.ui.set_calendar_requests(requests);
    infopi.tap_on("Monat");
    for _ in 0..4 {
        infopi.tap_on("Weiter");
    }
    for request in drain(&mut received) {
        infopi.ui.add_calendar_range(&request, None);
    }
    infopi.tap_on("Zurück");
    infopi.tap_on("Weiter");
    assert!(infopi.has("Lädt …"));
    assert!(drain(&mut received).is_empty());
}

#[test]
fn the_continuous_view_scrolls_back_to_today() {
    let infopi = InfoPi::with_snapshot(calendar_snapshot());
    infopi.tap_on("Fortlaufend");
    settle();
    assert!(infopi.has("Geburtstag Max"));
    assert!(infopi.has("Dezember 2026"));

    // flicked on by its momentum, about six weeks
    infopi.drag((640., 650.), (640., 260.));
    assert!(!infopi.has("Geburtstag Max"));
    assert!(infopi.has("Januar 2027"));

    infopi.tap_on("Heute");
    settle();
    assert!(infopi.has("Geburtstag Max"));
    assert!(infopi.has("Dezember 2026"));
}
