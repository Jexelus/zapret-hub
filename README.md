# zapret-hub

A small desktop app (Rust + [GPUI Kit](https://gpui-kit.com)) that manages
[zapret2](https://github.com/bol-van/zapret2) on Linux.

Current state: **status window only**.

## What it shows

- a live **kernel traffic** chart: total throughput for all non-loopback
  interfaces, sampled from `/proc/net/dev` every 2 s and covering the last
  3 minutes, with current Down/Up rates below it;
- whether the `zapret2` systemd unit is active, plus the `nfqws2` PID;
- a separate full-width card at the bottom of **Status** with the loaded
  version, the active config path (`/opt/zapret2/config`) and the last check
  time. It is kept separate so strategy selection can be added there later;
- auto-refresh every 2 s;
- a left sidebar with **Status** and **Settings** tabs, dashboard-style;
- the **Settings** tab offers `System`, `Light` and `Dark` themes. The app starts
  in **System** mode, following the desktop's light/dark appearance (including
  appearance changes reported while it is running).

## Run

```bash
cd ~/Projects/zapret-hub
cargo run
```

The first build compiles GPUI and its dependencies, so it takes a while.

## Bundled engine

`engines/zapret2/` ships **zapret2 v1.0.8** from
[bol-van/zapret2](https://github.com/bol-van/zapret2) as the default DPI bypass
engine: the Linux x86_64 `nfqws2` binary, its MIT license and provenance.
The app reads `engines/<id>/engine.conf` and falls back to the system install
(`/opt/zapret2`) when no bundle is found.

Other engines can be added as `engines/<id>/engine.conf`; select one with
`ZAPRET_HUB_ENGINE=<id>`, or point `ZAPRET_HUB_ENGINE_DIR` at another bundle
directory. See [`engines/README.md`](engines/README.md) for the manifest format.

Current scope: the bundled engine is used for the version probe. Configs, Lua
strategies and the systemd unit still come from the zapret2 installation;
starting/stopping and switching strategies are future work.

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
canned stdout and never call real `systemctl`/`pgrep`/`nfqws2`. Traffic tests
parse canned `/proc/net/dev` text and never read the live interface counters.

`cargo test --workspace` additionally builds and tests the GUI crate (compiles
GPUI, so it is slow).

## Layout

- `src/main.rs` — the GPUI window, the sidebar/tab layout, the settings page,
  and the auto-refresh task.
- `crates/core/` (`zapret-hub-core`) — GPUI-free status probe, engine
  discovery, traffic telemetry, parsers, labels, the `Tab` and
  `ThemePreference` logic, and their unit tests.
- `engines/` — bundled DPI engines and their manifests (default: `zapret2`).
- Status probe runs `systemctl is-active zapret2`, `pgrep -x nfqws2` and
  `nfqws2 --version` on a background worker, then updates the view on the
  foreground task.
