# list the available recipes
default:
    @just --list

# run the server
server:
    cargo run -p infokiosk-server

# run the display client in the virtual desktop, with a D-Bus session for winit's settings lookup
display:
    dbus-run-session -- cargo run -p infokiosk-display

# run server and display client together, Ctrl+C stops both
dev:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build -p infokiosk-server -p infokiosk-display
    trap 'kill 0' EXIT
    cargo run -q -p infokiosk-server &
    dbus-run-session -- cargo run -q -p infokiosk-display

# run all tests
test:
    cargo test --workspace

# check formatting and run clippy
lint:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings

# format all Rust code
fmt:
    cargo fmt --all

# build release binaries for this machine, target presets come in step 16
build:
    cargo build --release --workspace
