zapret2 v1.0.8
================

Upstream: https://github.com/bol-van/zapret2
Release:  https://github.com/bol-van/zapret2/releases/tag/v1.0.8
License:  MIT (see LICENSE in this directory)

Bundled artifact
----------------
Release archive: zapret2-v1.0.8.tar.gz
Member:          zapret2-v1.0.8/binaries/linux-x86_64/nfqws2

SHA256 (bin/nfqws2):
64e15c01f1c0d29f4f42f3a069dff635d08d53dde59cf64aaf551672e2749e32

The binary is statically linked and executable without root. The app uses it for
the version probe, for isolated strategy checks and for applying a strategy to
the live service.

Vendored service assets
-----------------------
`install/` contains the upstream init and firewall helpers needed to install a
standalone service:

- `install/init.d/sysv/{zapret2,functions}`
- `install/common/*.sh`
- `install/ipset/{create_ipset.sh,def.sh}` (creates the nft sets, including
  `nozapret`, so the init script can install its jump rules)
- `install/files/fake/*.bin`
- `install/config.template` (upstream config with the WAN interface and
  `NFQWS2_OPT` replaced by placeholders)

They are copied from the same zapret2 v1.0.8 release and are covered by the same
MIT license. `install/install.sh` is specific to zapret-hub: it lays the assets
out under `/opt/zapret2`, writes the config and installs the systemd unit.

To update, replace bin/nfqws2 with the matching upstream artifact, refresh the
`install/` assets from the release and update this file and the hash.
