"""Entry point for the Nuitka build of the bundled Telegram proxy.

The release workflow compiles this file into a standalone `tg-ws-proxy`
executable, so users do not need Python or a virtual environment.
"""

from proxy.tg_ws_proxy import main


if __name__ == "__main__":
    main()
