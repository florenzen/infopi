fn main() {
    println!(
        "infokiosk-server {} (display API v{})",
        env!("CARGO_PKG_VERSION"),
        infokiosk_protocol::API_VERSION
    );
}
