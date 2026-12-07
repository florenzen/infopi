// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::fs;
use std::path::Path;

use infokiosk_display::backlight::{Backlight, SysfsBacklight};
use tempfile::TempDir;

fn device(class: &Path, name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let dir = class.join(name);
    fs::create_dir_all(&dir).unwrap();
    for (file, content) in files {
        fs::write(dir.join(file), content).unwrap();
    }
    dir
}

fn read(dir: &Path, file: &str) -> String {
    fs::read_to_string(dir.join(file)).unwrap()
}

#[test]
fn uses_bl_power_when_there() {
    let class = TempDir::new().unwrap();
    let dir = device(
        class.path(),
        "10-0045",
        &[("bl_power", "0\n"), ("brightness", "200\n")],
    );
    let mut backlight = SysfsBacklight::open(&dir).unwrap();

    backlight.set_on(false).unwrap();
    assert_eq!(read(&dir, "bl_power"), "4");
    backlight.set_on(true).unwrap();
    assert_eq!(read(&dir, "bl_power"), "0");
    assert_eq!(read(&dir, "brightness"), "200\n", "untouched");
}

#[test]
fn restores_the_brightness_otherwise() {
    let class = TempDir::new().unwrap();
    let dir = device(
        class.path(),
        "rpi_backlight",
        &[("brightness", "120\n"), ("max_brightness", "255\n")],
    );
    let mut backlight = SysfsBacklight::open(&dir).unwrap();

    backlight.set_on(true).unwrap();
    assert_eq!(read(&dir, "brightness"), "120\n", "already on, kept");

    backlight.set_on(false).unwrap();
    backlight.set_on(false).unwrap();
    assert_eq!(read(&dir, "brightness"), "0");
    backlight.set_on(true).unwrap();
    assert_eq!(read(&dir, "brightness"), "120");
}

#[test]
fn switches_on_to_the_maximum_after_a_crash_while_off() {
    let class = TempDir::new().unwrap();
    let dir = device(
        class.path(),
        "rpi_backlight",
        &[("brightness", "0\n"), ("max_brightness", "255\n")],
    );
    SysfsBacklight::open(&dir).unwrap().set_on(true).unwrap();
    assert_eq!(read(&dir, "brightness"), "255");
}

#[test]
fn finds_the_first_device() {
    let class = TempDir::new().unwrap();
    assert!(
        SysfsBacklight::find(&class.path().join("missing"))
            .unwrap()
            .is_none()
    );
    assert!(SysfsBacklight::find(class.path()).unwrap().is_none());

    device(class.path(), "b", &[("brightness", "1")]);
    device(class.path(), "a", &[("bl_power", "0")]);
    let found = SysfsBacklight::find(class.path()).unwrap().unwrap();
    assert_eq!(found.dir(), class.path().join("a"));

    let empty = device(class.path(), "c", &[]);
    assert!(SysfsBacklight::open(empty).is_err());
}
