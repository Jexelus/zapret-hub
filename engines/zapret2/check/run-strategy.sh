#!/bin/sh
# Run every preset listed in <workdir>/order.txt inside a throwaway network
# namespace with its own nftables queue and nfqws2 instance, then probe the
# targets from <workdir>/targets.tsv.
#
# The sandbox subnet is marked so the host's running zapret2 ignores it: its
# strategy keeps working unchanged while another strategy is tested.
#
# Usage: run-strategy.sh <workdir> <nfqws2> <timeout>
#   workdir: order.txt, targets.tsv and <id>.args (one argv item per line)
#
# Output, tab separated:
#   probe  <id> <target> <HTTP|TLS1.2|TLS1.3> <OK|SSL|UNSUP|ERROR>
#   failed <id> <last engine log line>

set -eu

WORKDIR=$1
NFQWS2=$2
TIMEOUT=$3

TAB=$(printf '\t')
QNUM=$((20000 + ($$ % 2000)))
SUBNET_OCTET=$(( ($$ % 200) + 20 ))
NET="10.$SUBNET_OCTET.0"
HOST_IP="$NET.1"
NS_IP="$NET.2"
NS="zhns$$"
HOST_IF="zhh$$"
NS_IF="zht$$"
NAT_TABLE="zh_nat_$$"
TEST_TABLE="zh_test_$$"
FORWARD_FILE="$WORKDIR/ip_forward.$$"
TMP="$WORKDIR/out.$$"
NFQWS_PID=
PROBE_PIDS=
NS_READY=

fail() {
  printf 'failed\t*\t%s\n' "$1"
  exit 1
}

cleanup() {
  set +e
  for pid in $PROBE_PIDS; do kill "$pid" 2>/dev/null; done
  if [ -n "$NFQWS_PID" ]; then
    kill "$NFQWS_PID" 2>/dev/null
    wait "$NFQWS_PID" 2>/dev/null
    NFQWS_PID=
  fi
  [ -n "$NS_READY" ] && ip netns del "$NS" 2>/dev/null
  ip link del "$HOST_IF" 2>/dev/null
  nft delete table inet "$NAT_TABLE" 2>/dev/null
  if [ -f "$FORWARD_FILE" ]; then
    cat "$FORWARD_FILE" > /proc/sys/net/ipv4/ip_forward 2>/dev/null
    rm -f "$FORWARD_FILE"
  fi
  rm -rf "$TMP"
}
trap cleanup EXIT INT TERM

command -v ip >/dev/null 2>&1 || fail "ip is not installed"
command -v nft >/dev/null 2>&1 || fail "nft is not installed"
command -v curl >/dev/null 2>&1 || fail "curl is not installed"
command -v getent >/dev/null 2>&1 || fail "getent is not installed"
[ -x "$NFQWS2" ] || fail "nfqws2 not found: $NFQWS2"
[ -f "$WORKDIR/order.txt" ] || fail "order.txt missing"
[ -f "$WORKDIR/targets.tsv" ] || fail "targets.tsv missing"

mkdir -p "$TMP"

# Private network namespace with a veth pair and NAT to the real uplink.
ip netns add "$NS" 2>/dev/null || fail "cannot create a network namespace"
NS_READY=1
ip link add "$HOST_IF" type veth peer name "$NS_IF" 2>/dev/null || fail "cannot create a veth pair"
ip link set "$NS_IF" netns "$NS"
ip addr add "$HOST_IP/24" dev "$HOST_IF"
ip link set "$HOST_IF" up
ip netns exec "$NS" ip addr add "$NS_IP/24" dev "$NS_IF"
ip netns exec "$NS" ip link set lo up
ip netns exec "$NS" ip link set "$NS_IF" up
ip netns exec "$NS" ip route add default via "$HOST_IP"

cat /proc/sys/net/ipv4/ip_forward > "$FORWARD_FILE" 2>/dev/null || true
echo 1 > /proc/sys/net/ipv4/ip_forward

# Host side: mark the sandbox subnet so the host's zapret2 skips it, then
# masquerade it out of the real uplink.
nft add table inet "$NAT_TABLE"
nft "add chain inet $NAT_TABLE mark_out { type filter hook postrouting priority 98; }"
nft "add rule inet $NAT_TABLE mark_out ip saddr $NET.0/24 meta mark set meta mark | 0x40000000 ct mark set ct mark | 0x40000000"
nft "add chain inet $NAT_TABLE mark_in { type filter hook prerouting priority -105; }"
nft "add rule inet $NAT_TABLE mark_in ip daddr $NET.0/24 meta mark set meta mark | 0x40000000"
nft "add chain inet $NAT_TABLE post { type nat hook postrouting priority srcnat; }"
nft "add rule inet $NAT_TABLE post ip saddr $NET.0/24 masquerade"
nft "add chain inet $NAT_TABLE forward_chain { type filter hook forward priority 0; }"
nft "add rule inet $NAT_TABLE forward_chain ip saddr $NET.0/24 accept"
nft "add rule inet $NAT_TABLE forward_chain ip daddr $NET.0/24 accept"

# Sandbox side: send HTTP/TLS through our own NFQUEUE. nfqws2-generated packets
# carry mark 0x40000000 and are accepted before they can be queued again.
ip netns exec "$NS" nft add table inet "$TEST_TABLE"
ip netns exec "$NS" nft "add chain inet $TEST_TABLE out { type filter hook output priority 0; }"
ip netns exec "$NS" nft "add rule inet $TEST_TABLE out meta mark 0x40000000 accept"
ip netns exec "$NS" nft "add rule inet $TEST_TABLE out tcp dport { 80, 443 } queue num $QNUM bypass"

# Prints curl --resolve options for the URL host. The probes run inside a
# network namespace where the host's systemd-resolved stub (127.0.0.53) is not
# reachable, so hostnames are resolved on the host and pinned for curl.
host_resolve_args() {
  url=$1
  scheme=${url%%://*}
  rest=${url#*://}
  authority=${rest%%/*}
  host=${authority%%:*}
  case $authority in
    *:*) port=${authority##*:} ;;
    *) [ "$scheme" = "http" ] && port=80 || port=443 ;;
  esac
  [ -n "$host" ] || return 0
  getent ahostsv4 "$host" 2>/dev/null |
    awk '{print $1}' |
    sort -u |
    while IFS= read -r ip; do
      [ -n "$ip" ] && printf ' --resolve %s:%s:%s' "$host" "$port" "$ip"
    done
}

probe_target() {
  strategy=$1
  target=$2
  url=$3
  result=$4
  : > "$result"
  resolve_args=$(host_resolve_args "$url")

  for proto in HTTP TLS1.2 TLS1.3; do
    case $proto in
      HTTP) flags='--http1.1' ;;
      TLS1.2) flags='--tlsv1.2 --tls-max 1.2' ;;
      TLS1.3) flags='--tlsv1.3 --tls-max 1.3' ;;
    esac
    err="$result.err.$proto"
    # shellcheck disable=SC2086
    if ip netns exec "$NS" curl -4 -q --noproxy '*' -I -s -m "$TIMEOUT" --connect-timeout 3 \
      -o /dev/null -w '%{http_code}' --show-error $resolve_args $flags "$url" >/dev/null 2>"$err"; then
      state=OK
    else
      code=$?
      state=ERROR
      if [ "$code" -eq 35 ]; then
        state=UNSUP
      elif grep -qiE 'certificate|self[- ]signed|could not resolve host' "$err" 2>/dev/null; then
        state=SSL
      elif grep -qiE 'not supported|unsupported|unknown option|unrecognized option' "$err" 2>/dev/null; then
        state=UNSUP
      fi
    fi
    printf 'probe\t%s\t%s\t%s\t%s\n' "$strategy" "$target" "$proto" "$state" >> "$result"
  done
}

while IFS= read -r strategy; do
  [ -n "$strategy" ] || continue
  args_file="$WORKDIR/$strategy.args"
  if [ ! -f "$args_file" ]; then
    printf 'failed\t%s\tmissing args file\n' "$strategy"
    continue
  fi

  set --
  while IFS= read -r arg; do
    set -- "$@" "$arg"
  done < "$args_file"

  # NFQUEUE queues are per network namespace: the engine must run inside the
  # sandbox netns, otherwise it never sees the queued packets.
  ip netns exec "$NS" "$NFQWS2" --qnum="$QNUM" --fwmark=0x40000000 "$@" >"$TMP/nfq.log" 2>&1 &
  NFQWS_PID=$!
  sleep 1

  if ! kill -0 "$NFQWS_PID" 2>/dev/null; then
    message=$(tail -n 1 "$TMP/nfq.log" 2>/dev/null | tr -d '\t')
    printf 'failed\t%s\t%s\n' "$strategy" "${message:-engine exited}"
    NFQWS_PID=
    continue
  fi

  rm -f "$TMP"/result.*
  index=0
  PROBE_PIDS=
  while IFS="$TAB" read -r name url; do
    [ -n "$url" ] || continue
    index=$((index + 1))
    probe_target "$strategy" "$name" "$url" "$TMP/result.$index" &
    PROBE_PIDS="$PROBE_PIDS $!"
  done < "$WORKDIR/targets.tsv"

  for pid in $PROBE_PIDS; do
    wait "$pid" 2>/dev/null || true
  done
  PROBE_PIDS=
  cat "$TMP"/result.* 2>/dev/null || true

  kill "$NFQWS_PID" 2>/dev/null || true
  wait "$NFQWS_PID" 2>/dev/null || true
  NFQWS_PID=
done < "$WORKDIR/order.txt"
