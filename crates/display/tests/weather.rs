// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The weather pane: today and the week, warnings and details.

mod common;

use std::time::Duration;

use common::{Kiosk, wait, weather_snapshot};

#[test]
fn today_with_the_coming_hours() {
    let kiosk = Kiosk::with_snapshot(weather_snapshot());
    assert!(kiosk.has("Alexanderplatz, Berlin"));
    assert!(kiosk.has("gefühlt −2°"));
    assert!(kiosk.has("Böen 27 km/h"));
    assert!(kiosk.has("21:00"));
    assert!(!kiosk.has("Mi. 9."));
}

#[test]
fn the_hours_swipe_sideways() {
    let kiosk = Kiosk::with_snapshot(weather_snapshot());
    assert!(!kiosk.has("20:00"));
    kiosk.drag((1100., 560.), (200., 560.));
    assert!(kiosk.has("20:00"));
    assert!(!kiosk.has("21:00"));
}

#[test]
fn the_week_until_it_goes_back_to_today() {
    let kiosk = Kiosk::with_snapshot(weather_snapshot());
    kiosk.tap_on("7 Tage");
    assert!(kiosk.has("Mi. 9. Leichte Regenschauer 7° 0°"));
    assert!(!kiosk.has("gefühlt −2°"));

    kiosk.tap_on("Morgen Leichter Regen 6° 1°");
    assert!(kiosk.window().get_detail_open());
    assert!(kiosk.has("Wind aus West bis 17 km/h, Böen bis 37 km/h"));
    kiosk.tap_on("Schließen");

    wait(Duration::from_secs(121));
    assert!(kiosk.has("gefühlt −2°"));
}

#[test]
fn warnings_on_top_with_their_details() {
    let kiosk = Kiosk::with_snapshot(weather_snapshot());
    kiosk.tap_on("Amtliche WARNUNG vor FROST bis morgen, 10:00");
    assert!(kiosk.window().get_detail_open());
    kiosk.tap_on("Schließen");

    // in the week view too
    kiosk.tap_on("7 Tage");
    kiosk
        .tap_on("VORABINFORMATION UNWETTER vor GLATTEIS morgen, 08:00 bis Mi., 9. Dezember, 00:00");
    assert!(kiosk.has("Regen sorgt auf gefrorenen Böden gebietsweise für Glatteis."));
}
