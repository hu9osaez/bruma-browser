# Hemoglobin where it is at home, with two engines beside it as the measure. Nothing here has a graphics card.
FROM debian:sid-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates xvfb nodejs chromium chromium-driver webkitgtk-webdriver \
  libwebkitgtk-6.0-4 fonts-liberation2 fonts-dejavu-core fonts-noto-color-emoji dbus-x11 procps xauth && rm -rf /var/lib/apt/lists/*
RUN useradd -m bench
