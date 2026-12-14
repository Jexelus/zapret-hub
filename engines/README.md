# Engines

This directory holds the DPI bypass engines shipped with zapret-hub. The app
bundles `zapret2` from [bol-van/zapret2](https://github.com/bol-van/zapret2) as
the default engine.

## Layout

```
engines/
  zapret2/
    engine.conf          manifest read by the app
    bin/nfqws2           Linux x86_64 engine binary
    bin/*.bin            fake-packet blobs used by Flowseal's Lua helpers
    strategies/          bundled strategy presets (*.strategy)
    lists/               host and IP lists referenced by the presets
    lua/                 Lua helpers loaded by the presets
    check/targets.txt    default endpoints for target checks
    check/run-strategy.sh isolated strategy check runner
    check/apply-strategy.sh installs a checked strategy and restarts the unit
    install/
      install.sh          root installer for /opt/zapret2 and the systemd unit
      config.template     clean zapret2 config with @IFACE_WAN@/@NFQWS2_OPT@
      common/ init.d/ files/  vendored upstream init and firewall helpers
      ipset/              create_ipset.sh/def.sh that build the nft sets
    LICENSE              upstream MIT license
    LICENSE-flowseal.txt Flowseal MIT license
    SOURCE.md            upstream version, artifact and SHA256
    SOURCE-flowseal.md   Flowseal commit, copied files and adaptations
  zapret2-windows/
    engine.conf          Windows manifest
    bin/winws2.exe       Flowseal Windows engine and WinDivert runtime
    lists/ lua/          Windows presets resources
    strategies/          winws2 presets with --wf-* filters
    version.txt          package version shown in the UI
    README.md            runtime layout and limitations
  tg-ws-proxy/
    proxy/               vendored Flowseal MTProto WebSocket proxy
    tg-ws-proxy(.exe)    compiled proxy shipped in the release bundles
    tg_ws_proxy_entry.py Nuitka entry point
    requirements.txt     Python dependencies for source builds
    LICENSE              upstream MIT license
    SOURCE.md            upstream commit and copied files
```

## Manifest format

`engine.conf` is a line-based `key = value` file. Blank lines and lines starting
with `#` are ignored; values may be wrapped in single or double quotes.

| Key | Required | Meaning |
| --- | --- | --- |
| `id` | yes | Stable id, also the engine directory name |
| `service` | yes | systemd unit (`systemctl`) or Windows service (`sc.exe`) |
| `process` | yes | Process name (`pgrep -x` on Linux, `tasklist` on Windows) |
| `binary` | yes | Binary invoked with `version_args` |
| `platform` | no | `linux` or `windows`; defaults to the current build target |
| `name` | no | UI name, defaults to `id` |
| `version_args` | no | Space-separated version arguments, defaults to `--version` |
| `version_file` | no | File that supplies the version when the binary needs elevation |
| `config` | no | Config path shown in the UI, defaults to `<engine dir>/config` |

Relative `binary`, `version_file` and `config` paths resolve against the engine
directory. Paths may contain `%NAME%` environment references (for example
`%LOCALAPPDATA%`); unknown variables are kept literally. Unknown keys are
ignored so newer manifests still load.

## Strategy format

Strategy presets live in `engines/<id>/strategies/*.strategy`. Each file is a
line-based `key = value` manifest; blank lines and lines starting with `#` are
ignored, and values may be wrapped in single or double quotes.

| Key | Required | Meaning |
| --- | --- | --- |
| `args` | yes | Raw `nfqws2` option string, including `--new` profile separators |
| `id` | no | Stable id, defaults to the file stem |
| `name` | no | UI name, defaults to the id |
| `description` | no | One-line explanation |

`args` may contain `=` (for example `--filter-tcp=443`); only the first `=` on a
line separates the key from the value. A line ending with `\` continues the
value on the next line, which keeps long `nfqws2` option strings readable.
Files are loaded sorted by file name, and the first preset wins when two files
declare the same id. A missing `strategies/` directory simply yields an empty
list.

### Placeholders

Bundled presets use paths relative to the engine directory so the same manifest
works from the source tree and from an installed bundle:

| Placeholder | Expands to |
| --- | --- |
| `<ENGINE>` | the engine directory |
| `<LISTS>` | `<engine>/lists` |
| `<LUA>` | `<engine>/lua` |
| `<BIN>` | `<engine>/bin` |

The app expands them when it shows or uses a preset. The check target list uses
plain paths, not placeholders.

### Bundled presets

- `flowseal-general*.strategy` — all 24 `general*.bat` profile sets from
  [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube)
  (MIT). The provenance and the exact list of adaptations are in
  [`zapret2/SOURCE-flowseal.md`](zapret2/SOURCE-flowseal.md).

The upstream `default`, `tls-only` and `http-only` starter presets were removed
because they did not work correctly. The maintained set lives in
[`Jexelus/zapret-hub-strategies`](https://github.com/Jexelus/zapret-hub-strategies)
and is loaded or updated from there.

Every preset can be checked from its card. `check/run-strategy.sh` copies the
engine runtime to a temporary directory, runs the preset in a throwaway network
namespace with its own NFQUEUE, and probes the targets from
`check/targets.txt`. The host's running strategy is bypassed by marking the
sandbox subnet, so checking a preset does not disturb it.

The app also loads strategy sets from git. The Strategies tab is prefilled with
`https://github.com/Jexelus/zapret-hub-strategies`. A repository may keep
`*.strategy` files at its root or in a `strategies/` subdirectory; the
subdirectory wins when it exists. Remote presets override bundled presets with
the same id, and the rest of the bundled set stays available. The cached
checkout is read at startup, so updates survive restarts.

## Installing zapret2

When no system installation is found, the **Engine settings** tab offers to
install the bundled runtime. `install/install.sh` copies the upstream
`common/`, `init.d/`, `files/` and `ipset/` helpers, the `nfqws2` binary and its
blobs, the Lua helpers and the lists into `/opt/zapret2`, then writes a config from
`install/config.template` with the detected WAN interface and the expanded
`flowseal-general-alt` arguments. An existing config is kept. The script then
installs `/etc/systemd/system/zapret2.service`, enables it and starts the
service. It runs as root through `sudo -n`, falling back to `pkexec`.

After a single-strategy check the app shows every probe in a modal. **Switch to
strategy** runs `check/apply-strategy.sh`, which:

- copies the runtime to `<config dir>/zapret-hub` and the fake-packet blobs into
  the directory zapret2 launches (`$ZAPRET_BASE/nfq2`) and the canonical symlink
  target, because `nfqws2` derives `EXEDIR` from its launch path;
- expands the preset arguments against that install directory and validates them
  with `nfqws2 --dry-run --qnum=...`;
- backs up the config, replaces the multiline `NFQWS2_OPT` assignment, checks the
  generated file with `sh -n` and restarts the systemd unit;
- polls the unit after the restart (zapret2's init script always exits 0) and
  restores the backup and restarts the old configuration if the unit or the
  engine process does not stay up.

`ZAPRET_HUB_SKIP_RESTART=1` makes the script only rewrite the config, which is
useful for testing.

## Check targets

`engines/<id>/check/targets.txt` is read when the user runs a target check. The
format follows Flowseal's test script:

```ini
# Name = "https://host/path"  -> HTTP/TLS checks and a ping
# Name = "PING:1.2.3.4"      -> ping only
DiscordMain = "https://discord.com"
CloudflareDNS = "PING:1.1.1.1"
```

Blank lines and lines starting with `#` are ignored. A URL target derives its
ping host from the URL authority. A missing file falls back to a small built-in
list in the app.

## Host lists

The **Hosts** tab reads and writes every `*.txt` file in `engines/<id>/lists/`
(or `engines/<id>/ipset/` for a system install) through the same engine layout.
Edits are written back to the file with a temporary-sibling rename so a crash
cannot leave a half-written list behind.

## Telegram proxy bundle

`engines/tg-ws-proxy/` holds the [Flowseal
tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) package (MIT): the `proxy/`
Python modules, the compiled `tg-ws-proxy` executable, its `requirements.txt`,
the license and the upstream commit in `SOURCE.md`. The app looks for it next to
the engine bundle (override with `ZAPRET_HUB_TG_PROXY_DIR`) and runs the binary
from the **Telegram** tab; Python is not required. Source builds without the
binary can still use `Install dependencies`, which creates a virtual
environment under `$XDG_DATA_HOME/zapret-hub/tg-ws-proxy/venv`.

## Discovery

The app loads `engines/<id>/engine.conf` from the first location that has it:

1. `$ZAPRET_HUB_ENGINE_DIR` (a directory containing engine subdirectories);
2. `engines/` next to the executable (the shipped bundle layout);
3. `engines/` in the source tree (for `cargo run`);
4. `%TEMP%\zapret-hub\engines` (Linux: `/tmp/zapret-hub/engines`), where the
   **Download engine** button unpacks the release bundle.

The engine id comes from `$ZAPRET_HUB_ENGINE` and defaults to `zapret2`
(`zapret2-windows` on Windows). If no bundled manifest is found, the app falls
back to the system layout (`/opt/zapret2/nfq2/nfqws2`, unit `zapret2`, process
`nfqws2`).

## Downloading the engine bundle

The release workflow publishes platform engine bundles next to the app:
`zapret-hub-<version>-engines-windows-x86_64.zip` and
`zapret-hub-<version>-engines-linux-x86_64.tar.gz`. A standalone executable
downloads the matching asset with `curl` from the release for its own version
and unpacks it into the temporary directory with `tar`. The archive contains
the complete `engines/` directory, including the strategies, lists and the
telegram proxy binary. `ZAPRET_HUB_ENGINE_BUNDLE_URL` overrides the download URL
(for mirrors or local tests).

On Windows, **Install service** copies the bundle into
`C:\ProgramData\zapret`; on Linux `install/install.sh` copies the runtime into
`/opt/zapret2`. The installed service therefore does not depend on the
temporary download.

## Adding another engine

1. Create `engines/<id>/engine.conf`.
2. Put the binary in that directory and reference it with a relative or absolute
   `binary` path. Make it executable.
3. Set `service`, `process`, `version_args` and `config` for the engine.
4. Include the engine's license and provenance next to it.
5. Select it with `ZAPRET_HUB_ENGINE=<id>` (or make it the default by changing
   the fallback id in the app).

The bundled `zapret2` binary is for Linux x86_64. Replace `bin/nfqws2` with the
matching upstream artifact for another architecture.

## Windows engine

`engines/zapret2-windows/` bundles Flowseal's Windows build: `winws2.exe`,
`cygwin1.dll`, WinDivert, the fake-packet blobs, `lists/` and `lua/`. Its
manifest selects `platform = windows`, the `zapret` service and the
`winws2.exe` process. `version.txt` supplies the version shown in the UI because
the binary requires administrator rights even for `--version`.

At runtime the app probes the process with `tasklist`, controls the service with
`sc.exe` through a UAC prompt and uses the Windows `ping`/`curl` flags for
target checks. **Install service** copies the engine into
`C:\ProgramData\zapret` and creates the service with the default preset;
switching a preset updates the service `binPath` and restarts it.

Windows strategy presets are stored in `strategies/*.strategy` and are generated
from the Linux presets with the `--wf-tcp-out` / `--wf-udp-out` capture filters
restored. `check/run-strategy.ps1` checks them by temporarily stopping the
service, running each preset and restoring the service. The Windows tray is
implemented with a native Win32 notification-area icon.

## Current scope

On Linux, only the engine binary, its manifest, the strategy presets and their
supporting lists/Lua/blobs are bundled. The app can install the runtime and the
systemd unit itself (see above); a checked preset can be applied to the live
service through `check/apply-strategy.sh`, and the previous config is kept as a
timestamped `.bak` file next to it.

On Windows the engine is bundled in `engines/zapret2-windows/`. Status probing,
service installation/control, target checks, strategy checks, traffic counters,
the tray and automatic strategy switching work.
