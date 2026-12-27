# zapret-hub

A small desktop app (Rust + [GPUI Kit](https://gpui-kit.com)) that manages
[zapret2](https://github.com/bol-van/zapret2) on Linux and Windows.

[![CI](https://github.com/Jexelus/zapret-hub/actions/workflows/ci.yml/badge.svg)](https://github.com/Jexelus/zapret-hub/actions/workflows/ci.yml)

[Русская версия](README.md)

## Screenshots

<details>
<summary>Show screenshots</summary>

### Engine settings

![Engine settings](docs/screenshots/engine.png)

### Strategies

![Strategies](docs/screenshots/strategies.png)

### Hosts

![Hosts](docs/screenshots/hosts.png)

### Telegram

![Telegram](docs/screenshots/telegram.png)

### Settings

![Settings](docs/screenshots/settings.png)

</details>

## What it does

The **Engine settings** tab is the main dashboard:

- a live **kernel traffic** chart: total throughput for all non-loopback
  interfaces, sampled from `/proc/net/dev` every 2 s and covering the last
  3 minutes, with current Down/Up rates below it;
- **systemd controls**: `Start`, `Stop` and `Restart` run
  `systemctl <action> <unit>` on a background thread. Permission and polkit
  errors are reported inline instead of failing silently;
- **target checks** for the running engine: HTTP, TLS 1.2, TLS 1.3 and ping
  probes against the endpoints in `check/targets.txt`, with `OK` / `SSL` /
  `UNSUP` / `ERROR` states for each target. While a run is in progress the
  button shows a spinner and the previous results are cleared, so a re-run
  never shows stale greens. The card and the bottom info card show which
  strategy the config currently loads;
- a full-width card pinned to the bottom with the **strategy**, **version**, the
  active **config** path and the **last check** time;
- auto-refresh every 2 s.

The **Strategies** tab shows one card per preset:

- 24 bundled Flowseal presets, plus a git repository loader that points at
  [`Jexelus/zapret-hub-strategies`](https://github.com/Jexelus/zapret-hub-strategies)
  by default and updates the set in the user cache;
- every card has its own **Check** button that runs the preset against the target
  endpoints in an isolated network namespace. The modal opens immediately and
  shows probes as they arrive; **Switch to strategy** installs the preset and
  restarts the service. While a check is running, **Check** on the card turns
  into **Cancel** and the modal shows **Cancel check**. **Switch** on the card
  applies the preset directly, without running a check. **Check all** runs the
  presets one after another and updates each card as it goes; a **Cancel**
  button appears next to it during the batch and stops the whole run;
- clicking a card shows its fully expanded `nfqws2` options.

The **Hosts** tab lists the host and IP list files used by the strategy presets
and opens any of them in a plain-text editor with `Save` and `Reload`. Saved
lists are also copied into the applied runtime
(`<config dir>/zapret-hub/lists`); the service has to be restarted to reload
them (`Restart` on the Engine tab, or the tray menu).

The **Telegram** tab runs the bundled [Flowseal
tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) MTProto WebSocket proxy:

- `Start`, `Stop` and `Restart` manage the proxy. The proxy is part of the
  downloadable engine bundle: a ready-to-run `tg-ws-proxy` (`tg-ws-proxy.exe` on
  Windows) that needs no Python installation or virtual environment; its output
  is shown in a live log card. If the binary is missing, the **Download proxy**
  button fetches the bundle (see "Engines on demand"). On Linux a proxy that is
  already running (for example after an app restart or a crash) is detected by
  its `/proc` command line and adopted, so `Stop` and `Restart` keep working; on
  Windows the proxy always remains the app's child process and is terminated
  together with the app by its job object.
- the **Connection** card edits host, port, secret and the optional Fake TLS
  domain. Settings are stored in
  `$XDG_CONFIG_HOME/zapret-hub/tg-proxy.conf` (`%APPDATA%\zapret-hub\tg-proxy.conf`
  on Windows); `Regenerate secret` creates a new
  32-character MTProto secret, while `Copy link` and `Open in Telegram` use the
  resulting `tg://proxy` link. Enable the proxy in Telegram → Settings →
  Advanced → Connection type → Proxy, or import the link;
- `Install dependencies` is only needed for source builds without the binary:
  it creates a virtual environment at
  `$XDG_DATA_HOME/zapret-hub/tg-ws-proxy/venv`
  (`%LOCALAPPDATA%\zapret-hub\tg-ws-proxy\venv` on Windows) with `uv` when
  available, otherwise `python3 -m venv` (`python -m venv` on Windows), and
  installs the vendored `requirements.txt`. When the binary is present, the
  button is hidden and the **Runtime** card shows **Proxy binary** instead of
  **Python environment**.

The proxy works with or without zapret2 running.

### Engines on demand

The standalone executable does not need any folders next to it. When no
`engines/` directory is found, the **Engine** tab shows an **Engine files are not
downloaded** card with a **Download engine** button, and the **Telegram** tab
shows **Download proxy** (both fetch the same bundle). The archive for the
current version and platform is downloaded from GitHub Releases and unpacked
into `%TEMP%\zapret-hub\engines` (`/tmp/zapret-hub/engines` on Linux). It
contains the DPI engine, strategies, host lists and the proxy binary.

**Install service** copies the engine to a persistent location
(`C:\ProgramData\zapret` on Windows, `/opt/zapret2` on Linux), so cleaning the
temporary directory does not break the service. If the temporary files are
removed, the download button appears again and the installed service keeps
running. A custom mirror can be selected with the
`ZAPRET_HUB_ENGINE_BUNDLE_URL` environment variable (the complete archive URL).
If Windows cannot check the TLS certificate revocation during the download
(`CRYPT_E_REVOCATION_OFFLINE`), the app retries it with revocation checking
disabled.

The **Settings** tab is split into **Appearance**, **Language**, **Window**,
**Startup** and **Paths** categories (in Russian: **Оформление**, **Язык**,
**Окно**, **Автозапуск**, **Пути**). **Language** switches the interface between
**English** and **Русский**: the change applies immediately to the window and
tray menu and is stored in `$XDG_CONFIG_HOME/zapret-hub/settings` as
`language = en` or `language = ru` (English by default). **Appearance** offers
`System`, `Light` and `Dark` themes; the app starts in **System** mode and
follows the desktop's light/dark appearance.
**Window** contains **Close to tray** (keeps the app running in the system tray
when the window is closed). **Startup** groups autostart: **Start with the
system** (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` on Windows and
`$XDG_CONFIG_HOME/autostart/zapret-hub.desktop` on Linux) and **Start Telegram
proxy on launch** (starts the proxy together with the app; available only when
app autostart is enabled). **Paths** has **Open** buttons for the engine folder,
the strategies folder and the watchdog log folder, and shows the full
`/tmp/zapret-hub/watchdog.log` path. Custom locations can be entered here
(**Apply**; an empty field or **Auto** restores automatic selection):

- **Custom engine folder** — an engine directory with `engine.conf` or a root
  containing engine directories; it is checked first while the automatic
  locations remain fallbacks. Stored as `engine_path`;
- **Custom strategies folder** — a folder with `*.strategy` files or a
  repository-style folder with a `strategies/` subdirectory; its presets take
  priority over bundled and cached repository presets. Stored as
  `strategies_path`;
- **Logs folder** — the directory where `watchdog.log` is written; changing it
  immediately retargets the watchdog and the panic hook to
  `<folder>/watchdog.log`. Stored as `log_dir` (default `/tmp/zapret-hub`).

A leading `~` is expanded to the home directory. Before installation the
engine and strategies folders point at the downloaded bundle, after **Install
service** at the persistent installation (`C:\ProgramData\zapret` or
`/opt/zapret2`).

## Run

### From a release

Prebuilt archives are published on the
[Releases](https://github.com/Jexelus/zapret-hub/releases) page. The
`zapret-hub-<version>-linux-x86_64.tar.gz` archive contains the binary and the
`engines/` directory; the directory can be removed, after which the app offers
to download the bundle into `/tmp/zapret-hub/engines`:

```bash
tar -xzf zapret-hub-0.1.0-linux-x86_64.tar.gz
cd zapret-hub-0.1.0-linux-x86_64
./zapret-hub
```

It requires Linux x86_64 with systemd and Wayland or X11. Installing and
controlling the service needs root: the app uses `sudo -n` and falls back to
`pkexec`. The archive checksum is published next to it in a `.sha256` file.

### Arch Linux (AUR)

The package is published on the AUR as `zapret-hub-bin` (the name `zapret-hub`
is already used by an unrelated application):

```bash
yay -S zapret-hub-bin
```

While new AUR account registration is closed, the same package is also
published as a pacman repository on GitHub Pages (the `gh-pages` branch). Add
the repository with one command:

```bash
grep -q '^\[zapret-hub\]' /etc/pacman.conf || printf '\n[zapret-hub]\nSigLevel = Optional TrustAll\nServer = https://jexelus.github.io/zapret-hub/$arch\n' | sudo tee -a /etc/pacman.conf
```

then run `sudo pacman -Sy && yay -S zapret-hub-bin` (or
`sudo pacman -S zapret-hub-bin`). Updates work as usual: `yay -Syu` or
`sudo pacman -Syu zapret-hub-bin`. The built `.pkg.tar.zst` is also attached to
every release, so `sudo pacman -U ./zapret-hub-bin-*-x86_64.pkg.tar.zst` works
too. The package installs the binary and `engines/` into `/opt/zapret-hub`, a
`/usr/bin/zapret-hub` symlink, a `.desktop` file and an icon.

### From source

```bash
cd ~/Projects/zapret-hub
cargo run
```

The project pins Rust 1.100.0 through `rust-toolchain.toml` (`gpui-pre-macros`
builds on stable from that version); rustup installs the toolchain
automatically. The first build compiles GPUI and its dependencies, so it takes
a while.

## Windows

Windows builds are published in [Releases](https://github.com/Jexelus/zapret-hub/releases).
The recommended option is the standalone `zapret-hub.exe` with no folders: the
engine, strategies and proxy are downloaded into
`%TEMP%\zapret-hub\engines` and copied to `C:\ProgramData\zapret` when the
service is installed. The `zapret-hub-<version>-windows-x86_64.zip` with a
ready `engines/` remains available for offline installation. These parts
already work:

- the vendored Flowseal build in `engines/zapret2-windows/`: `winws2.exe`,
  `cygwin1.dll`, WinDivert, lists, Lua and 24 presets with `--wf-*` filters;
- status probing through `tasklist` (the `winws2.exe` process); the version is
  read from `version.txt` because `winws2.exe` requires administrator rights
  even for `--version`;
- **Install service** copies the engine to `C:\ProgramData\zapret` and creates
  the `zapret` service with the default preset;
- **Switch** updates the service `binPath`, restarts it with a single UAC
  prompt and restores the previous `strategy.args` on failure;
- `Start` / `Stop` / `Restart` through `sc.exe` with a UAC elevation prompt;
- target checks with the Windows `curl` and `ping` flags;
- strategy checks: an elevated script temporarily stops the service, starts
  each preset, probes the targets in parallel and restores the service (one
  UAC prompt);
- the traffic chart from `GetIfTable2` (all non-loopback interfaces);
- the notification-area tray with **Open** / Start / Stop / Restart /
  **Strategies** / Quit and **Close to tray**;
- autostart at sign-in through
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`;
- single instance through a named mutex and event;
- settings and data under `%APPDATA%\zapret-hub` and
  `%LOCALAPPDATA%\zapret-hub`.

Limitations:

- a strategy check temporarily stops the `zapret` service and prompts for UAC;
- the Telegram proxy is tracked only as the app's child process and is not
  adopted after a restart (Linux scans `/proc` for it).

The `strategy.args` record lives in `%LOCALAPPDATA%\zapret-hub`, so the engine
bundle itself can stay read-only. See
[`engines/zapret2-windows/README.md`](engines/zapret2-windows/README.md).

The core logic can be tested on Windows too:

```bash
cargo test -p zapret-hub-core
```

## Bundled engine

`engines/zapret2/` ships **zapret2 v1.0.8** from
[bol-van/zapret2](https://github.com/bol-van/zapret2) as the default DPI bypass
engine: the Linux x86_64 `nfqws2` binary, its MIT license and provenance.
The app reads `engines/<id>/engine.conf` and falls back to the system install
(`/opt/zapret2`) when no bundle is found.

Other engines can be added as `engines/<id>/engine.conf`; select one with
`ZAPRET_HUB_ENGINE=<id>`, or point `ZAPRET_HUB_ENGINE_DIR` at another bundle
directory. See [`engines/README.md`](engines/README.md) for the manifest format.

When zapret2 is not installed, the **Engine settings** tab shows an installation
card. **Install zapret2**:

- copies the bundled runtime (`nfqws2`, blobs, Lua helpers and lists) to
  `/opt/zapret2`;
- installs the upstream init scripts, the `ipset/` helpers (`create_ipset.sh`,
  `def.sh`) that create the nft sets used by the firewall rules, and the
  `zapret2.service` unit;
- generates `/opt/zapret2/config` from the `flowseal-general-alt` preset and
  detects the WAN interface from the default route;
- enables and starts the service (through `sudo -n` or `pkexec`).

An existing `/opt/zapret2/config` is never overwritten. If the installation is
incomplete (binary, config or unit missing), the same card offers to repair it.

## Bundled strategies

`engines/zapret2/strategies/*.strategy` holds the strategy presets shown in the
app. Each file is a small `key = value` manifest; a trailing `\` continues a
long value on the next line:

```ini
id = flowseal-general-alt
name = Flowseal ALT
description = Profile set from Flowseal's general (ALT).bat
args = --lua-init=@<LUA>/blobs.lua --lua-init=@<LUA>/zapret-lib.lua \
    --filter-tcp=443 --hostlist=<LISTS>/list-general.txt \
    --payload=tls_client_hello --lua-desync=fake:blob=fake_default_tls
```

24 `flowseal-general*` presets are bundled — all the `general*.bat` profile sets
from
[Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube)
(General, ALT, ALT2–ALT14, EXP, Fake TLS Auto, Simple Fake and their variants).
Windows-only `--wf-*` filters and game-filter profiles were removed, and
list/Lua paths use the `<LISTS>`, `<LUA>` and `<BIN>` placeholders. The starter
`default`, `tls-only` and `http-only` presets were removed because they did not
work correctly. The current set is loaded and updated from
[Jexelus/zapret-hub-strategies](https://github.com/Jexelus/zapret-hub-strategies).

The same directory layout also ships Flowseal's host lists (`lists/`), Lua
helpers and fake-packet blobs (`lua/`, `bin/`) and the default target list
(`check/targets.txt`). The full format, repository layout and provenance are
documented in [`engines/README.md`](engines/README.md) and
[`engines/zapret2/SOURCE-flowseal.md`](engines/zapret2/SOURCE-flowseal.md).

### Loading strategies from git

The **Strategies** card is prefilled with
`https://github.com/Jexelus/zapret-hub-strategies`. The app clones it shallowly
into `$XDG_CACHE_HOME/zapret-hub/strategies` (or `~/.cache/...`), or resets an
existing checkout to the remote tip on later loads. On startup it reads the
already cloned cache without touching the network, so an update survives
restarts; **Load** refreshes it. Strategy files are read from `strategies/` when
that directory exists, otherwise from the repository root. Repository presets
override bundled presets with the same id; the rest of the bundled set stays
available.

## Target checks

The **Run check** button on the **Engine settings** tab probes every endpoint
from `check/targets.txt`:

- `NAME = "https://host"` entries get an HTTP/1.1, TLS 1.2 and TLS 1.3 `curl`
  request plus an ICMP ping;
- `NAME = "PING:1.2.3.4"` entries get a ping only.

The classification mirrors Flowseal's `utils/test zapret.ps1`: certificate and
DNS-hijack errors become `SSL`, unsupported curl/TLS options become `UNSUP`,
successful requests become `OK`, everything else is `ERROR`. No proxy is used
and every request has a 5 s timeout.

These checks run against **the engine the service is running now**; the card
shows which strategy the config currently loads.

## Isolated strategy checks

Each **Check** button on a strategy card runs that preset without touching the
active one:

1. The app copies the engine binary, Lua helpers and lists to a temporary
   directory and writes the expanded preset arguments one per line.
2. `check/run-strategy.sh` runs as root (`sudo -n`, falling back to `pkexec`).
3. The script creates a throwaway network namespace with a veth pair and NAT
   and queues only HTTP/TLS traffic inside that namespace. The private
   `nfqws2` runs **inside the same namespace** on a separate NFQUEUE, because
   NFQUEUE queues are per network namespace. Hostnames are resolved on the host
   and pinned with `curl --resolve`, since the namespace cannot reach
   `systemd-resolved`'s `127.0.0.53` stub.
4. The sandbox subnet is marked with `0x40000000`, so the host's running
   zapret2 skips those packets. The currently active strategy keeps running
   unchanged.
5. Every target gets the same HTTP / TLS 1.2 / TLS 1.3 probes as the normal
   target check, then the namespace, rules and `nfqws2` are removed.

**Check all** repeats this for every preset sequentially inside one sandbox run
and can take a few minutes. Each card updates as soon as its preset finishes, so
results appear independently without waiting for the whole batch. The result on
each card is the number of successful probes, for example `36/36 OK`.

A check can be cancelled both for a single preset and for the whole batch:
while **Check** is running, the card button becomes **Cancel**, the modal shows
**Cancel check**, and **Check all** has a **Cancel** button next to it. Presets
that already finished keep their results, while unfinished ones are marked as
cancelled. On Linux the script receives `SIGTERM`, so its `trap cleanup` removes
the network namespace, nftables rules and `nfqws2`; on Windows the elevated
script cannot be signalled from outside and finishes restoring the service
while the UI already shows the cancellation.

Root is needed to create the namespace and the temporary nftables queue. The
app tries passwordless `sudo -n` first and then `pkexec`; both are reported
inline if they fail. The check script lives at
[`engines/zapret2/check/run-strategy.sh`](engines/zapret2/check/run-strategy.sh).

## Applying a strategy

A single-strategy **Check** immediately opens a modal with a live probe list.
**Switch to strategy** installs that preset:

1. The app copies the engine runtime and writes the preset arguments expanded
   against a persistent directory next to the config
   (`<config dir>/zapret-hub`).
2. `check/apply-strategy.sh` runs as root (`sudo -n`, falling back to
   `pkexec`). It installs the runtime, copies the fake-packet blobs into the
   directory zapret2 launches (`$ZAPRET_BASE/nfq2`) and the canonical symlink
   target, validates the arguments with `nfqws2 --dry-run`, backs up the config
   and rewrites `NFQWS2_OPT`.
3. The script restarts the systemd unit. If the restart fails it restores the
   backup and restarts the previous configuration.

The **Cancel** button closes the modal after a check (while a check is running
it cancels it), without touching the service. Each card also has a **Switch**
button that applies the preset immediately, without a check. **Check all** does
not open a modal; its per-card counters are updated as the batch progresses.

## Watchdog log

Connection and check failures are written to `/tmp/zapret-hub/watchdog.log`
(`%TEMP%\zapret-hub\watchdog.log` on Windows; the folder can be changed in
**Settings → Paths**). Every entry has a UTC timestamp,
a kind (`connection`, `check`, `panic` or `lifecycle`), context and details
(stderr or the error message). Error entries also carry the full backtrace
captured at the moment of the failure, while informational `lifecycle` entries
omit it; symbols are kept in release builds so frame names stay readable.
Recorded events include:

- connection losses: the service disappearing between polls, an unexpected
  Telegram proxy exit, and failures to start or stop the proxy or service;
- check and test failures: failed target probes, failed strategy checks and
  apply errors, strategy repository or engine download failures and install
  errors;
- uncaught panics, through an installed panic hook.

The log is limited to one week: on every write (and at startup) blocks older
than 7 days are dropped together with their backtrace. The file and its
parent directory are created automatically.

## System tray and single instance

zapret-hub registers a StatusNotifierItem, so its icon appears in the Ryoku bar
(or any other StatusNotifier host). Clicking the icon opens the window; the
right-click menu offers:

- **Open zapret-hub**;
- the current `zapret2` state and **Start** / **Stop** / **Restart** quick
actions (run through passwordless `sudo -n`, falling back to `pkexec`);
- a **Strategies** submenu with every preset; the active one is checked and
  clicking another one applies it immediately;
- **Quit zapret-hub**.

Closing the window minimizes it to the tray when **Close to tray** is enabled
(the default). On Hyprland, where tiled windows ignore the xdg minimize
request, the window is moved to a dedicated `special:zapret-hub` workspace and
returned to its previous workspace when opened again. The preference is stored
in `$XDG_CONFIG_HOME/zapret-hub/settings`. If the tray host is unavailable the
setting is ignored and closing the window quits normally.

Only one instance runs at a time. On Linux a second launch connects to the
existing instance's socket (`$XDG_RUNTIME_DIR/zapret-hub-<user>.sock`), asks it
to bring the window back and exits. Windows uses a named mutex and auto-reset
event instead. On Hyprland the app also uses `hyprctl` to focus its window when
xdg-activation is denied.

## Current scope

The engine binary, its manifest, the bundled strategy presets and their lists
are shipped with the app. A checked preset can be applied to the live `nfqws2`
service (see above); the previous config is backed up next to it.

On Windows the app creates the `zapret` service with the vendored `winws2.exe`,
switches presets through the service `binPath`, checks them by temporarily
stopping the service and runs from the notification-area tray.

## Roadmap

- Show recent `journalctl -u zapret2` lines.
- Toggle individual profiles (Discord, QUIC, media ports).
- Prebuilt Windows archives and binary signing.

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
  The Windows build (`winws2.exe`, WinDivert, lists, Lua) lives in
  [`engines/zapret2-windows/`](engines/zapret2-windows/); the WinDivert license
  (LGPLv3/GPLv2) is covered by `LICENSE-flowseal.txt` and `SOURCE-flowseal.md`.
- **Test mechanism** — the target-probing and status classification follow
  Flowseal's `utils/test zapret.ps1`.
- **Telegram proxy** —
  [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) (MIT). The
  vendored `proxy/` package and its license are kept in
  [`engines/tg-ws-proxy/`](engines/tg-ws-proxy/).

## Tests

Logic lives in `crates/core` and is covered by fast, GPUI-free unit tests:

```bash
cargo test -p zapret-hub-core
```

Command execution is abstracted behind the `CommandRunner` trait, so tests use
canned stdout and never call real `systemctl`/`pgrep`/`nfqws2`/`git`/`curl`.
Traffic tests parse canned `/proc/net/dev` text; target-check tests parse canned
curl and ping output; sandbox tests parse canned script output and prepare fake
engine trees. Strategy parsing, service control, git caching, target parsing,
status classification, the tray menu model, settings persistence and the
single-instance socket are covered the same way. Dedicated tests cover streamed
command cancellation (`CancelToken`), the watchdog log (entry format, backtrace
presence, pruning entries older than a week, service state transitions and
retargeting the log directory), `~` expansion, and custom engine/strategies path
discovery and priority.

`cargo test --workspace` additionally builds and tests the GUI crate (compiles
GPUI, so it is slow).

## Layout

- `src/main.rs` — the entry point: single-instance socket, tray registration
  and window startup.
- `src/app/` — the GPUI UI split by feature: `mod.rs` (state and constructor),
  `engine.rs`, `strategies.rs`, `hosts.rs`, `telegram.rs`, `settings.rs`,
  `shell.rs` (sidebar and `Render`), `tray_actions.rs`, `tasks.rs` (blocking
  work), `hypr.rs` (Hyprland helpers), `check_modal.rs` (strategy check modal)
  and `model.rs`; `prelude.rs` collects the shared imports.
- `src/tray/` — the system tray: `unix.rs` holds the StatusNotifierItem and
  DBusMenu adapters, `windows.rs` uses a native `Shell_NotifyIconW` icon with a
  Win32 popup menu.
- `crates/core/` (`zapret-hub-core`) — GPUI-free logic split into modules:
  `platform`/`paths`/`engine`/`manifest`/`runtime`/`engine_bundle`,
  `command`/`status`/`traffic`,
  `strategy`/`catalog`/`sandbox`, `checks`/`hosts`, `settings`/`instance`/
  `tray`/`theme`/`i18n`/`autostart`, `telegram`, `watchdog` and `install`, with the unit tests split
  across `tests/` by module (shared stubs live in `tests/common.rs`).
- `engines/` — bundled DPI engines, their manifests, strategy presets, lists
  and check targets (default: `zapret2`, plus the Windows build in
  `engines/zapret2-windows`), and the vendored `tg-ws-proxy` source together
  with its compiled proxy binary used by the Telegram tab.

## License

The project code is licensed under MIT — see [`LICENSE`](LICENSE).
Vendored engines and the proxy keep their own licenses
(`engines/.../LICENSE*`).
