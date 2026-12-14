## zapret-hub 0.4.7

### Linux DPI bypass fix

The bundled zapret2 installation now ships the missing upstream
`ipset/create_ipset.sh` and `def.sh` helpers. Without them the init script
could not create the `nozapret` nft set, the firewall jump rules were never
installed and DPI bypass did not work at all — Discord hung on
"Checking update" on Linux. Existing installations that lack these helpers are
now detected and offered a repair.

Isolated strategy checks now actually isolate the tested preset: the
`nfqws2` engine and the probes run inside the throwaway network namespace
(NFQUEUE queues are per network namespace), and hostnames are resolved on the
host and pinned with `curl --resolve`. Previously both the engine and the
probes ran on the host, so every strategy falsely reported errors against the
active service. In a full run against Discord most presets now pass 12/12
probes; three `fake-tls-auto` variants still fail against Discord on this
network.

### Licensing and packaging

- The project is now licensed under MIT (`LICENSE`).
- Arch Linux: the release workflow builds `zapret-hub-bin` and publishes a
  pacman repository on GitHub Pages. Add it with the single command from the
  README, then install with `yay -S zapret-hub-bin` (or
  `sudo pacman -S zapret-hub-bin`). Updates work through the regular
  `yay -Syu` / `pacman -Syu` flow.
- The built `zapret-hub-bin-<version>-1-x86_64.pkg.tar.zst` and its `.sha256`
  are attached to every GitHub release.

### Downloads

- `zapret-hub.exe` — recommended for Windows: standalone executable, no folders
  required. Engines are downloaded from the **Download engine** button.
- `zapret-hub-0.4.7-windows-x86_64.zip` — offline bundle with `engines/`
  already inside; use it when the target machine has no internet access.
- `zapret-hub-0.4.7-linux-x86_64.tar.gz` — Linux build with `engines/`; it can
  also run with the engine folder removed and download the bundle in-app.
- `zapret-hub-bin-0.4.7-1-x86_64.pkg.tar.zst` — Arch Linux package (also
  available through the pacman repository).
- `zapret-hub-0.4.7-engines-windows-x86_64.zip` and
  `zapret-hub-0.4.7-engines-linux-x86_64.tar.gz` — the engine bundles the app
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
