# Flowseal strategy data

The strategy presets, host lists, Lua helpers, fake-packet blobs and target
list in this directory are adapted from
[Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube)
(MIT), commit `7c8937de28e0cf6534e565f2ee3820450018e7f0` (2026-12-03).

| Copied from | Used as |
| --- | --- |
| `lists/*.txt` | `lists/` — host and IP lists referenced by the strategies |
| `lua/*.lua` | `lua/` — blob loader and zapret Lua helpers |
| `bin/*.bin` | `bin/` — fake-packet blobs loaded by `lua/blobs.lua` |
| `utils/targets.txt` | `check/targets.txt` — default endpoints for strategy checks |
| `general*.bat` | `strategies/flowseal-*.strategy` |

## Adaptations

The Windows strategies are `winws2` command lines. The `.strategy` files keep
the profile blocks (`--template`, `--import`, `--filter-*`, `--payload`,
`--lua-desync`) and drop Windows-only pieces:

- `--wf-tcp-out` / `--wf-udp-out`: traffic selection is done by the Linux
  firewall setup, not by the engine;
- `%YoutubeWS*%` placeholders and the `GameFilter TCP/UDP` profiles, which
  depend on `service.bat` toggles;
- per-user list files (`*-user.txt`), which Flowseal creates at first run.

`%LISTS%` and `%LUA%` are replaced with the `<LISTS>`, `<LUA>` and `<BIN>`
placeholders that zapret-hub expands against the engine directory.

## License

`LICENSE-flowseal.txt` is the upstream MIT license. The Lua files originate
from the zapret project by [bol-van](https://github.com/bol-van/zapret2).
