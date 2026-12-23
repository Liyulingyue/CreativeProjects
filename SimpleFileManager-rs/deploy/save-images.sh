#!/usr/bin/env bash
# Keep a copy of the build environment on this machine.
#
# The build runs in Docker, and Docker's world is disposable: a
# `docker image prune -a` takes the compiler away, and the next build
# has to pull it back over a proxy that may not be there.  This puts a
# copy on the disk where it does not move, so the build can always be
# put back together without the network.
#
# What is kept: the compiler image the build produces, and the three
# base images the Dockerfile builds it from.  They are saved together
# in one tar, so the layers they share are stored once.
#
#   ./deploy/save-images.sh          # save what is on the machine
#   ./deploy/restore-images.sh       # put it back
set -euo pipefail

# Where the copies live.  Root-owned: they are the machine's, not a
# user's.
STORE="${IMAGE_STORE:-/opt/sfm-build}"
ARCHIVE="$STORE/build-images.tar.gz"
MANIFEST="$STORE/manifest.txt"

# The images the build needs.  sfm-rs:build is the output of the build
# stage: it holds the compiled binary, so it alone is enough to put a
# working service on the machine without building anything.
IMAGES=(
  "sfm-rs:build"
  "rust:1.92-bookworm"
  "node:20-alpine"
  "debian:bookworm-slim"
)

SUDO=""
if [ "$(id -u)" != "0" ]; then
  SUDO="sudo"
fi

log() { printf '\033[1m==>\033[0m %s\n' "$*"; }

log "把编译环境存到 $STORE"
$SUDO mkdir -p "$STORE"

# A base image that is not on the machine cannot be saved, and a build
# that has to pull it cannot run offline either.  Pull what is missing
# now, while the network is there.
for image in "${IMAGES[@]}"; do
  if ! $SUDO docker image inspect "$image" >/dev/null 2>&1; then
    echo "  拉 $image"
    $SUDO docker pull "$image"
  fi
done

log "打包（层是共享的，只存一份）"
# The archive is written by the user and then moved into place: the
# store belongs to root, and the pipe has to run where the file can be
# read from.
TMP="$(mktemp -d)/build-images.tar.gz"
$SUDO docker save "${IMAGES[@]}" | gzip -1 > "$TMP"
$SUDO mv "$TMP" "$ARCHIVE"
rm -rf "$(dirname "$TMP")"

{
  echo "# 编译环境的存档，存于 $(date '+%Y-%m-%d %H:%M')"
  echo "# 用 deploy/restore-images.sh 取回"
  $SUDO docker images --format '{{.Repository}}:{{.Tag}} {{.ID}} {{.Size}}' | grep -E "sfm-rs:build|rust:1.92-bookworm|node:20-alpine|debian:bookworm-slim" || true
} | $SUDO tee "$MANIFEST" >/dev/null

log "好了"
ls -lh "$ARCHIVE" | awk '{print "  "$5"  "$9}'
echo "  清单: $MANIFEST"
