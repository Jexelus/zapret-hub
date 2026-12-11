# zapret2 on Windows

This directory is the Windows counterpart of `engines/zapret2`. It bundles
Flowseal's Windows zapret build:

```
engines/zapret2-windows/
  engine.conf
  version.txt
  bin/winws2.exe
  bin/cygwin1.dll
  bin/WinDivert.dll
  bin/WinDivert64.sys
  bin/*.bin
  lists/*.txt
  lua/*.lua
  check/targets.txt
  check/run-strategy.ps1
  strategies/*.strategy
  LICENSE-flowseal.txt
  SOURCE-flowseal.md
```

`engine.conf` selects the Windows platform, the `zapret` service, the
`winws2.exe` process and the strategy record. `version.txt` is shown in the UI
because `winws2.exe` requires administrator rights even for `--version`.
`lists/ipset-all.txt` is a snapshot of Flowseal's `.service/ipset-service.txt`,
so the IP-based profiles work on first launch.

## How the app uses it

- **Install service** creates the `zapret` service with
  `bin/<bundle>/winws2.exe` and the expanded `flowseal-general-alt` arguments,
  writes the strategy record to `strategy.args`, starts the service and asks for
  administrator rights once through UAC.
- **Switch** on a strategy card stops the service, updates its `binPath` with
  the expanded preset, writes the strategy record and starts the service again.
  If the elevated update fails, the previous record is restored.
- Status probing uses `tasklist` for `winws2.exe`; service actions use `sc.exe`
  through UAC.
- Target checks use the Windows `curl`/`ping` flags.

- **Check** runs `check/run-strategy.ps1` elevated. The script stops the
  `zapret` service, starts each preset as a temporary `winws2.exe` process,
  probes the targets in parallel and restores the service afterwards. The
  service is unavailable for the duration of the check.
- The notification-area tray uses a native Win32 message-only window in
  `src/tray/windows.rs`; **Close to tray** hides the window with `ShowWindow`.

## Strategy presets

`strategies/*.strategy` are generated from the Linux presets with the
`--wf-tcp-out=80,443,2053,2083,2087,2096,8443` and
`--wf-udp-out=443,19294-19344,50000-50100` capture filters restored. The Linux
presets were adapted from Flowseal's `general*.bat` files; game-filter and
YouTube-WS profiles use the default (disabled) variables, so they are not part
of the generated presets.

`strategy.args` is written to `%LOCALAPPDATA%\zapret-hub\strategy.args` (the
manifest value `%LOCALAPPDATA%` is expanded by the app). The engine bundle
itself can stay read-only.

## Check script

`check/run-strategy.ps1` mirrors the Linux `run-strategy.sh` output format:
`probe<TAB>id<TAB>target<TAB>protocol<TAB>status` and
`failed<TAB>id<TAB>message`. It requires Windows PowerShell 5.1+ and `curl.exe`.
