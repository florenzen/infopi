// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const SYSFS_CLASS: &str = "/sys/class/backlight";

pub trait Backlight {
    fn set_on(&mut self, on: bool) -> io::Result<()>;
}

/// for dev and VMs, which have no backlight
#[derive(Debug, Default)]
pub struct NoBacklight;

impl Backlight for NoBacklight {
    fn set_on(&mut self, on: bool) -> io::Result<()> {
        tracing::info!(on, "backlight (no-op)");
        Ok(())
    }
}

/// A backlight device in sysfs such as `/sys/class/backlight/10-0045`. Uses `bl_power`
/// where the driver has it, otherwise sets `brightness` to 0 and back.
#[derive(Debug)]
pub struct SysfsBacklight {
    dir: PathBuf,
    /// the brightness before switching off, restored when switching on
    saved: Option<String>,
}

impl SysfsBacklight {
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        if !dir.join("bl_power").exists() && !dir.join("brightness").exists() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} is no backlight device", dir.display()),
            ));
        }
        Ok(Self { dir, saved: None })
    }

    /// the first device in `class_dir`, usually the only one
    pub fn find(class_dir: &Path) -> io::Result<Option<Self>> {
        let mut devices = match fs::read_dir(class_dir) {
            Ok(entries) => entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<io::Result<Vec<_>>>()?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        devices.sort();
        devices.into_iter().next().map(Self::open).transpose()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

impl Backlight for SysfsBacklight {
    fn set_on(&mut self, on: bool) -> io::Result<()> {
        let bl_power = self.dir.join("bl_power");
        if bl_power.exists() {
            // FB_BLANK_UNBLANK and FB_BLANK_POWERDOWN from the kernel's fb.h
            return fs::write(bl_power, if on { "0" } else { "4" });
        }
        let brightness = self.dir.join("brightness");
        let current = fs::read_to_string(&brightness)?.trim().to_owned();
        if on {
            match self.saved.take() {
                Some(saved) => fs::write(brightness, saved),
                // e.g. at startup after a crash while blank
                None if current == "0" => fs::write(
                    brightness,
                    fs::read_to_string(self.dir.join("max_brightness"))?.trim(),
                ),
                None => Ok(()),
            }
        } else {
            // switching off twice must not save the 0
            if current != "0" {
                self.saved = Some(current);
            }
            fs::write(brightness, "0")
        }
    }
}
