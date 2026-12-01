ARG VARIANT=bookworm
FROM mcr.microsoft.com/devcontainers/rust:1-${VARIANT}

# build libs for the Slint KMS backend, plus X11/Mesa/font runtime for the virtual desktop
RUN apt-get update \
    && export DEBIAN_FRONTEND=noninteractive \
    && apt-get install -y --no-install-recommends \
        pkg-config \
        python3-venv \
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

ENV VIRTUAL_ENV=/opt/venv
ENV PATH=${VIRTUAL_ENV}/bin:${PATH}
COPY requirements-dev.txt /tmp/requirements-dev.txt
RUN python3 -m venv ${VIRTUAL_ENV} \
    && ${VIRTUAL_ENV}/bin/pip install --no-cache-dir -r /tmp/requirements-dev.txt \
    && rm /tmp/requirements-dev.txt \
    && chown -R vscode:vscode ${VIRTUAL_ENV}

# Zig comes from requirements-dev.txt; slint-lsp only serves as formatter, so no preview UI
RUN cargo install --locked just@1.59.0 bacon@3.26.0 cargo-zigbuild@0.24.1 taplo-cli@0.10.0 \
    && cargo install --locked --no-default-features slint-lsp@1.19.0 \
    && rm -rf /usr/local/cargo/registry /usr/local/cargo/git

RUN mkdir -p /usr/local/cargo/registry /usr/local/cargo/git \
    && chown -R vscode:rustlang /usr/local/cargo/registry /usr/local/cargo/git

# vscode user, uid 1000 in the devcontainers base image
USER 1000
