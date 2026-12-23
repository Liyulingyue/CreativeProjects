#!/usr/bin/env bash
# Put the build environment back on the machine.
#
# The copy kept by deploy/save-images.sh comes back here, without the
# network and without the proxy: the compiler and the three base images
# are loaded straight from the archive on the disk.
#
#   ./deploy/restore-images.sh
set -euo pipefail

STORE="${IMAGE_STORE:-/opt/sfm-build}"
ARCHIVE="$STORE/build-images.tar.gz"

SUDO=""
if [ "$(id -u)" != "0" ]; then
  SUDO="sudo"
fi

log() { printf '\033[1m==>\033[0m %s\n' "$*"; }

if [ ! -f "$ARCHIVE" ]; then
  echo "没有存档：$ARCHIVE" >&2
  echo "（这个机器上还没存过，或者存到了别的地方：IMAGE_STORE）" >&2
  exit 1
fi

log "取回 $ARCHIVE"
# The archive belongs to root, so the whole pipe runs as root.
$SUDO bash -c "gzip -dc '$ARCHIVE' | docker load"

log "好了"
$SUDO docker images --format '  {{.Repository}}:{{.Tag}} {{.Size}}' \
  | grep -E "sfm-rs:build|rust:1.92-bookworm|node:20-alpine|debian:bookworm-slim" || true
