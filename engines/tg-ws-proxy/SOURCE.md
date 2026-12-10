# tg-ws-proxy

Vendored from [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy)
(MIT), commit `3fc8b9ee984fc36f52d59b2323735dc8d681864d` (2026-12-10).

The `proxy/` package is copied as-is. The app runs it with
`python -m proxy.tg_ws_proxy` inside a `uv`-managed environment created from
`requirements.txt`; only the headless CLI is used (no GUI or tray extras from
the upstream project).

Generated files (`__pycache__`, `*.pyc`) are not shipped.
