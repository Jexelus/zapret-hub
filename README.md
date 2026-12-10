# zapret-hub

A small desktop app (Rust + [GPUI Kit](https://gpui-kit.com)) that manages
[zapret2](https://github.com/bol-van/zapret2) on Linux.

Current state: **status window only**.

## What it shows

- whether the `zapret2` systemd unit is active;
- the `nfqws2` PID and version;
- the active config path (`/opt/zapret2/config`);
- auto-refresh every 2 s, plus a manual **Refresh** button.

## Run

```bash
cd ~/Projects/zapret-hub
cargo run
```

The first build compiles GPUI and its dependencies, so it takes a while.

## Roadmap

- Start / stop / restart `zapret2` from the window (`systemctl` via polkit).
- Pick a strategy preset (the ALT/ALT3-style profiles in `/opt/zapret2/config`).
- Show recent `journalctl -u zapret2` lines.
- Toggle individual profiles (Discord, QUIC, media ports).

## Tests

Status logic lives in `crates/core` and is covered by fast, GPUI-free unit
tests:

```bash
cargo test -p zapret-hub-core
```

Command execution is abstracted behind the `CommandRunner` trait, so tests use
canned stdout and never call real `systemctl`/`pgrep`/`nfqws2`.

`cargo test --workspace` additionally builds and tests the GUI crate (compiles
GPUI, so it is slow).

## Layout

- `src/main.rs` — the GPUI window, rendering, and the auto-refresh task.
- `crates/core/` (`zapret-hub-core`) — GPUI-free status probe, parsers, labels,
  and their unit tests.
- Status probe runs `systemctl is-active zapret2`, `pgrep -x nfqws2` and
  `nfqws2 --version` on a background worker, then updates the view on the
  foreground task.
