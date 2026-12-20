// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The weather pane: today and the week, warnings and details.

mod common;

use std::time::Duration;

use common::{InfoPi, wait, weather_snapshot};

#[test]
fn today_with_the_coming_hours() {
    let infopi = InfoPi::with_snapshot(weather_snapshot());
    assert!(infopi.has("Alexanderplatz, Berlin"));
    assert!(infopi.has("gefühlt −2°"));
    assert!(infopi.has("Böen 27 km/h"));
    assert!(infopi.has("21:00"));
    assert!(!infopi.has("Mi. 9."));
}

#[test]
fn the_hours_swipe_sideways() {
    let infopi = InfoPi::with_snapshot(weather_snapshot());
    assert!(!infopi.has("20:00"));
    infopi.drag((1100., 560.), (200., 560.));
    assert!(infopi.has("20:00"));
    assert!(!infopi.has("21:00"));
}

#[test]
fn the_week_until_it_goes_back_to_today() {
    let infopi = InfoPi::with_snapshot(weather_snapshot());
    infopi.tap_on("7 Tage");
    assert!(infopi.has("Mi. 9. Leichte Regenschauer 7° 0°"));
    assert!(!infopi.has("gefühlt −2°"));

    infopi.tap_on("Morgen Leichter Regen 6° 1°");
    assert!(infopi.window().get_detail_open());
    assert!(infopi.has("Wind aus West bis 17 km/h, Böen bis 37 km/h"));
    infopi.tap_on("Schließen");

    wait(Duration::from_secs(121));
    assert!(infopi.has("gefühlt −2°"));
}

#[test]
fn warnings_on_top_with_their_details() {
    let infopi = InfoPi::with_snapshot(weather_snapshot());
    infopi.tap_on("Amtliche WARNUNG vor FROST bis morgen, 10:00");
    assert!(infopi.window().get_detail_open());
    infopi.tap_on("Schließen");

    // in the week view too
    infopi.tap_on("7 Tage");
    infopi
        .tap_on("VORABINFORMATION UNWETTER vor GLATTEIS morgen, 08:00 bis Mi., 9. Dezember, 00:00");
    assert!(infopi.has("Regen sorgt auf gefrorenen Böden gebietsweise für Glatteis."));
}
