## zapret-hub 0.4.6

The bottom-right corner of every tab now shows the application version and the
git build hash, for example `zapret-hub v0.4.6 · build abc1234`. This makes it
easier to confirm which build is running when reporting an issue. Source builds
without git show `dev`.

The active strategy is now recognised when the app runs from a downloaded engine
bundle while the zapret service uses the persistent installation in
`C:\ProgramData\zapret`. The strategy record contains the installed paths, so
the status card used to report every applied preset as `custom`. It now matches
both the bundle and the installed engine.

Clicking **Switch** before the service is installed now shows
`Install zapret2 first` on the Strategies tab instead of silently doing nothing.

Engine downloads now work on Windows machines where Schannel cannot reach the
certificate revocation server. The first request keeps the normal TLS revocation
check; if Windows reports `CRYPT_E_REVOCATION_OFFLINE` (`0x80092013`), the
download is retried with curl's `--ssl-no-revoke` workaround. This fixes the
**Engine files are not downloaded** card failing with `curl (35) schannel: ...
CRYPT_E_REVOCATION_OFFLINE`.

Strategy checks stream results: after **Check all**, every preset card updates
as soon as that preset finishes instead of waiting for the whole batch. On Linux
the sandbox script's stdout is read line by line; on Windows the elevated check's
`results.tsv` is polled while it runs. The progress notice shows how many presets
are already checked and reminds that the Windows service is paused.

Settings is split into **Appearance**, **Window**, **Startup** and **Paths**
categories. **Appearance** holds the theme, **Window** the close-to-tray
behavior, **Startup** the application and Telegram proxy autostart, and **Paths**
the **Open** buttons for the engine and strategies folders. Before the service
is installed the paths point at the downloaded bundle; after **Install service**
they switch to the persistent installation (`C:\ProgramData\zapret` or
`/opt/zapret2`).

zapret-hub still works as a single executable. The DPI engine, strategies and
the Telegram proxy are downloaded from GitHub on demand with a button and
unpacked into the system temporary directory, so no folders have to sit next to
the exe.

### Downloads

- `zapret-hub.exe` — recommended for Windows: standalone executable, no folders
  required. Engines are downloaded from the **Download engine** button.
- `zapret-hub-0.4.6-windows-x86_64.zip` — offline bundle with `engines/`
  already inside; use it when the target machine has no internet access.
- `zapret-hub-0.4.6-linux-x86_64.tar.gz` — Linux build with `engines/`; it can
  also run with the engine folder removed and download the bundle in-app.
- `zapret-hub-0.4.6-engines-windows-x86_64.zip` and
  `zapret-hub-0.4.6-engines-linux-x86_64.tar.gz` — the engine bundles the app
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
4. **Settings → Paths** opens the engine or strategies folder in the file
   manager. **Settings → Startup** controls autostart for the app and the
   Telegram proxy.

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
