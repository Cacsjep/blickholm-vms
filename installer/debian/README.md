# Packages for Debian and Ubuntu

| Package | What it is |
| --- | --- |
| `blickholm-vms-management` | the management server; brings the system's Postgres with it |
| `blickholm-vms-recording` | the recording server, with `bh-worker`, which it starts to look for motion |
| `blickholm-vms-failover` | the same programs in the failover role; not together with `-recording` |
| `blickholm-vms-common` | tray app, `bh-ctl`, `bh-setup`, the page, the icon; needed by each of the others |

`-recording` and `-failover` both carry the programs and the unit. They conflict, so dpkg never has both, there is no file conflict, no fifth package to hand to apt, and a management server does not carry the recording program.

For Ubuntu 22.04 and 24.04, Debian 12 and 13. The tray app needs WebKitGTK 4.1, whose oldest releases are Ubuntu 22.04 and Debian 12.

## Build

```sh
cargo build --release --workspace --exclude bh-sim-device --locked   # that one is a test program
BH_MAINTAINER="Blickholm <address>" sh installer/debian/build.sh --version 0.1.0 --binaries target/release --output dist
```

**Build the programs on the oldest system they shall run on (Ubuntu 22.04).** A program built on Ubuntu 24.04 needs its C library and does not start on Debian 12 or Ubuntu 22.04. `build.sh` reads the needed version from the programs and writes it into `Depends`, so apt refuses with that reason.

Signing is not done yet; its place in `build.sh` is marked.

## Install

```sh
sudo apt install ./blickholm-vms-common_<v>_amd64.deb ./blickholm-vms-management_<v>_amd64.deb
```

Nothing is asked. Settings, database and certificate are made and the service starts; then open `https://127.0.0.1:7443/` (from another computer: this computer's IPv4 address) and create the administrator. An update is the same command with the new files: it keeps settings, certificate and database.

- **Server without a desktop:** add `--no-install-recommends`. apt installs recommended packages everywhere by default, here GTK and WebKitGTK for the tray app, and a package cannot tell whether there is a desktop. On a recording or failover server this leaves out FFmpeg too, so name it as well (next point).
- **Motion detection** needs FFmpeg 6 or 7, which is recommended by the recording and the failover package: `libavcodec60 libavutil58 libswscale7` on Ubuntu 24.04, `libavcodec61 libavutil59 libswscale8` on Debian 13. Ubuntu 22.04 and Debian 12 have only older ones: the server records there too, but guesses motion from the size of the video.
- **Who may administer:** root and the group `blickholm`. `sudo usermod -aG blickholm <user>`, then sign out and in again. The group may also read the log.
- **Tray app:** starts at sign-in and is in the applications menu; opening it there while it runs shows its window. GNOME on Debian shows tray icons only with the extension `gnome-shell-extension-appindicator`. To switch the start off for everybody, replace the link in `/etc/xdg/autostart/` by a file with the same name that holds `[Desktop Entry]` and `Hidden=true`; an update leaves it alone.
- **A new certificate:** the service reads the file as the user `blickholm-vms`, which may not look into most home folders. Copy it to `/tmp`, let only the group read it (`chgrp blickholm <file>`, `chmod 640 <file>`), and delete it afterwards.
- **A storage on another disk or folder:** it must belong to the user `blickholm-vms`, who must also be able to enter every folder above it:

  ```sh
  sudo install -d -o blickholm-vms -g blickholm -m 0750 /srv/recordings
  ```

  Not below `/home`, `/root`, `/usr`, `/boot` or `/etc`: the unit makes these read-only for the service. It uses `ProtectSystem=full` and not `strict`, because `strict` would refuse every storage outside `/var/lib/blickholm-vms`. A purge does not delete such a storage.
- **Without systemd** (container): nothing is started and nothing fails. When Postgres does not run either, the package says how to prepare the database later.

| Where | What |
| --- | --- |
| `/usr/lib/blickholm-vms/` | the programs, `web` leads to `/usr/share/blickholm-vms/web` |
| `/etc/blickholm-vms/<service>/` | settings, with the database password |
| `/var/lib/blickholm-vms/<service>/` | certificate and data |
| `/var/log/blickholm-vms/<service>/` | log |
| `blickholm-management.service`, `blickholm-recording.service` | the units; the names come from the programs (`bh-service`) |

`<service>` is `management` or `recording`; the failover server is `recording` too.

## Firewall

The packages change no firewall. Where ufw or nftables refuses what comes in, allow this; `192.0.2.0/24` stands for the network of the cameras.

| On | Allow in | For |
| --- | --- | --- |
| management server | TCP 7443 | the page and the recording servers |
| recording and failover server | TCP 7444 | the management server, which passes the video to the page |
| recording and failover server | UDP from the cameras' network, ports 32768 to 60999 | video, and the answers of cameras to a search |

```sh
sudo ufw allow proto udp from 192.0.2.0/24 to any port 32768:60999
sudo nft add rule inet filter input ip saddr 192.0.2.0/24 udp dport 32768-60999 accept
```

The nftables line is for a table `inet filter` with a chain `input`. It is gone after a restart unless it is also in `/etc/nftables.conf`, and a rule in the chain that refuses must come after it.

The service takes free ports from the range of the system, which `sysctl net.ipv4.ip_local_port_range` shows. Without the UDP rule video still works: when nothing arrives for 1.5 seconds the service changes to TCP, so the picture comes later. A search may then find no camera; adding one by its address works. The connections to the cameras go out, which matters only to a firewall that also limits what leaves.

## Remove and purge

- `sudo apt remove <package>` stops and disables the service and keeps settings, certificate, log and database.
- `sudo apt purge blickholm-vms-management blickholm-vms-common` (with every package that is installed) takes all of it away, also the database, the user and the group.
- Postgres stays, because other programs may use it. Remove it **after** the purge (`sudo apt autoremove`): without it our database cannot be dropped.
- What stays: the tray app's own log in each user's `~/.cache/blickholm-vms`. A package does not touch home folders.

A removal keeps a copy of `bh-setup` in `/var/lib/blickholm-vms/`: at the time of a purge the files of all packages are already gone. The purge deletes the copy.

## Test

```sh
sh installer/debian/test.sh dist                      # debian:12 and ubuntu:24.04
sh installer/debian/test.sh dist debian:13 ubuntu:22.04
```

Needs Docker, also from Git Bash on Windows. In a fresh container for each system it installs, starts the services by hand, restarts, updates, removes, changes the recording server into a failover server, purges, and lists what is left over. `dist` must hold one version only.

It does not try systemd (the unit, its restrictions, the restart by exit code 75) or the tray app. Those need a real or virtual machine.
