#!/bin/sh
# Install the bundled zapret2 runtime, config and systemd unit.
#
# Usage:
#   install.sh <engine-dir> <base> <config> <service> <system-bin-dir> <args-file>
#
# <args-file> contains one already-expanded strategy argument per line. The
# script copies the vendored upstream init/common helpers, the engine, Lua
# helpers and lists into <base>, writes <config> when it does not exist yet and
# installs/enables <service>. Environment overrides:
#   ZAPRET_HUB_INSTALL_UNIT_DIR  unit directory (default /etc/systemd/system)
#   ZAPRET_HUB_WAN               WAN interface (default: detected from the route)
#   ZAPRET_HUB_SKIP_SERVICE=1    only lay out files (used by tests)

set -eu

ENGINE=$1
BASE=$2
CONFIG=$3
SERVICE=$4
SYSTEM_BIN_DIR=$5
ARGS_FILE=$6
ASSETS="$ENGINE/install"
UNIT_DIR=${ZAPRET_HUB_INSTALL_UNIT_DIR:-/etc/systemd/system}
SKIP_SERVICE=${ZAPRET_HUB_SKIP_SERVICE:-0}

fail() {
  printf 'error\t%s\n' "$1"
  exit 1
}

info() {
  printf '%s\n' "$1"
}

[ "$(id -u)" -eq 0 ] || fail "install needs root"
[ -d "$ENGINE" ] || fail "engine dir not found: $ENGINE"
[ -d "$ASSETS" ] || fail "install assets not found: $ASSETS"
[ -f "$ASSETS/config.template" ] || fail "config template not found"
[ -f "$ASSETS/ipset/create_ipset.sh" ] || fail "ipset helper not found: create_ipset.sh"
[ -f "$ASSETS/ipset/def.sh" ] || fail "ipset helper not found: def.sh"
[ -f "$ARGS_FILE" ] || fail "strategy args file not found: $ARGS_FILE"
if [ "$SKIP_SERVICE" != 1 ]; then
  command -v systemctl >/dev/null 2>&1 || fail "systemctl is not installed"
fi

# 1. WAN interface used by the zapret2 firewall rules.
WAN=${ZAPRET_HUB_WAN:-}
if [ -z "$WAN" ]; then
  WAN=$(ip route show default 2>/dev/null |
    awk '/^default/ { for (i = 1; i <= NF; i++) if ($i == "dev") { print $(i + 1); exit } }')
fi
[ -n "$WAN" ] || fail "cannot detect the WAN interface; set ZAPRET_HUB_WAN"
info "wan	$WAN"

# 2. Upstream init scripts and firewall helpers.
mkdir -p "$BASE"
cp -a "$ASSETS/common/." "$BASE/common/"
cp -a "$ASSETS/init.d/." "$BASE/init.d/"
mkdir -p "$BASE/files" "$BASE/ipset" "$BASE/init.d/sysv/custom.d"
[ -d "$ASSETS/files/fake" ] && cp -a "$ASSETS/files/fake" "$BASE/files/"
[ -d "$ASSETS/ipset" ] && cp -a "$ASSETS/ipset/." "$BASE/ipset/"

# 3. Runtime: the launched binary, fake-packet blobs, Lua helpers and lists.
mkdir -p "$BASE/lua" "$BASE/zapret-hub/bin" "$BASE/zapret-hub/lua" "$BASE/zapret-hub/lists"
if [ -d "$ENGINE/bin" ]; then
  cp -a "$ENGINE/bin/." "$BASE/zapret-hub/bin/"
  mkdir -p "$SYSTEM_BIN_DIR"
  cp -f "$ENGINE/bin/nfqws2" "$SYSTEM_BIN_DIR/nfqws2"
  chmod 755 "$SYSTEM_BIN_DIR/nfqws2"
  for blob in "$ENGINE"/bin/*.bin; do
    [ -e "$blob" ] || continue
    cp -f "$blob" "$SYSTEM_BIN_DIR/"
  done
fi
[ -d "$ENGINE/lua" ] && {
  cp -a "$ENGINE/lua/." "$BASE/lua/"
  cp -a "$ENGINE/lua/." "$BASE/zapret-hub/lua/"
}
[ -d "$ENGINE/lists" ] && cp -a "$ENGINE/lists/." "$BASE/zapret-hub/lists/"

# Presets, check targets and lists stay usable after the temporary download is
# cleaned.
for part in strategies check lists; do
  if [ -d "$ENGINE/$part" ]; then
    mkdir -p "$BASE/$part"
    cp -a "$ENGINE/$part/." "$BASE/$part/"
  fi
done

for name in zapret-lib.lua zapret-antidpi.lua zapret-auto.lua; do
  [ -f "$BASE/lua/$name" ] || fail "missing Lua helper: $name"
done
chmod -R a+rX "$BASE" "$SYSTEM_BIN_DIR" 2>/dev/null || true

# 4. Config. An existing config belongs to the user and is never overwritten.
if [ -f "$CONFIG" ]; then
  info "config	$CONFIG (kept)"
else
  NEW_OPT=$(
    while IFS= read -r arg; do
      escaped=$(printf '%s' "$arg" | sed 's/\\/\\\\/g; s/"/\\"/g; s/\$/\\$/g; s/`/\\`/g')
      case $escaped in
        *[[:space:]]*) printf '\\"%s\\" ' "$escaped" ;;
        *) printf '%s ' "$escaped" ;;
      esac
    done < "$ARGS_FILE"
  )
  NEW_OPT=${NEW_OPT% }
  [ -n "$NEW_OPT" ] || fail "strategy has no arguments"

  OPT_FILE=$(mktemp)
  printf '%s\n' "$NEW_OPT" > "$OPT_FILE"
  TMP=$(mktemp "$CONFIG.XXXXXX")
  awk -v optfile="$OPT_FILE" -v wan="$WAN" '
    BEGIN { getline opt < optfile; close(optfile) }
    /^@NFQWS2_OPT@$/ { print opt; next }
    { gsub(/@IFACE_WAN@/, wan); print }
  ' "$ASSETS/config.template" > "$TMP"
  rm -f "$OPT_FILE"
  sh -n "$TMP" || {
    rm -f "$TMP"
    fail "generated config is not valid shell"
  }
  mv -f "$TMP" "$CONFIG"
  chmod 644 "$CONFIG"
  info "config	$CONFIG"
fi

if [ "$SKIP_SERVICE" = 1 ]; then
  info "installed	$BASE"
  exit 0
fi

# 5. systemd unit and first start.
mkdir -p "$UNIT_DIR"
UNIT="$UNIT_DIR/$SERVICE.service"
cat > "$UNIT" <<EOF
[Unit]
After=network-online.target
Wants=network-online.target

[Service]
Type=forking
Restart=no
TimeoutSec=30sec
IgnoreSIGPIPE=no
GuessMainPID=no
RemainAfterExit=no
ExecStart=$BASE/init.d/sysv/zapret2 start
ExecStop=$BASE/init.d/sysv/zapret2 stop

[Install]
WantedBy=multi-user.target
EOF
chmod 644 "$UNIT"

systemctl daemon-reload || fail "systemctl daemon-reload failed"
systemctl enable "$SERVICE" >/dev/null 2>&1 || fail "cannot enable $SERVICE"
if ! systemctl restart "$SERVICE"; then
  fail "systemctl restart $SERVICE failed"
fi

attempt=0
while [ "$attempt" -lt 40 ]; do
  if systemctl is-active --quiet "$SERVICE" && pgrep -x nfqws2 >/dev/null 2>&1; then
    info "installed	$BASE"
    exit 0
  fi
  sleep 0.25
  attempt=$((attempt + 1))
done

fail "service did not stay active; check: journalctl -u $SERVICE -n 50"
