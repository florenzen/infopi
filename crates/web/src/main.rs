// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(infokiosk_web::app::App);
}
