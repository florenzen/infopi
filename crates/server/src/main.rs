fn main() {
    println!(
        "infokiosk-server {} (display protocol v{})",
        env!("CARGO_PKG_VERSION"),
        infokiosk_protocol::PROTOCOL_VERSION
    );
}
