## zapret-hub 0.4.8

### Russian interface

The interface is now available in Russian as well as English. Switch between
**English** and **Русский** in **Settings → Language** (in Russian:
**Настройки → Язык**). The choice applies immediately to the window and the
system tray menu and is saved as `language = en` or `language = ru` in the
settings file. English remains the default.

Translated: tabs and page headings, settings, the engine dashboard and service
controls, target checks, strategies, host lists, the Telegram proxy tab and its
notices, the strategy check modal and the tray menu. Technical tokens such as
`nfqws2`, `winws2.exe`, protocol labels `HTTP`/`TLS1.2`/`TLS1.3`, paths and
commands are left unchanged.

### Downloads

- `zapret-hub.exe` — recommended for Windows: standalone executable, no folders
  required. Engines are downloaded from the **Download engine** button.
- `zapret-hub-0.4.8-windows-x86_64.zip` — offline bundle with `engines/`
  already inside; use it when the target machine has no internet access.
- `zapret-hub-0.4.8-linux-x86_64.tar.gz` — Linux build with `engines/`; it can
  also run with the engine folder removed and download the bundle in-app.
- `zapret-hub-bin-0.4.8-1-x86_64.pkg.tar.zst` — Arch Linux package (also
  available through the pacman repository).
- `zapret-hub-0.4.8-engines-windows-x86_64.zip` and
  `zapret-hub-0.4.8-engines-linux-x86_64.tar.gz` — the engine bundles the app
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
   Telegram proxy. **Settings → Language** switches the interface language.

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
