#!/usr/bin/env bash
# Debian 13 (trixie), x86_64. Run as root in a clean build environment.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update
apt-get install -y --no-install-recommends \
  ca-certificates curl git tar xz-utils unzip file build-essential binutils \
  clang libclang-dev cmake ninja-build pkg-config python3 libfontconfig-dev \
  libfreetype-dev libdav1d-dev libssl-dev libudev-dev libegl1-mesa-dev libgl1-mesa-dev \
  libxkbcommon-dev libxkbcommon-x11-0 libxcursor1 libxi6 libxrandr2 libx11-xcb1 \
  libwayland-client0 libgl1-mesa-dri libvulkan1 mesa-vulkan-drivers \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad \
  gstreamer1.0-libav gstreamer1.0-gl gstreamer1.0-nice gstreamer1.0-tools \
  fonts-noto-cjk fonts-dejavu-core fonts-liberation xdg-utils
if [[ ${1:-} == --tests ]]; then
  apt-get install -y --no-install-recommends \
    ffmpeg xvfb xauth xdotool x11-xserver-utils imagemagick dbus-x11 nodejs python3-tk python3-venv python3-pil
fi
