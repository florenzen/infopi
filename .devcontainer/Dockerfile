ARG VARIANT=bookworm
FROM mcr.microsoft.com/devcontainers/rust:1-${VARIANT}

RUN apt-get update \
    && export DEBIAN_FRONTEND=noninteractive \
    && apt-get install -y --no-install-recommends \
        pkg-config \
        libssl-dev \
        python3-venv \
    && apt-get clean \
    && rm -rf /var/lib/apt/lists/*

ENV VIRTUAL_ENV=/opt/venv
ENV PATH=${VIRTUAL_ENV}/bin:${PATH}
COPY requirements-dev.txt /tmp/requirements-dev.txt
RUN python3 -m venv ${VIRTUAL_ENV} \
    && ${VIRTUAL_ENV}/bin/pip install --no-cache-dir -r /tmp/requirements-dev.txt \
    && rm /tmp/requirements-dev.txt \
    && chown -R vscode:vscode ${VIRTUAL_ENV}

RUN mkdir -p /usr/local/cargo/registry /usr/local/cargo/git \
    && chown -R vscode:rustlang /usr/local/cargo/registry /usr/local/cargo/git

# vscode user (uid 1000 in the devcontainers base image)
USER 1000
