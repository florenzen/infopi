// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod common;

use std::time::Duration;

use common::{InfoPi, center, line, snapshot, wait};
use infopi_protocol::{DisplayEvent, Layout};

const TIMEOUT: Duration = Duration::from_secs(300);
const MS: Duration = Duration::from_millis(1);

fn infopi() -> InfoPi {
    let infopi = InfoPi::with_snapshot(snapshot());
    assert_eq!(snapshot().settings.blank_timeout_seconds, 300);
    assert_eq!(infopi.backlight.take(), [true], "switched on at startup");
    infopi
}

#[test]
fn blanks_exactly_at_the_timeout() {
    let infopi = infopi();

    wait(TIMEOUT - MS);
    assert!(!infopi.window().get_blanked());
    assert!(infopi.backlight.take().is_empty());

    wait(MS);
    assert!(infopi.window().get_blanked());
    wait(MS);
    assert_eq!(infopi.backlight.take(), [false]);
}

#[test]
fn touches_reset_the_idle_timer() {
    let infopi = infopi();

    wait(TIMEOUT - Duration::from_secs(10));
    infopi.tap_on("14:05");
    wait(TIMEOUT - Duration::from_secs(10));
    assert!(!infopi.window().get_blanked(), "a tap");

    // the same spot again: only the touch's exit event tells it apart from no touch
    infopi.tap_on("14:05");
    wait(TIMEOUT - Duration::from_secs(10));
    assert!(!infopi.window().get_blanked(), "a tap on the same spot");

    // taken by the page's Flickable, not by any TouchArea
    infopi.drag((640., 600.), (640., 400.));
    wait(TIMEOUT - Duration::from_secs(10));
    assert!(!infopi.window().get_blanked(), "a scroll");

    infopi.swipe_left();
    wait(TIMEOUT - Duration::from_secs(10));
    assert!(!infopi.window().get_blanked(), "a swipe");

    wait(Duration::from_secs(10));
    assert!(infopi.window().get_blanked());
}

#[test]
fn the_blank_button_blanks_at_once() {
    let infopi = infopi();
    infopi.tap_on("Bildschirm aus");
    assert!(infopi.window().get_blanked());
    assert_eq!(infopi.backlight.take(), [false]);
}

#[test]
fn the_waking_tap_does_nothing_else() {
    let infopi = infopi();
    let row = center(&infopi.find("2. Stunde: Vertretung"));
    infopi.tap_on("Bildschirm aus");
    infopi.backlight.take();

    infopi.tap(row);
    assert!(!infopi.window().get_blanked());
    assert!(!infopi.window().get_detail_open());
    assert_eq!(infopi.backlight.take(), [true]);

    infopi.tap(row);
    assert!(infopi.window().get_detail_open(), "the next tap works");

    // the idle timer starts again after waking
    wait(TIMEOUT);
    assert!(infopi.window().get_blanked());
}

#[test]
fn the_timeout_follows_the_settings() {
    let mut infopi = infopi();
    let mut settings = snapshot().settings;
    settings.blank_timeout_seconds = 60;
    infopi.event(DisplayEvent::SettingsChanged(settings));

    wait(Duration::from_secs(60));
    assert!(infopi.window().get_blanked());
}

#[test]
fn never_blanks_before_the_first_snapshot() {
    let infopi = InfoPi::new();
    wait(Duration::from_secs(86_400));
    assert!(!infopi.window().get_blanked());
}

#[test]
fn updates_wait_until_waking() {
    let mut infopi = infopi();
    infopi.tap_on("Bildschirm aus");

    let mut clock = snapshot().pages[0].panes[0].clone();
    clock.layout = Layout::Text {
        lines: vec![line("14:06"), line("Mo., 2. März")],
    };
    infopi.event(DisplayEvent::PaneUpdated(clock));
    assert!(infopi.has("14:05"), "not drawn while blank");

    infopi.tap((640., 400.));
    assert!(infopi.has("14:06"));
    assert!(!infopi.has("14:05"));
}
