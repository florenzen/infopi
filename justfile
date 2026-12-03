# list the available recipes
default:
    @just --list

# config, token and cache of the dev server, instead of /var/lib/infokiosk
data_dir := ".dev/data"

# run the server
server:
    mkdir -p {{ data_dir }}
    cargo run -p infokiosk-server -- --data-dir {{ data_dir }}

# run the display client in the virtual desktop, reloading .slint files on change
display:
    SLINT_LIVE_PREVIEW=1 dbus-run-session -- cargo run -p infokiosk-display --features live-preview

# run server and display client together, Ctrl+C stops both
dev:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build -p infokiosk-server
    SLINT_LIVE_PREVIEW=1 cargo build -p infokiosk-display --features live-preview
    trap 'kill 0' EXIT
    mkdir -p {{ data_dir }}
    cargo run -q -p infokiosk-server -- --data-dir {{ data_dir }} &
    SLINT_LIVE_PREVIEW=1 dbus-run-session -- cargo run -q -p infokiosk-display --features live-preview

# show what the display client receives, live
events:
    curl -sSN -H "Authorization: Bearer $(cat {{ data_dir }}/display-token)" http://127.0.0.1:8081/api/v1/display/events \
        | jq --unbuffered -rnR 'inputs | if startswith("event: ") then "── \(.[7:])" elif startswith("data: ") then .[6:] | fromjson else empty end'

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

# build release binaries for this machine
build:
    cargo build --release --workspace
