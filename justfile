# list the available recipes
default:
    @just --list

# config, token and cache of the dev server, instead of /var/lib/infokiosk
data_dir := ".dev/data"
# the dev server binds its own port, port 81 needs privileges
server_url := "http://127.0.0.1:8081"
display_args := "--server " + server_url + " --token-file " + data_dir + "/display-token"
translations := "crates/display/ui/translations/*/LC_MESSAGES/infokiosk-display.po"
# `just web` serves the app from there and proxies the API, so the server must accept its requests
server_args := "serve --dev --data-dir " + data_dir + " --allowed-origin http://localhost:8080,http://127.0.0.1:8080"

# run the server, with a self-signed certificate for the admin app on https://127.0.0.1:8443
server: web-build
    mkdir -p {{ data_dir }}
    cargo run -p infokiosk-server -- {{ server_args }}

# manage the dev server's admin users, like `just user add admin` or `just user list`
user *args:
    mkdir -p {{ data_dir }}
    cargo run -q -p infokiosk-server -- user --data-dir {{ data_dir }} {{ args }}

# serve the admin web app on http://127.0.0.1:8080, rebuilding on change; needs `just server` for the API
[working-directory('crates/web')]
web:
    # not into dist/, which the server serves: trunk serve adds its live-reload script there
    trunk serve --dist {{ justfile_directory() }}/target/trunk-serve

# build the admin web app into crates/web/dist, which the server serves
[working-directory('crates/web')]
web-build:
    trunk build

# run the display client in the virtual desktop, reloading .slint files on change
display:
    SLINT_LIVE_PREVIEW=1 dbus-run-session -- cargo run -p infokiosk-display --features live-preview -- {{ display_args }}

# run server and display client together, Ctrl+C stops both
dev:
    #!/usr/bin/env bash
    set -euo pipefail
    (cd crates/web && trunk build)
    cargo build -p infokiosk-server
    SLINT_LIVE_PREVIEW=1 cargo build -p infokiosk-display --features live-preview
    trap 'kill 0' EXIT
    mkdir -p {{ data_dir }}
    cargo run -q -p infokiosk-server -- {{ server_args }} &
    SLINT_LIVE_PREVIEW=1 dbus-run-session -- cargo run -q -p infokiosk-display --features live-preview -- {{ display_args }}

# show what the display client receives, live
events:
    curl -sSN -H "Authorization: Bearer $(cat {{ data_dir }}/display-token)" {{ server_url }}/api/v1/display/events \
        | jq --unbuffered -rnR 'inputs | if startswith("event: ") then "── \(.[7:])" elif startswith("data: ") then .[6:] | fromjson else empty end'

# run all tests; with UPDATE_SCREENSHOTS=1 the client's reference screenshots are rewritten
test:
    cargo test --workspace

# run the browser tests against a server of their own, with a fresh data directory in target/
e2e *args: web-build
    cargo build -p infokiosk-server
    npx playwright test {{ args }}

# add new @tr strings of the display client to its translations, after changing .slint files
tr-update:
    #!/usr/bin/env bash
    set -euo pipefail
    pot=$(mktemp --suffix .pot)
    trap 'rm -f "$pot"' EXIT
    slint-tr-extractor --no-default-translation-context -o "$pot" crates/display
    for po in {{ translations }}; do
        msgmerge --quiet --update --backup=none --no-location --no-fuzzy-matching "$po" "$pot"
        # changes on every run
        sed -i '/^"POT-Creation-Date: /d' "$po"
    done

# check that the display client's translations match its @tr strings
tr-check:
    #!/usr/bin/env bash
    set -euo pipefail
    pot=$(mktemp --suffix .pot)
    trap 'rm -f "$pot"' EXIT
    slint-tr-extractor --no-default-translation-context -o "$pot" crates/display
    for po in {{ translations }}; do
        msgfmt --check-format --check-domain -o /dev/null "$po"
        # missing or untranslated strings, then strings no longer used
        msgcmp "$po" "$pot"
        msgcmp --use-untranslated "$pot" "$po"
    done

# check formatting and run clippy
lint:
    cargo fmt --all --check
    leptosfmt --check --quiet crates/web
    cargo clippy --workspace --all-targets -- -D warnings

# format all Rust code
fmt:
    leptosfmt --quiet crates/web
    cargo fmt --all

# build release binaries for this machine; the server embeds the web app, so that comes first
build:
    cd crates/web && trunk build --release
    cargo build --release --workspace --exclude infokiosk-web
