#!/usr/bin/env bash
# Build the service and put it on the machine.
#
# The instance runs as a native process under systemd: the build stage of
# the Dockerfile is turned into a binary, that binary is installed at
# /opt/sfm-rs/sfm-rs, and systemd starts it.  Docker is the compiler
# here, not the deployment -- see docs/deployment.md.
#
# The build runs inside the machine's own Docker, because that is the
# only place where the toolchain is known to work.  It needs the
# network for the crates and the npm packages, so it goes through the
# proxy unless the machine can reach the registries by itself.
#
#   ./deploy/deploy.sh              # build, install, restart
#   ./deploy/deploy.sh --no-build   # install the binary that is already built
#   ./deploy/deploy.sh --no-save    # do not refresh the copy on the disk
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IMAGE="sfm-rs:build"
BINARY="/opt/sfm-rs/sfm-rs"
SERVICE="sfm-rs"
HEALTH_URL="${HEALTH_URL:-http://127.0.0.1:16084/api/health}"

# The proxy is only needed when the machine cannot reach the registries
# by itself.  Set BUILD_PROXY to empty to build without one.
BUILD_PROXY="${BUILD_PROXY:-http://<PROXY-IP>:7890}"

SUDO=""
if [ "$(id -u)" != "0" ]; then
  SUDO="sudo"
fi

log() { printf '\033[1m==>\033[0m %s\n' "$*"; }

build() {
  log "拉代码"
  git -C "$REPO" fetch -q origin
  git -C "$REPO" merge -q --ff-only origin/main
  git -C "$REPO" log --oneline -1

  log "在 Docker 里编译（这台机器上的构建才是权威）"
  local args=(--target build -t "$IMAGE")
  if [ -n "$BUILD_PROXY" ]; then
    args+=(--build-arg "HTTP_PROXY=$BUILD_PROXY" --build-arg "HTTPS_PROXY=$BUILD_PROXY")
  fi
  # The exit code matters: a build that fails quietly and installs the
  # old binary is the worst kind of failure there is.
  if ! $SUDO docker build "${args[@]}" "$REPO"; then
    echo "构建失败，没有动线上的东西。" >&2
    exit 1
  fi
}

install_binary() {
  log "取出二进制"
  local cid
  cid="$($SUDO docker create "$IMAGE" | tr -d '\r\n')"
  $SUDO docker cp "$cid:/app/sfm-rs" /tmp/sfm-rs
  $SUDO docker rm "$cid" >/dev/null

  log "装上"
  $SUDO install -m 0755 -o root -g root /tmp/sfm-rs "$BINARY"
  rm -f /tmp/sfm-rs
}

restart() {
  log "重启服务"
  $SUDO systemctl restart "$SERVICE"
  sleep 5
  if ! $SUDO systemctl is-active "$SERVICE" >/dev/null; then
    $SUDO journalctl -u "$SERVICE" -n 40 --no-pager
    exit 1
  fi
  echo "  服务状态: $($SUDO systemctl is-active "$SERVICE")"
}

health() {
  local code
  code="$(curl -s -m 15 -o /dev/null -w '%{http_code}' "$HEALTH_URL" || echo 000)"
  echo "  $HEALTH_URL -> $code"
  [ "$code" = "200" ] || { echo "健康检查没过" >&2; exit 1; }
}

BUILD=1
SAVE=1
for arg in "$@"; do
  case "$arg" in
    --no-build) BUILD=0 ;;
    --no-save) SAVE=0 ;;
  esac
done

[ "$BUILD" = "1" ] && build
install_binary
restart
health

# The copy on the disk is only worth having if it holds the binary that
# is actually running, so it is refreshed after every deployment.
if [ "$SAVE" = "1" ] && [ -x "$(dirname "${BASH_SOURCE[0]}")/save-images.sh" ] ||    [ -f "$(dirname "${BASH_SOURCE[0]}")/save-images.sh" ]; then
  log "刷新磁盘上的编译环境存档"
  bash "$(dirname "${BASH_SOURCE[0]}")/save-images.sh"
fi

log "好了"
