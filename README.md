# zapret-hub

A small desktop app (Rust + [GPUI Kit](https://gpui-kit.com)) that manages
[zapret2](https://github.com/bol-van/zapret2) on Linux.

## What it does

The **Engine settings** tab is the main dashboard:

- a live **kernel traffic** chart: total throughput for all non-loopback
  interfaces, sampled from `/proc/net/dev` every 2 s and covering the last
  3 minutes, with current Down/Up rates below it;
- **systemd controls**: `Start`, `Stop` and `Restart` run
  `systemctl <action> <unit>` on a background thread. Permission and polkit
  errors are reported inline instead of failing silently;
- **strategy presets**: presets bundled with the app, plus a git repository
  loader that clones or updates a remote set into the user cache. Selecting a
  preset shows its full `nfqws2` options;
- a full-width card pinned to the bottom with the loaded **version**, the active
  **config** path and the **last check** time;
- auto-refresh every 2 s.

The **Settings** tab offers `System`, `Light` and `Dark` themes. The app starts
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

## Bundled strategies

`engines/zapret2/strategies/*.strategy` holds the strategy presets shown in the
app. Each file is a small `key = value` manifest:

```ini
id = tls-only
name = TLS only
description = HTTPS desynchronization from the upstream default set
args = --filter-tcp=443 --filter-l7=tls <HOSTLIST> --payload=tls_client_hello --lua-desync=fake:blob=fake_default_tls:tcp_md5:tcp_seq=-10000 --lua-desync=multidisorder:pos=1,midsld
```

The bundled presets are taken from the upstream `config.default`. The full
format and repository layout are documented in
[`engines/README.md`](engines/README.md).

### Loading strategies from git

The **Strategies** card accepts a git repository URL. The app clones it shallowly
into `$XDG_CACHE_HOME/zapret-hub/strategies` (or `~/.cache/...`), or resets an
existing checkout to the remote tip on later loads. Strategy files are read from
`strategies/` when that directory exists, otherwise from the repository root.
Repository presets override bundled presets with the same id; the rest of the
bundled set stays available.

## Current scope

The engine binary, its manifest and the bundled strategy presets are shipped
with the app. Applying a selected strategy to the live `nfqws2` process is not
implemented yet: presets are listed and can be inspected, but the systemd unit
still starts zapret2 with its installed config.

## Roadmap

- Apply a selected strategy by writing it into the zapret2 config.
- Show recent `journalctl -u zapret2` lines.
- Toggle individual profiles (Discord, QUIC, media ports).

## Tests

Status logic lives in `crates/core` and is covered by fast, GPUI-free unit
tests:

```bash
cargo test -p zapret-hub-core
```

Command execution is abstracted behind the `CommandRunner` trait, so tests use
canned stdout and never call real `systemctl`/`pgrep`/`nfqws2`/`git`. Traffic
tests parse canned `/proc/net/dev` text and never read the live interface
counters. Strategy, service-control and git-cache logic are covered the same
way.

`cargo test --workspace` additionally builds and tests the GUI crate (compiles
GPUI, so it is slow).

## Layout

- `src/main.rs` — the GPUI window, the sidebar/tab layout, the engine settings
  page, the settings page and the auto-refresh task.
- `crates/core/` (`zapret-hub-core`) — GPUI-free status probe, engine
  discovery, service control, traffic telemetry, strategy parsing, git cache,
  parsers, labels, the `Tab` and `ThemePreference` logic, and their unit tests.
- `engines/` — bundled DPI engines, their manifests and strategy presets
  (default: `zapret2`).
