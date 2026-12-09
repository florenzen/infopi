// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::{Kiosk, snapshot};

/// a kiosk whose power-off requests are counted instead of carried out
fn kiosk() -> (Kiosk, Rc<Cell<u32>>) {
    let kiosk = Kiosk::with_snapshot(snapshot());
    let requests = Rc::new(Cell::new(0));
    let counted = requests.clone();
    kiosk
        .window()
        .on_power_off(move || counted.set(counted.get() + 1));
    (kiosk, requests)
}

#[test]
fn asks_before_shutting_down() {
    let (kiosk, requests) = kiosk();
    kiosk.tap_on("Herunterfahren");
    assert!(kiosk.has("Kiosk herunterfahren?"));
    assert_eq!(requests.get(), 0);

    kiosk.tap_on("OK");
    assert_eq!(requests.get(), 1);
    assert!(!kiosk.has("Kiosk herunterfahren?"));
    assert!(kiosk.has("Fährt herunter …"));
    assert!(kiosk.window().get_shutting_down());
}

#[test]
fn cancel_or_a_tap_beside_the_dialog_keeps_running() {
    let (kiosk, requests) = kiosk();
    kiosk.tap_on("Herunterfahren");
    kiosk.tap_on("Abbrechen");
    assert!(!kiosk.has("Kiosk herunterfahren?"));

    kiosk.tap_on("Herunterfahren");
    kiosk.tap((40., 700.));
    assert!(!kiosk.has("Kiosk herunterfahren?"));

    assert_eq!(requests.get(), 0);
    assert!(!kiosk.window().get_shutting_down());
    assert!(kiosk.has("Meldung 2"));
}

#[test]
fn while_shutting_down_touches_do_nothing() {
    let (kiosk, _) = kiosk();
    kiosk.tap_on("Herunterfahren");
    kiosk.tap_on("OK");
    let page = kiosk.window().get_current_page();
    kiosk.swipe_left();
    kiosk.tap((640., 400.));
    assert_eq!(kiosk.window().get_current_page(), page);
    assert!(!kiosk.window().get_detail_open());
}

#[test]
fn back_to_the_panes_when_powering_off_fails() {
    let (kiosk, _) = kiosk();
    kiosk.tap_on("Herunterfahren");
    kiosk.tap_on("OK");
    // what main.rs does when systemctl fails
    kiosk.window().set_shutting_down(false);
    assert!(!kiosk.has("Fährt herunter …"));
    assert!(kiosk.has("Meldung 2"));
}
