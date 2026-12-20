// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::{InfoPi, snapshot};

/// an InfoPi whose power-off requests are counted instead of carried out
fn infopi() -> (InfoPi, Rc<Cell<u32>>) {
    let infopi = InfoPi::with_snapshot(snapshot());
    let requests = Rc::new(Cell::new(0));
    let counted = requests.clone();
    infopi
        .window()
        .on_power_off(move || counted.set(counted.get() + 1));
    (infopi, requests)
}

#[test]
fn asks_before_shutting_down() {
    let (infopi, requests) = infopi();
    infopi.tap_on("Herunterfahren");
    assert!(infopi.has("InfoPi herunterfahren?"));
    assert_eq!(requests.get(), 0);

    infopi.tap_on("OK");
    assert_eq!(requests.get(), 1);
    assert!(!infopi.has("InfoPi herunterfahren?"));
    assert!(infopi.has("Fährt herunter …"));
    assert!(infopi.window().get_shutting_down());
}

#[test]
fn cancel_or_a_tap_beside_the_dialog_keeps_running() {
    let (infopi, requests) = infopi();
    infopi.tap_on("Herunterfahren");
    infopi.tap_on("Abbrechen");
    assert!(!infopi.has("InfoPi herunterfahren?"));

    infopi.tap_on("Herunterfahren");
    infopi.tap((40., 700.));
    assert!(!infopi.has("InfoPi herunterfahren?"));

    assert_eq!(requests.get(), 0);
    assert!(!infopi.window().get_shutting_down());
    assert!(infopi.has("2. Stunde: Vertretung"));
}

#[test]
fn while_shutting_down_touches_do_nothing() {
    let (infopi, _) = infopi();
    infopi.tap_on("Herunterfahren");
    infopi.tap_on("OK");
    let page = infopi.window().get_current_page();
    infopi.swipe_left();
    infopi.tap((640., 400.));
    assert_eq!(infopi.window().get_current_page(), page);
    assert!(!infopi.window().get_detail_open());
}

#[test]
fn back_to_the_panes_when_powering_off_fails() {
    let (infopi, _) = infopi();
    infopi.tap_on("Herunterfahren");
    infopi.tap_on("OK");
    // what main.rs does when systemctl fails
    infopi.window().set_shutting_down(false);
    assert!(!infopi.has("Fährt herunter …"));
    assert!(infopi.has("2. Stunde: Vertretung"));
}
