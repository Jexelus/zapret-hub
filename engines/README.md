# Engines

This directory holds the DPI bypass engines shipped with zapret-hub. The app
bundles `zapret2` from [bol-van/zapret2](https://github.com/bol-van/zapret2) as
the default engine.

## Layout

```
engines/
  zapret2/
    engine.conf    manifest read by the app
    bin/nfqws2     Linux x86_64 engine binary
    LICENSE        upstream MIT license
    SOURCE.md      upstream version, artifact and SHA256
```

## Manifest format

`engine.conf` is a line-based `key = value` file. Blank lines and lines starting
with `#` are ignored; values may be wrapped in single or double quotes.

| Key | Required | Meaning |
| --- | --- | --- |
| `id` | yes | Stable id, also the engine directory name |
| `service` | yes | systemd unit checked with `systemctl is-active` |
| `process` | yes | Process name checked with `pgrep -x` |
| `binary` | yes | Binary invoked with `version_args` |
| `name` | no | UI name, defaults to `id` |
| `version_args` | no | Space-separated version arguments, defaults to `--version` |
| `config` | no | Config path shown in the UI, defaults to `<engine dir>/config` |

Relative `binary` and `config` paths resolve against the engine directory.
Unknown keys are ignored so newer manifests still load.

## Discovery

The app loads `engines/<id>/engine.conf` from the first location that has it:

1. `$ZAPRET_HUB_ENGINE_DIR` (a directory containing engine subdirectories);
2. `engines/` next to the executable (the shipped bundle layout);
3. `engines/` in the source tree (for `cargo run`).

The engine id comes from `$ZAPRET_HUB_ENGINE` and defaults to `zapret2`.
If no bundled manifest is found, the app falls back to the system layout
(`/opt/zapret2/nfq2/nfqws2`, unit `zapret2`, process `nfqws2`).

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

## Current scope

Only the engine binary is bundled. zapret2 configs, Lua strategies and the
systemd unit still come from a normal zapret2 installation (by default
`/opt/zapret2`). Starting, stopping and switching strategies are future work.
