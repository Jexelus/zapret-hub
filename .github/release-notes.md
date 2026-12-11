## zapret-hub 0.3.0

The Telegram proxy now ships as a native executable built from the vendored
sources with Nuitka. Python and a virtual environment are no longer required on
the target machine; the app detects the bundled binary automatically and keeps
the Python fallback for source builds.

### Downloads

- `zapret-hub-0.3.0-windows-x86_64.zip` — recommended for Windows: unpack it
  and run `zapret-hub.exe`. Keep the `engines/` directory next to the exe.
- `zapret-hub.exe` — standalone executable (still needs an `engines/` directory
  next to it).
- `zapret-hub-0.3.0-linux-x86_64.tar.gz` — Linux build; unpack and run
  `./zapret-hub`.
- `.sha256` files are provided for every archive and executable.

### Telegram proxy

- `engines/tg-ws-proxy/` contains a ready-to-run `tg-ws-proxy`
  (`tg-ws-proxy.exe` on Windows). **Install dependencies** is not needed.
- The binary is a onefile build: on first start it unpacks itself into the
  system temporary directory and runs from there. The proxy still keeps its
  working directory in `engines/tg-ws-proxy/`.
- When the binary is missing (source builds), the app falls back to the Python
  package and the `Install dependencies` setup as before.

### Windows

1. Unpack the zip and run `zapret-hub.exe`.
2. The app asks for UAC when installing or controlling the `zapret` service.
3. `engines/zapret2-windows/` must stay next to the executable; the active
   strategy record is stored in `%LOCALAPPDATA%\zapret-hub\strategy.args`.
4. **Settings → Start with the system** registers the app at sign-in.
   **Start Telegram proxy on launch** is available only with app autostart
   enabled and starts the bundled proxy together with the app.

### Linux

1. Verify and unpack the tarball:

   ```bash
   sha256sum -c zapret-hub-0.3.0-linux-x86_64.tar.gz.sha256
   tar -xzf zapret-hub-0.3.0-linux-x86_64.tar.gz
   cd zapret-hub-0.3.0-linux-x86_64
   ./zapret-hub
   ```

2. `engines/` is already next to the binary in the archive.
3. **Settings → Start with the system** writes an XDG autostart entry;
   the Telegram proxy toggle is available only with app autostart enabled.

### Requirements

- Linux: x86_64, systemd (glibc 2.35+), Wayland or X11, nftables or iptables,
  root access via `sudo -n` or `pkexec`.
- Windows: 10/11 x86_64; administrator rights through UAC for service and
  strategy operations.
- Python is not required for the Telegram proxy in release builds.
