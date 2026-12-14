# Arch package (`zapret-hub-bin`)

The package is named `zapret-hub-bin` because `zapret-hub` is already used on
the AUR by an unrelated Qt application.

The PKGBUILD installs the prebuilt Linux release from GitHub:

- `/opt/zapret-hub/zapret-hub` and `/opt/zapret-hub/engines/`
- `/usr/bin/zapret-hub` — symlink to the binary above (`current_exe()` resolves
  the symlink, so the bundled `engines/` directory is discovered)
- `/usr/share/applications/zapret-hub.desktop`
- `/usr/share/icons/hicolor/scalable/apps/zapret-hub.svg`
- `/usr/share/licenses/zapret-hub-bin/LICENSE`

## Installation without an AUR account

New AUR account registration is currently closed. The release workflow builds
this package and publishes it as a pacman repository to the `gh-pages` branch.
Enable GitHub Pages once in the repository settings (`Deploy from a branch` →
`gh-pages` / `/`), then add the repository with one command:

```sh
grep -q '^\[zapret-hub\]' /etc/pacman.conf || printf '\n[zapret-hub]\nSigLevel = Optional TrustAll\nServer = https://jexelus.github.io/zapret-hub/$arch\n' | sudo tee -a /etc/pacman.conf
```

Then:

```sh
sudo pacman -Sy && yay -S zapret-hub-bin      # or: sudo pacman -S zapret-hub-bin
```

Updates work through the regular pacman flow: each release updates the
`zapret-hub.db` database and publishes a package with a higher version, so
`yay -Syu` or `sudo pacman -Syu zapret-hub-bin` upgrades it. GitHub Pages/CDN
caching may delay a fresh release by a few minutes. If Pages is not enabled,
the same branch is also readable from
`https://raw.githubusercontent.com/Jexelus/zapret-hub/gh-pages/$arch`. The built
`.pkg.tar.zst` is attached to every GitHub release as well, so a one-off install
works with `sudo pacman -U ./zapret-hub-bin-*-x86_64.pkg.tar.zst`.

## Publishing to the AUR (when registration is open)

1. Create an AUR account and add an SSH public key at
   <https://aur.archlinux.org/account/>.
2. Clone the package repository once:

   ```sh
   git clone ssh://aur@aur.archlinux.org/zapret-hub-bin.git
   ```

3. Copy `PKGBUILD`, `.SRCINFO`, `LICENSE`, `zapret-hub.desktop` and
   `zapret-hub.svg` from this directory into the clone.

4. For a new release, bump the version and checksums (reads the `.sha256`
   asset published by the release workflow and refreshes `.SRCINFO`):

   ```sh
   ./update.sh <version>
   ```

5. Commit and push:

   ```sh
   git add PKGBUILD .SRCINFO LICENSE
   git commit -m "Update to <version>"
   git push
   ```

After that users can install it with `yay -S zapret-hub-bin` directly from the
AUR.

## Local test

```sh
makepkg -f          # builds .pkg.tar.zst in this directory
sudo pacman -U ./zapret-hub-bin-*-x86_64.pkg.tar.zst
```
