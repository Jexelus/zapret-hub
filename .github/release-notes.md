## zapret-hub 0.2.0

Windows support is out of preview: releases now include a Windows build with
`zapret-hub.exe`, the vendored `engines/` (winws2, WinDivert, lists, Lua and
presets), a native notification-area icon and per-user autostart. Linux builds
continue as before.

### Downloads

- `zapret-hub-0.2.0-windows-x86_64.zip` — recommended for Windows: unpack it
  and run `zapret-hub.exe`. Keep the `engines/` directory next to the exe.
- `zapret-hub.exe` — standalone executable (still needs an `engines/` directory
  next to it).
- `zapret-hub-0.2.0-linux-x86_64.tar.gz` — Linux build; unpack and run
  `./zapret-hub`.
- `.sha256` files are provided for every archive and executable.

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
   sha256sum -c zapret-hub-0.2.0-linux-x86_64.tar.gz.sha256
   tar -xzf zapret-hub-0.2.0-linux-x86_64.tar.gz
   cd zapret-hub-0.2.0-linux-x86_64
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
- The Telegram proxy needs Python 3; use **Install dependencies** on the
  Telegram tab once.
