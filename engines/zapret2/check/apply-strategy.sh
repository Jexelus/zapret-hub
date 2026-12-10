#!/bin/sh
# Install a checked strategy into the zapret2 config and restart the service.
#
# Usage:
#   apply-strategy.sh <workdir> <id> <sandbox-engine> <install-root> \
#                     <config> <service> <system-bin-dir> [process]
#
# <workdir>/<id>.args contains one argv item per line and already points at
# <install-root>. The script copies the engine runtime there, validates the
# strategy with `nfqws2 --dry-run`, backs up the config, replaces the
# NFQWS2_OPT assignment and restarts the unit. On failure the previous config is
# restored and the service is restarted with it. When <process> is given, the
# unit must stay active and the process must be running after the restart.

set -eu

WORKDIR=$1
ID=$2
SANDBOX=$3
INSTALL=$4
CONFIG=$5
SERVICE=$6
SYSTEM_BIN_DIR=$7
PROCESS=${8:-}
ARGS_FILE="$WORKDIR/$ID.args"

fail() {
  printf 'error\t%s\n' "$1"
  exit 1
}

[ "$(id -u)" -eq 0 ] || fail "apply needs root"
[ -f "$ARGS_FILE" ] || fail "args file missing"
[ -f "$CONFIG" ] || fail "config not found: $CONFIG"
[ -x "$SANDBOX/bin/nfqws2" ] || fail "sandbox nfqws2 not found"
command -v systemctl >/dev/null 2>&1 || fail "systemctl is not installed"

# Replace the sandbox root with the persistent install root and turn the args
# into a shell-safe NFQWS2_OPT value.
NEW_OPT=$(
  while IFS= read -r arg; do
    arg=$(printf '%s' "$arg" | sed "s|$SANDBOX|$INSTALL|g")
    escaped=$(printf '%s' "$arg" | sed 's/\\/\\\\/g; s/"/\\"/g; s/\$/\\$/g; s/`/\\`/g')
    case $escaped in
      *[[:space:]]*) printf '\\"%s\\" ' "$escaped" ;;
      *) printf '%s ' "$escaped" ;;
    esac
  done < "$ARGS_FILE"
)
NEW_OPT=${NEW_OPT% }

[ -n "$NEW_OPT" ] || fail "strategy has no arguments"

# Runtime assets the config will reference.
rm -rf "$INSTALL"
mkdir -p "$INSTALL"
cp -a "$SANDBOX/." "$INSTALL/"
chmod -R a+rX "$INSTALL"

# blobs.lua looks for *.bin in the working directory, in bin/, and next to
# the launched binary (EXEDIR). The system service starts
# `$ZAPRET_BASE/nfq2/nfqws2`, where `nfqws2` may be a symlink, so copy the
# blobs into that launch directory and, when it differs, into the canonical
# target as well.
copy_blobs() {
  target=$1
  mkdir -p "$target"
  for blob in "$INSTALL"/bin/*.bin; do
    [ -e "$blob" ] || continue
    cp -f "$blob" "$target/"
  done
  chmod a+r "$target"/*.bin 2>/dev/null || true
}

if [ -d "$INSTALL/bin" ]; then
  copy_blobs "$SYSTEM_BIN_DIR"
  real=$(readlink -f "$SYSTEM_BIN_DIR/nfqws2" 2>/dev/null || true)
  if [ -n "$real" ]; then
    real_dir=$(dirname "$real")
    [ "$real_dir" = "$SYSTEM_BIN_DIR" ] || copy_blobs "$real_dir"
  fi
fi

# Validate with the installed paths before touching the config.
set --
while IFS= read -r arg; do
  set -- "$@" "$arg"
done < "$ARGS_FILE"
"$INSTALL/bin/nfqws2" --dry-run --qnum=20000 "$@" >/dev/null 2>&1 ||
  fail "strategy validation failed"

BACKUP="$CONFIG.zapret-hub.$(date +%Y%m%d-%H%M%S).bak"
cp -a "$CONFIG" "$BACKUP"
TMP=$(mktemp "$CONFIG.XXXXXX")
NEW_OPT_FILE="$WORKDIR/new_opt.$$"
printf '%s\n' "$NEW_OPT" > "$NEW_OPT_FILE"

awk -v optfile="$NEW_OPT_FILE" '
  BEGIN {
    getline new < optfile
    close(optfile)
  }
  function emit() {
    print "NFQWS2_OPT=\""
    print new
    print "\""
  }
  BEGIN { done = 0; replacing = 0 }
  /^NFQWS2_OPT=/ && !done {
    rest = substr($0, length("NFQWS2_OPT=") + 1)
    if (rest !~ /^"/ || index(substr(rest, 2), "\"") > 0) {
      print "NFQWS2_OPT=\"" new "\""
      done = 1
      next
    }
    emit()
    done = 1
    replacing = 1
    next
  }
  replacing {
    if ($0 ~ /^"[[:space:]]*$/) replacing = 0
    next
  }
  { print }
  END { if (!done) exit 2 }
' "$CONFIG" > "$TMP" || {
  rm -f "$TMP"
  fail "config has no NFQWS2_OPT assignment"
}

sh -n "$TMP" || {
  rm -f "$TMP"
  fail "generated config is not valid shell"
}

chmod --reference="$CONFIG" "$TMP" 2>/dev/null || true
chown --reference="$CONFIG" "$TMP" 2>/dev/null || true
mv -f "$TMP" "$CONFIG"

if [ "${ZAPRET_HUB_SKIP_RESTART:-0}" = "1" ]; then
  printf 'applied\t%s\t%s\n' "$ID" "$BACKUP"
  exit 0
fi

restore_previous() {
  cp -a "$BACKUP" "$CONFIG"
  systemctl restart "$SERVICE" >/dev/null 2>&1 || true
}

service_active() {
  systemctl is-active --quiet "$SERVICE"
}

process_running() {
  [ -z "$PROCESS" ] && return 0
  command -v pgrep >/dev/null 2>&1 || return 0
  pgrep -x "$PROCESS" >/dev/null 2>&1
}

# zapret2's init script always exits 0 and a Type=forking unit can report
# `activating` for a moment after restart returns, so poll before deciding.
wait_ready() {
  attempt=0
  while [ "$attempt" -lt 20 ]; do
    if service_active && process_running; then
      return 0
    fi
    sleep 0.25
    attempt=$((attempt + 1))
  done
  return 1
}

if ! systemctl restart "$SERVICE"; then
  restore_previous
  fail "systemctl restart failed; previous config restored"
fi

if ! wait_ready; then
  restore_previous
  fail "service did not stay active; previous config restored"
fi

# Give a failed Lua initialization a chance to kill the process before we
# declare the strategy applied.
sleep 1
if ! service_active || ! process_running; then
  restore_previous
  fail "service did not stay active; previous config restored"
fi

printf 'applied\t%s\t%s\n' "$ID" "$BACKUP"
