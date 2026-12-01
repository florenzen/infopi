slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let window = MainWindow::new()?;
    window.set_version(
        format!(
            "{} (protocol v{})",
            env!("CARGO_PKG_VERSION"),
            infokiosk_protocol::PROTOCOL_VERSION
        )
        .into(),
    );
    window.window().set_fullscreen(true);
    window.run()
}
