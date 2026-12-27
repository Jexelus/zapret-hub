## zapret-hub 0.4.11

### Fixed

- The bundled `tg-ws-proxy` executable is now recognized by the proxy
  liveness check. Previously only the Python module (`-m proxy.tg_ws_proxy`)
  was detected, so an already running binary proxy adopted at startup was
  reported as lost two seconds later and written to the watchdog log as
  `telegram proxy connection lost`. Stopping an adopted binary proxy now also
  waits for the process to exit correctly.
- Changing the Telegram proxy settings while it is running now stops the old
  instance before replacing its configuration, so the stop check matches the
  running port and secret.
- Informational `lifecycle` watchdog entries (such as `watchdog started` and
  log-directory changes) no longer include a full backtrace. Error entries
  (`connection`, `check`, `panic`) still capture one.

### Watchdog log

Connection, strategy check, panic and lifecycle errors are now written to
`/tmp/zapret-hub/watchdog.log` (`%TEMP%\zapret-hub\watchdog.log` on Windows).
Each entry contains the UTC time, the kind (`connection`, `check`, `panic` or
`lifecycle`), a context and the error details; error entries also include a
full backtrace captured at the moment of the failure, while `lifecycle` entries
omit it. Release builds keep their symbols so backtraces contain
function names. Entries older than seven days are removed automatically, whole
blocks together with their backtraces.

The watchdog records unexpected service drops between status polls, service and
Telegram proxy start/stop failures, proxy crashes, failed target probes, failed
strategy checks or installs, and repository or engine load errors. Actions you
start yourself (stopping or restarting the service, applying a strategy) do not
produce false "connection lost" entries.

### Cancellable strategy checks

Checks can now be cancelled, both for a single preset and for the whole series.
While a check is running, **Check** on the card turns into **Cancel**, the check
modal shows **Cancel check**, and **Check all** gets a **Cancel** button next to
it. Completed presets keep their results and unfinished ones are marked as
cancelled. On Linux the check script receives `SIGTERM`, so its cleanup trap
removes the network namespace, the nftables rules and `nfqws2`. On Windows the
elevated script cannot be stopped from outside and finishes by restoring the
service while the interface already shows the cancellation.

### Custom locations in Settings → Paths

**Settings → Paths** now shows the full watchdog log file path and lets you set:

- **Custom engine folder** — an engine directory with `engine.conf` or a root
  containing engine folders; it is searched first and the default locations
  remain as fallbacks. Saved as `engine_path`.
- **Custom strategies folder** — a folder with `*.strategy` files or a
  repository with a `strategies/` subfolder. Custom presets take priority over
  bundled and repository presets. Saved as `strategies_path`.
- **Logs folder** — the folder for `watchdog.log`; changing it moves the
  watchdog, including the panic hook, to `<folder>/watchdog.log`. Saved as
  `log_dir`.

A leading `~` is expanded to the home directory. **Apply** saves the path,
**Auto** or an empty field returns to the automatic choice.

### Downloads

- `zapret-hub.exe` — recommended for Windows: standalone executable, no folders
  required. Engines are downloaded from the **Download engine** button.
- `zapret-hub-0.4.11-windows-x86_64.zip` — offline bundle with `engines/`
  already inside; use it when the target machine has no internet access.
- `zapret-hub-0.4.11-linux-x86_64.tar.gz` — Linux build with `engines/`; it can
  also run with the engine folder removed and download the bundle in-app.
- `zapret-hub-bin-0.4.11-1-x86_64.pkg.tar.zst` — Arch Linux package (also
  available through the pacman repository).
- `zapret-hub-0.4.11-engines-windows-x86_64.zip` and
  `zapret-hub-0.4.11-engines-linux-x86_64.tar.gz` — the engine bundles the app
  downloads automatically. Manual download is only needed for mirrors.
- `.sha256` files are provided for every archive and executable.

### First run

1. Run `zapret-hub.exe`.
2. On the **Engine** tab press **Download engine** (or press **Download proxy**
   on the **Telegram** tab if only the proxy is needed). The app downloads the
   bundle for its version from this release and unpacks it into
   `%TEMP%\zapret-hub\engines` (`/tmp/zapret-hub/engines` on Linux).
3. Press **Install service**. On Windows the engine is copied to
   `C:\ProgramData\zapret`; on Linux to `/opt/zapret2`. The service keeps
   working even if the temporary folder is cleaned later.
4. **Settings → Paths** opens the engine, strategies or watchdog log folder in
   the file manager and lets you choose custom locations. **Settings → Startup**
   controls autostart for the app and the Telegram proxy. **Settings → Language**
   switches the interface language.

### Notes

- The temporary download can be removed by the OS or manually; the app offers
  the download button again and the installed service keeps running.
- Python is not required: the Telegram proxy ships as a compiled `tg-ws-proxy`
  executable inside the engine bundle.
- **Settings → Startup → Start with the system** registers the app at
  sign-in. **Start Telegram proxy on launch** is available only with app
  autostart enabled and starts the bundled proxy together with the app.
- A custom bundle mirror can be set through the `ZAPRET_HUB_ENGINE_BUNDLE_URL`
  environment variable (the value is used as the complete download URL).

### Requirements

- Linux: x86_64, systemd (glibc 2.35+), Wayland or X11, nftables or iptables,
  root access via `sudo -n` or `pkexec`.
- Windows: 10/11 x86_64; administrator rights through UAC for service and
  strategy operations.
- Internet access on the first run to download the engine bundle, unless the
  offline zip is used.
