#!/usr/bin/env bash
# Render the unit file and put it on the machine.
#
# The template in deploy/sfm-rs.service.in says what the service is:
# what it runs, what it may write to, and how it is kept from doing
# damage.  The paths are not in it -- they belong to the machine, and
# they change: the storage root moves when the files move to another
# disk.
#
# So the paths come from the machine: the user running the service,
# the repository, and the two roots, which the env file says.  What is
# written to /etc/systemd/system is this rendered, and nothing else
# writes it -- so the file there and the template here cannot drift
# apart without anybody noticing.
#
#   sudo bash deploy/install-unit.sh
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TEMPLATE="$REPO/deploy/sfm-rs.service.in"
UNIT_NAME="${UNIT_NAME:-sfm-rs}"
UNIT="/etc/systemd/system/${UNIT_NAME}.service"
# Writing to /etc/systemd/system needs root, so the script asks for it
# itself rather than leaving the caller to remember.  sudo sets
# SUDO_USER, which is who the service runs as.
if [ "$(id -u)" != "0" ]; then
  exec sudo --preserve-env=SFM_ENV_FILE,UNIT_NAME bash "$0" "$@"
fi

# Under sudo, $HOME is root's home, and the config lives in the home
# of the person the service runs as.
if [ -z "${SFM_ENV_FILE:-}" ] && [ -n "${SUDO_USER:-}" ]; then
  HOME="$(getent passwd "$SUDO_USER" | cut -d: -f6)"
fi
ENV_FILE="${SFM_ENV_FILE:-$HOME/.config/sfm-rs.env}"

log() { printf '\033[1m==>\033[0m %s\n' "$*"; }

# One value out of the env file.
#
# The env file is the machine's own: it says where the files are and
# where the databases are, and it is what the service reads at start.
read_env() {
  local key="$1"
  [ -f "$ENV_FILE" ] || return 0
  sed -n "s/^${key}=//p" "$ENV_FILE" | tail -1
}

# The user the service runs as: the one running this script, unless
# the machine already says otherwise.
service_user() {
  if [ -f "$UNIT" ]; then
    local existing
    existing="$(sed -n 's/^User=//p' "$UNIT" | tail -1)"
    if [ -n "$existing" ] && [ "$existing" != "{{USER}}" ]; then
      echo "$existing"
      return
    fi
  fi
  id -un
}

USER_NAME="$(service_user)"
STORAGE_ROOT="$(read_env STORAGE_PATH)"
MANAGER_DIR="$(read_env SFM_DATA_DIR)"
# 冷备目录：备份盘的挂载点。部署里没有写，就用一个不存在的路径，
# 服务便写不了任何别的地方，页面也会说这里不许冷备。
BACKUP_DIR="$(read_env SFM_BACKUP_ROOT)"
if [ -z "$BACKUP_DIR" ]; then
  BACKUP_DIR="/srv/.sfm-no-backup-root"
fi

# The management directory is where the databases are.  Left out, it
# sits inside the storage root -- which is the old way, and a bad one
# on a disk of Windows' making, where SQLite cannot lock its files.
if [ -z "$MANAGER_DIR" ]; then
  MANAGER_DIR="${STORAGE_ROOT}/.simplefilemanager"
fi

if [ -z "$STORAGE_ROOT" ]; then
  echo "读不到 STORAGE_PATH：$ENV_FILE" >&2
  exit 1
fi

log "渲染单元"
TMP="$(mktemp)"
# The separator is a pipe, because the paths may hold slashes.
sed \
  -e "s|{{REPO}}|$REPO|g" \
  -e "s|{{USER}}|$USER_NAME|g" \
  -e "s|{{ENV_FILE}}|$ENV_FILE|g" \
  -e "s|{{STORAGE_ROOT}}|$STORAGE_ROOT|g" \
  -e "s|{{MANAGER_DIR}}|$MANAGER_DIR|g" \
  -e "s|{{BACKUP_ROOT}}|$BACKUP_DIR|g" \
  "$TEMPLATE" > "$TMP.raw"

# The note that says "this is a template" is true of the template
# and not of what it turns into, so it does not come along.
sed '/^# @template-note/,/^# @end-template-note/d' "$TMP.raw" > "$TMP"
rm -f "$TMP.raw"

# A placeholder that is still there means the template and this
# script have drifted apart.  Only the settings are looked at: the
# comments are allowed to talk about the placeholders.
if grep -vE '^[[:space:]]*#' "$TMP" | grep -q '{{'; then
  echo "模板里还有没填的占位符：" >&2
  grep -nvE '^[[:space:]]*#' "$TMP" | grep '{{' >&2
  rm -f "$TMP"
  exit 1
fi

log "装到 $UNIT"
install -m 0644 "$TMP" "$UNIT"
rm -f "$TMP"
systemctl daemon-reload

echo "  用户: $USER_NAME"
echo "  仓库: $REPO"
echo "  存储根: $STORAGE_ROOT"
echo "  管理目录: $MANAGER_DIR"
echo "  冷备目录: $BACKUP_DIR"
echo
echo "  systemctl restart $UNIT_NAME 之后生效"
