// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod common;

use std::time::Duration;

use common::{Kiosk, center, line, snapshot, wait};
use infokiosk_protocol::{DisplayEvent, Layout};

const TIMEOUT: Duration = Duration::from_secs(300);
const MS: Duration = Duration::from_millis(1);

fn kiosk() -> Kiosk {
    let kiosk = Kiosk::with_snapshot(snapshot());
    assert_eq!(snapshot().settings.blank_timeout_seconds, 300);
    assert_eq!(kiosk.backlight.take(), [true], "switched on at startup");
    kiosk
}

#[test]
fn blanks_exactly_at_the_timeout() {
    let kiosk = kiosk();

    wait(TIMEOUT - MS);
    assert!(!kiosk.window().get_blanked());
    assert!(kiosk.backlight.take().is_empty());

    wait(MS);
    assert!(kiosk.window().get_blanked());
    wait(MS);
    assert_eq!(kiosk.backlight.take(), [false]);
}

#[test]
fn touches_reset_the_idle_timer() {
    let kiosk = kiosk();

    wait(TIMEOUT - Duration::from_secs(10));
    kiosk.tap_on("14:05");
    wait(TIMEOUT - Duration::from_secs(10));
    assert!(!kiosk.window().get_blanked(), "a tap");

    // the same spot again: only the touch's exit event tells it apart from no touch
    kiosk.tap_on("14:05");
    wait(TIMEOUT - Duration::from_secs(10));
    assert!(!kiosk.window().get_blanked(), "a tap on the same spot");

    // taken by the page's Flickable, not by any TouchArea
    kiosk.drag((640., 600.), (640., 400.));
    wait(TIMEOUT - Duration::from_secs(10));
    assert!(!kiosk.window().get_blanked(), "a scroll");

    kiosk.swipe_left();
    wait(TIMEOUT - Duration::from_secs(10));
    assert!(!kiosk.window().get_blanked(), "a swipe");

    wait(Duration::from_secs(10));
    assert!(kiosk.window().get_blanked());
}

#[test]
fn the_blank_button_blanks_at_once() {
    let kiosk = kiosk();
    kiosk.tap_on("Bildschirm aus");
    assert!(kiosk.window().get_blanked());
    assert_eq!(kiosk.backlight.take(), [false]);
}

#[test]
fn the_waking_tap_does_nothing_else() {
    let kiosk = kiosk();
    let row = center(&kiosk.find("Meldung 2"));
    kiosk.tap_on("Bildschirm aus");
    kiosk.backlight.take();

    kiosk.tap(row);
    assert!(!kiosk.window().get_blanked());
    assert!(!kiosk.window().get_detail_open());
    assert_eq!(kiosk.backlight.take(), [true]);

    kiosk.tap(row);
    assert!(kiosk.window().get_detail_open(), "the next tap works");

    // the idle timer starts again after waking
    wait(TIMEOUT);
    assert!(kiosk.window().get_blanked());
}

#[test]
fn the_timeout_follows_the_settings() {
    let mut kiosk = kiosk();
    let mut settings = snapshot().settings;
    settings.blank_timeout_seconds = 60;
    kiosk.event(DisplayEvent::SettingsChanged(settings));

    wait(Duration::from_secs(60));
    assert!(kiosk.window().get_blanked());
}

#[test]
fn never_blanks_before_the_first_snapshot() {
    let kiosk = Kiosk::new();
    wait(Duration::from_secs(86_400));
    assert!(!kiosk.window().get_blanked());
}

#[test]
fn updates_wait_until_waking() {
    let mut kiosk = kiosk();
    kiosk.tap_on("Bildschirm aus");

    let mut clock = snapshot().pages[0].panes[0].clone();
    clock.layout = Layout::Text {
        lines: vec![line("14:06"), line("Mo., 2. März")],
    };
    kiosk.event(DisplayEvent::PaneUpdated(clock));
    assert!(kiosk.has("14:05"), "not drawn while blank");

    kiosk.tap((640., 400.));
    assert!(kiosk.has("14:06"));
    assert!(!kiosk.has("14:05"));
}
