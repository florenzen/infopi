// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The calendar pane's views, paging and loading of months the snapshot lacks.

mod common;

use std::time::Duration;

use common::{Kiosk, all_day, calendar_snapshot, settle, wait};
use infokiosk_display::calendar::RangeRequest;
use infokiosk_protocol::{Calendar, Layout};
use jiff::civil::date;
use tokio::sync::mpsc;

const THIS_WEEK: &str = "30. November – 6. Dezember 2026";

fn drain(received: &mut mpsc::UnboundedReceiver<RangeRequest>) -> Vec<RangeRequest> {
    std::iter::from_fn(|| received.try_recv().ok()).collect()
}

#[test]
fn pages_through_weeks_and_back_to_today() {
    let kiosk = Kiosk::with_snapshot(calendar_snapshot());
    assert!(kiosk.has(THIS_WEEK));
    assert!(kiosk.has("Elternsprechtag 16:00–19:00"));

    kiosk.tap_on("Weiter");
    assert!(kiosk.has("7.–13. Dezember 2026"));
    assert!(kiosk.has("Chor 18:00–19:45"));
    assert!(!kiosk.has("Elternsprechtag 16:00–19:00"));

    kiosk.tap_on("Heute");
    assert!(kiosk.has(THIS_WEEK));

    kiosk.tap_on("Zurück");
    kiosk.tap_on("Zurück");
    assert!(kiosk.has("16.–22. November 2026"));
    // back to today by itself after a while
    wait(Duration::from_secs(121));
    assert!(kiosk.has(THIS_WEEK));
}

#[test]
fn month_view_pages_by_month_and_opens_days() {
    let kiosk = Kiosk::with_snapshot(calendar_snapshot());
    kiosk.tap_on("Monat");
    assert!(kiosk.has("Dezember 2026"));
    // three events on the 1st, two fit
    assert!(kiosk.has("16:00 Turnen"));
    assert!(!kiosk.has("19:30 Elternabend"));
    assert!(kiosk.has("+1"));

    kiosk.tap_on("Weiter");
    assert!(kiosk.has("Januar 2027"));
    kiosk.tap_on("13");
    assert!(kiosk.has("Mi., 13. Januar 2027"));
    assert!(kiosk.has("Chor 18:00–19:45"));
}

#[test]
fn switching_a_calendar_off_hides_its_events() {
    let kiosk = Kiosk::with_snapshot(calendar_snapshot());
    kiosk.tap_on("Schule");
    assert!(!kiosk.has("Elternsprechtag 16:00–19:00"));
    assert!(!kiosk.has("Klassenfahrt"));
    assert!(kiosk.has("Zahnarzt 10:00–11:00"));

    kiosk.tap_on("Schule");
    assert!(kiosk.has("Elternsprechtag 16:00–19:00"));
}

#[test]
fn months_outside_the_snapshot_are_asked_for() {
    let kiosk = Kiosk::with_snapshot(calendar_snapshot());
    let (requests, mut received) = mpsc::unbounded_channel();
    kiosk.ui.set_calendar_requests(requests);
    kiosk.tap_on("Monat");
    for _ in 0..4 {
        kiosk.tap_on("Weiter");
    }
    assert!(kiosk.has("April 2027"));
    assert!(kiosk.has("Lädt …"));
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
        kiosk.ui.add_calendar_range(request, Some(&answer));
    }
    wait(Duration::from_millis(1));
    assert!(kiosk.has("Ostereiersuche"));
    assert!(!kiosk.has("Lädt …"));
}

#[test]
fn a_failed_month_is_not_asked_for_again_right_away() {
    let kiosk = Kiosk::with_snapshot(calendar_snapshot());
    let (requests, mut received) = mpsc::unbounded_channel();
    kiosk.ui.set_calendar_requests(requests);
    kiosk.tap_on("Monat");
    for _ in 0..4 {
        kiosk.tap_on("Weiter");
    }
    for request in drain(&mut received) {
        kiosk.ui.add_calendar_range(&request, None);
    }
    kiosk.tap_on("Zurück");
    kiosk.tap_on("Weiter");
    assert!(kiosk.has("Lädt …"));
    assert!(drain(&mut received).is_empty());
}

#[test]
fn the_continuous_view_scrolls_back_to_today() {
    let kiosk = Kiosk::with_snapshot(calendar_snapshot());
    kiosk.tap_on("Fortlaufend");
    settle();
    assert!(kiosk.has("Geburtstag Max"));
    assert!(kiosk.has("Dezember 2026"));

    // flicked on by its momentum, about six weeks
    kiosk.drag((640., 650.), (640., 260.));
    assert!(!kiosk.has("Geburtstag Max"));
    assert!(kiosk.has("Januar 2027"));

    kiosk.tap_on("Heute");
    settle();
    assert!(kiosk.has("Geburtstag Max"));
    assert!(kiosk.has("Dezember 2026"));
}
