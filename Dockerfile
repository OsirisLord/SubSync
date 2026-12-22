# SubSync desktop GUI container (Slint + noVNC).
# Builds the pure-Rust desktop binary and exposes it through Xvfb + x11vnc + noVNC.
# Access the GUI at http://localhost:6080 after `docker compose up --build -d`.

# --- Builder stage ---
FROM rust:1-bookworm AS builder

WORKDIR /src

RUN apt-get update && apt-get install -y --no-install-recommends \
        pkg-config \
        libxkbcommon-dev \
        libx11-dev \
        libxcb1-dev \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY apps ./apps

RUN cargo build --release --locked -p subsync-desktop -p subsync-cli

# --- Runtime stage ---
FROM debian:bookworm-slim

ENV DEBIAN_FRONTEND=noninteractive \
    DISPLAY=:0

RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates \
        ffmpeg \
        dbus-x11 \
        fluxbox \
        fonts-dejavu-core \
        libegl1 \
        libfontconfig1 \
        libgl1 \
        libx11-6 \
        libx11-xcb1 \
        libxcb-cursor0 \
        libxcb-icccm4 \
        libxcb-image0 \
        libxcb-keysyms1 \
        libxcb-randr0 \
        libxcb-render-util0 \
        libxcb-shape0 \
        libxcb-xkb1 \
        libxkbcommon-x11-0 \
        libxkbcommon0 \
        novnc \
        supervisor \
        websockify \
        x11vnc \
        xvfb \
        xdg-desktop-portal \
        xdg-desktop-portal-gtk \
    && rm -rf /var/lib/apt/lists/*

COPY docker/supervisord.conf /etc/supervisor/conf.d/supervisord.conf
COPY docker/start.sh /start.sh
RUN chmod +x /start.sh && \
    ln -sf /usr/share/novnc/vnc.html /usr/share/novnc/index.html

COPY --from=builder /src/target/release/subsync-desktop /usr/local/bin/subsync-desktop
COPY --from=builder /src/target/release/subsync-cli /usr/local/bin/subsync-cli
RUN mkdir -p /usr/local/bin/resources/alass-bin
COPY resources/alass-bin/alass-linux64 /usr/local/bin/resources/alass-bin/alass-linux64

RUN useradd -ms /bin/bash subsync && \
    mkdir -p /data /home/subsync/Desktop && \
    chown -R subsync:subsync /data /home/subsync

WORKDIR /data
VOLUME ["/data"]

EXPOSE 5900 6080

ENTRYPOINT ["/start.sh"]
