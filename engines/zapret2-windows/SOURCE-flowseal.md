# Flowseal Windows engine

`engines/zapret2-windows/` bundles the Windows zapret build from

- [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube),
  commit `7c8937de28e0cf6534e565f2ee3820450018e7f0` (2026-12-03, "Version bump");
- upstream zapret/zapret2 by [bol-van](https://github.com/bol-van/zapret) and
  WinDivert by [basil00](https://github.com/basil00/WinDivert).

## Copied files

| Path | Source |
| --- | --- |
| `bin/winws2.exe` | `bin/winws2.exe` |
| `bin/cygwin1.dll` | `bin/cygwin1.dll` |
| `bin/WinDivert.dll` | `bin/WinDivert.dll` |
| `bin/WinDivert64.sys` | `bin/WinDivert64.sys` |
| `bin/*.bin` | `bin/*.bin` fake-packet blobs |
| `lists/` | `lists/` host and IP lists; `lists/ipset-all.txt` is the `.service/ipset-service.txt` snapshot, so the IP profiles work out of the box |
| `lua/` | `lua/` helpers |
| `check/targets.txt` | copied from `engines/zapret2/check/targets.txt` |
| `check/run-strategy.ps1` | written for zapret-hub; mirrors the Linux check runner |
| `LICENSE-flowseal.txt` | `LICENSE.txt` |

`strategies/*.strategy` are generated from the Linux presets in
`engines/zapret2/strategies/` with the `--wf-tcp-out` and `--wf-udp-out`
capture filters restored for `winws2`. The Linux presets were already adapted
from Flowseal's `general*.bat` files; see
[`../zapret2/SOURCE-flowseal.md`](../zapret2/SOURCE-flowseal.md).

`version.txt` mirrors Flowseal's `.service/version.txt` (package version 2.0.0).
`winws2.exe` itself cannot be executed without administrator rights, so the app
reads this file for the displayed version instead of running `--version`.

## Licensing

The bundled package is distributed under the MIT license; the full text is in
`LICENSE-flowseal.txt`. WinDivert binaries are included as-is under LGPLv3 or
GPLv2; see the WinDivert project for source and license terms. `cygwin1.dll` is
part of the Cygwin runtime; its source and license terms are available at
<https://cygwin.com/>. No files were modified.
