ARG VARIANT=trixie
FROM mcr.microsoft.com/devcontainers/rust:2-${VARIANT}

# build libs for the Slint KMS backend, plus X11/Mesa/font runtime for the virtual desktop
RUN apt-get update \
    && export DEBIAN_FRONTEND=noninteractive \
    && apt-get install -y --no-install-recommends \
        pkg-config \
        python3-venv \
        jq \
        rsync \
        gettext \
        libinput-dev \
        libudev-dev \
        libgbm-dev \
        libdrm-dev \
        libxkbcommon-dev \
        libfontconfig-dev \
        libxkbcommon-x11-0 \
        libegl1 \
        libgl1-mesa-dri \
        fonts-dejavu-core \
    && apt-get clean \
    && rm -rf /var/lib/apt/lists/*

# on x64 hosts, the Pi's binaries are cross-compiled: C toolchain, the libraries the display
# client links against, and x11 like natively, whose build scripts ask pkg-config for it
RUN if [ "$(dpkg --print-architecture)" = amd64 ]; then \
        dpkg --add-architecture arm64 \
            && apt-get update \
            && export DEBIAN_FRONTEND=noninteractive \
            && apt-get install -y --no-install-recommends \
                crossbuild-essential-arm64 \
                libinput-dev:arm64 \
                libudev-dev:arm64 \
                libgbm-dev:arm64 \
                libxkbcommon-dev:arm64 \
                libfontconfig-dev:arm64 \
                libx11-dev:arm64 \
            && apt-get clean \
            && rm -rf /var/lib/apt/lists/* \
            && rustup target add aarch64-unknown-linux-gnu; \
    fi

ENV VIRTUAL_ENV=/opt/venv
ENV PATH=${VIRTUAL_ENV}/bin:${PATH}
COPY requirements-dev.txt /tmp/requirements-dev.txt
COPY ansible/requirements.yml /tmp/ansible-requirements.yml
# collections system-wide, where ansible and ansible-lint find them for every user
RUN python3 -m venv ${VIRTUAL_ENV} \
    && ${VIRTUAL_ENV}/bin/pip install --no-cache-dir -r /tmp/requirements-dev.txt \
    && ${VIRTUAL_ENV}/bin/ansible-galaxy collection install \
        -p /usr/share/ansible/collections -r /tmp/ansible-requirements.yml \
    && rm /tmp/requirements-dev.txt /tmp/ansible-requirements.yml \
    && chown -R vscode:vscode ${VIRTUAL_ENV}

# slint-lsp only serves as formatter, so no preview UI;
# cargo's root-owned bookkeeping files would block cargo install as vscode later
RUN cargo install --locked just@1.59.0 just-lsp@0.11.2 bacon@3.26.0 taplo-cli@0.10.0 \
    && cargo install --locked --no-default-features slint-lsp@1.19.0 \
    && cargo install --locked slint-tr-extractor@1.19.0 \
    && cargo install --locked trunk@0.22.2 leptosfmt@0.1.34 \
    && rustup target add wasm32-unknown-unknown \
    && rm -rf /usr/local/cargo/registry /usr/local/cargo/git \
        /usr/local/cargo/.package-cache* /usr/local/cargo/.global-cache \
    && chown vscode:rustlang /usr/local/cargo/.crates.toml /usr/local/cargo/.crates2.json

RUN mkdir -p /usr/local/cargo/registry /usr/local/cargo/git \
    && chown -R vscode:rustlang /usr/local/cargo/registry /usr/local/cargo/git

# volume mount points must exist with the right owner, Docker would create them as root
RUN mkdir -p /home/vscode/.claude /home/vscode/infopi-ca \
    && chown vscode:vscode /home/vscode/.claude /home/vscode/infopi-ca

# the user Raspberry Pi Imager sets up, also in ansible/inventory.yml
RUN printf 'Host infopi infopi.local\n    User pi\n' > /etc/ssh/ssh_config.d/infopi.conf

# vscode user, uid 1000 in the devcontainers base image
USER 1000
