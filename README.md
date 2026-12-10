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
- a full-width card pinned to the bottom with the loaded **version**, the active
  **config** path and the **last check** time;
- auto-refresh every 2 s.

The **Strategies** tab has two columns:

- **strategy presets** bundled with the app plus a git repository loader that
  clones or updates a remote set into the user cache. Selecting a preset shows
  its fully expanded `nfqws2` options;
- **target checks**: HTTP, TLS 1.2, TLS 1.3 and ping probes against the
  endpoints in `check/targets.txt`, with `OK` / `SSL` / `UNSUP` / `ERROR`
  states for each target.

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
app. Each file is a small `key = value` manifest; a trailing `\` continues a
long value on the next line:

```ini
id = tls-only
name = TLS only
description = HTTPS desynchronization from the upstream default set
args = --filter-tcp=443 --filter-l7=tls <HOSTLIST> --payload=tls_client_hello \
    --lua-desync=fake:blob=fake_default_tls:tcp_md5:tcp_seq=-10000 \
    --lua-desync=multidisorder:pos=1,midsld
```

There are two groups of presets:

- `default`, `tls-only`, `http-only` — taken from the upstream zapret2
  `config.default`;
- `flowseal-*` — adapted from
  [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube)
  (General, ALT3, ALT11 and Fake TLS Auto profile sets). Windows-only
  `--wf-*` filters and game-filter profiles were removed, and list/Lua paths use
  the `<LISTS>`, `<LUA>` and `<BIN>` placeholders.

The same directory layout also ships Flowseal's host lists (`lists/`), Lua
helpers and fake-packet blobs (`lua/`, `bin/`) and the default target list
(`check/targets.txt`). The full format, repository layout and provenance are
documented in [`engines/README.md`](engines/README.md) and
[`engines/zapret2/SOURCE-flowseal.md`](engines/zapret2/SOURCE-flowseal.md).

### Loading strategies from git

The **Strategies** card accepts a git repository URL. The app clones it shallowly
into `$XDG_CACHE_HOME/zapret-hub/strategies` (or `~/.cache/...`), or resets an
existing checkout to the remote tip on later loads. Strategy files are read from
`strategies/` when that directory exists, otherwise from the repository root.
Repository presets override bundled presets with the same id; the rest of the
bundled set stays available.

## Target checks

The **Run check** button in the Strategies tab probes every endpoint from
`check/targets.txt`:

- `NAME = "https://host"` entries get an HTTP/1.1, TLS 1.2 and TLS 1.3 `curl`
  request plus an ICMP ping;
- `NAME = "PING:1.2.3.4"` entries get a ping only.

The classification mirrors Flowseal's `utils/test zapret.ps1`: certificate and
DNS-hijack errors become `SSL`, unsupported curl/TLS options become `UNSUP`,
successful requests become `OK`, everything else is `ERROR`. No proxy is used
and every request has a 5 s timeout.

Checks run against **the engine the service is running now**. Selecting a
preset in the app does not apply it yet, so restart the unit with the desired
strategy before running the checks.

## Current scope

The engine binary, its manifest, the bundled strategy presets and their lists
are shipped with the app. Applying a selected strategy to the live `nfqws2`
process is not implemented yet: presets are listed and can be inspected, but
the systemd unit still starts zapret2 with its installed config.

## Roadmap

- Apply a selected strategy by writing it into the zapret2 config.
- Cycle presets automatically during target checks, like Flowseal's test
  runner.
- Show recent `journalctl -u zapret2` lines.
- Toggle individual profiles (Discord, QUIC, media ports).

## Credits

- **zapret / zapret2** — [bol-van](https://github.com/bol-van/zapret2). The
  bundled engine, Lua helpers and the original DPI bypass techniques.
- **Strategies and host lists** —
  [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube)
  (MIT). The `flowseal-*` presets, `lists/`, `lua/`, fake-packet blobs and
  `check/targets.txt` are adapted from that project. Upstream provenance and
  the license are kept in
  [`engines/zapret2/SOURCE-flowseal.md`](engines/zapret2/SOURCE-flowseal.md) and
  [`engines/zapret2/LICENSE-flowseal.txt`](engines/zapret2/LICENSE-flowseal.txt).
- **Test mechanism** — the target-probing and status classification follow
  Flowseal's `utils/test zapret.ps1`.

## Tests

Logic lives in `crates/core` and is covered by fast, GPUI-free unit tests:

```bash
cargo test -p zapret-hub-core
```

Command execution is abstracted behind the `CommandRunner` trait, so tests use
canned stdout and never call real `systemctl`/`pgrep`/`nfqws2`/`git`/`curl`.
Traffic tests parse canned `/proc/net/dev` text; target-check tests parse canned
curl and ping output. Strategy parsing, service control, git caching, target
parsing and status classification are covered the same way.

`cargo test --workspace` additionally builds and tests the GUI crate (compiles
GPUI, so it is slow).

## Layout

- `src/main.rs` — the GPUI window, the sidebar/tab layout, the engine settings
  and strategies pages, the settings page and the auto-refresh task.
- `crates/core/` (`zapret-hub-core`) — GPUI-free status probe, engine
  discovery, service control, traffic telemetry, strategy parsing, git cache,
  target checks, parsers, labels, the `Tab` and `ThemePreference` logic, and
  their unit tests.
- `engines/` — bundled DPI engines, their manifests, strategy presets, lists
  and check targets (default: `zapret2`).
