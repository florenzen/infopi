// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::io;
use std::process::Command;

/// Asks systemd to power off. As an unprivileged user that goes through logind, which
/// allows it when a polkit rule does; Ansible installs one for the client's user.
pub fn power_off(enabled: bool) -> io::Result<()> {
    if !enabled {
        return Err(io::Error::other(
            "powering off is turned off, see --power-off",
        ));
    }
    let status = Command::new("systemctl").arg("poweroff").status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("systemctl poweroff: {status}")))
    }
}
