# tg-ws-proxy

Vendored from [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy)
(MIT), commit `3fc8b9ee984fc36f52d59b2323735dc8d681864d` (2026-12-10).

The `proxy/` package is copied as-is. Release archives and engine bundles
ship a native `tg-ws-proxy` executable (`tg-ws-proxy.exe` on Windows) built
from these sources with Nuitka in onefile mode; the entry point is
`tg_ws_proxy_entry.py`. The app runs the binary directly, so no Python
installation is required.

Source builds without the binary fall back to `python -m proxy.tg_ws_proxy`
inside a `uv`-managed environment created from `requirements.txt`; only the
headless CLI is used (no GUI or tray extras from the upstream project).

Generated files (`__pycache__`, `*.pyc`, Nuitka build directories) are not
shipped.
