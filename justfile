# list the available recipes
default:
    @just --list

# config, token and cache of the dev server, instead of /var/lib/infopi
data_dir := ".dev/data"
# the dev server binds its own port, port 81 needs privileges
server_url := "http://127.0.0.1:8081"
display_args := "--server " + server_url + " --token-file " + data_dir + "/display-token"
# for hosts without infopi_target in the inventory, like the test VM, which runs on this machine
native_target := arch() + "-unknown-linux-gnu"
# a host's target from the inventory, for `shell(host_target, justfile_directory(), host, native_target)`
host_target := 't=$(ansible-inventory -i "$1/ansible/inventory.yml" --host "$2" | jq -r ".infopi_target // empty"); echo "${t:-$3}"'
# Debian Trixie's, on the Pi and the test VM
GLIBC_MAX := "2.41"
translations := "crates/display/ui/translations/*/LC_MESSAGES/infopi-display.po"
# `just web` serves the app from there and proxies the API, so the server must accept its requests
server_args := "serve --dev --data-dir " + data_dir + " --allowed-origin http://localhost:8080,http://127.0.0.1:8080"

# run the server, with a self-signed certificate for the admin app on https://127.0.0.1:8443
server: web-build
    mkdir -p {{ data_dir }}
    cargo run -p infopi-server -- {{ server_args }}

# manage the dev server's admin users, like `just user add admin` or `just user list`
user *args:
    mkdir -p {{ data_dir }}
    cargo run -q -p infopi-server -- user --data-dir {{ data_dir }} {{ args }}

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
    SLINT_LIVE_PREVIEW=1 dbus-run-session -- cargo run -p infopi-display --features live-preview -- {{ display_args }}

# run server and display client together, Ctrl+C stops both
dev:
    #!/usr/bin/env bash
    set -euo pipefail
    (cd crates/web && trunk build)
    cargo build -p infopi-server
    SLINT_LIVE_PREVIEW=1 cargo build -p infopi-display --features live-preview
    trap 'kill 0' EXIT
    mkdir -p {{ data_dir }}
    cargo run -q -p infopi-server -- {{ server_args }} &
    SLINT_LIVE_PREVIEW=1 dbus-run-session -- cargo run -q -p infopi-display --features live-preview -- {{ display_args }}

# show what the display client receives, live
events:
    curl -sSN -H "Authorization: Bearer $(cat {{ data_dir }}/display-token)" {{ server_url }}/api/v1/display/events \
        | jq --unbuffered -rnR 'inputs | if startswith("event: ") then "── \(.[7:])" elif startswith("data: ") then .[6:] | fromjson else empty end'

# run all tests; with UPDATE_SCREENSHOTS=1 the client's reference screenshots are rewritten
test:
    cargo test --workspace

# run the browser tests against a server of their own, with a fresh data directory in target/
e2e *args: web-build
    cargo build -p infopi-server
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

# build both release binaries into dist/<target>/; the server embeds the web app, so that comes first
build target=native_target:
    #!/usr/bin/env bash
    set -euo pipefail
    (cd crates/web && trunk build --release --cargo-profile wasm-release --dist {{ justfile_directory() }}/target/web-dist)
    # only changed files: the release server embeds them and would recompile for new timestamps alone
    rsync --recursive --checksum --delete --exclude .trunk-lock target/web-dist/ crates/web/dist/
    # a release tag like v1.2.0 shows as 1.2.0, without tags it's the commit hash
    version=$(git describe --tags --always --dirty | sed 's/^v//')
    INFOPI_VERSION=$version cargo build --release --target {{ target }} \
        -p infopi-server -p infopi-display
    out=dist/{{ target }}
    mkdir -p "$out"
    for bin in infopi-server infopi-display; do
        cp target/{{ target }}/release/$bin "$out/"
        # a newer glibc symbol would fail at startup on the host; readelf, unlike objdump, reads
        # binaries of every architecture
        needed=$(readelf --dyn-syms -W "$out/$bin" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1)
        if [ "$(printf '%s\n' "$needed" {{ GLIBC_MAX }} | sort -V | tail -1)" != {{ GLIBC_MAX }} ]; then
            echo "$bin needs glibc $needed, the target has {{ GLIBC_MAX }}" >&2
            exit 1
        fi
        echo "$out/$bin: $(du -h "$out/$bin" | cut -f1), glibc $needed"
    done
    echo "version $version"

# create the local CA in ~/.infopi-ca on the Mac and issue the server certificates
[working-directory('ansible')]
ca:
    ansible-playbook ca.yml

# set up a fresh host from the inventory, like `just site infopi-vm`
[working-directory('ansible')]
site host: (build shell(host_target, justfile_directory(), host, native_target))
    # localhost: the limit would skip the CA play, and with it new or renewed server certificates
    ansible-playbook site.yml --limit {{ host }},localhost

# install the binaries from dist/ on a host, rolling back if they don't come up
[working-directory('ansible')]
deploy host: (build shell(host_target, justfile_directory(), host, native_target))
    ansible-playbook deploy.yml --limit {{ host }}

# set a new random password for an admin who is locked out
[working-directory('ansible')]
reset-password host user="admin":
    ansible-playbook reset-password.yml --limit {{ host }} -e user={{ user }}
