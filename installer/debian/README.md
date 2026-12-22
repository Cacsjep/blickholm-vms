# Packages for Debian and Ubuntu

| Package | What it is |
| --- | --- |
| `blickholm-vms-management` | the management server; brings the system's Postgres with it |
| `blickholm-vms-recording` | the recording server |
| `blickholm-vms-failover` | the same program in the failover role; not together with `-recording` |
| `blickholm-vms-common` | tray app, `bh-ctl`, `bh-setup`, the page, the icon; needed by each of the others |

`-recording` and `-failover` both carry the program and the unit. They conflict, so dpkg never has both, there is no file conflict, no fifth package to hand to apt, and a management server does not carry the recording program.

For Ubuntu 22.04 and 24.04, Debian 12 and 13. The tray app needs WebKitGTK 4.1, whose oldest releases are Ubuntu 22.04 and Debian 12.

## Build

```sh
cargo build --release --workspace --locked
BH_MAINTAINER="Blickholm <address>" sh installer/debian/build.sh --version 0.1.0 --binaries target/release --output dist
```

**Build the programs on the oldest system they shall run on (Ubuntu 22.04).** A program built on Ubuntu 24.04 needs its C library and does not start on Debian 12 or Ubuntu 22.04. `build.sh` reads the needed version from the programs and writes it into `Depends`, so apt refuses with that reason.

Signing is not done yet; its place in `build.sh` is marked.

## Install

```sh
sudo apt install ./blickholm-vms-common_<v>_amd64.deb ./blickholm-vms-management_<v>_amd64.deb
```

Nothing is asked. Settings, database and certificate are made and the service starts; then open `https://127.0.0.1:7443/` (from another computer: this computer's IPv4 address) and create the administrator. An update is the same command with the new files: it keeps settings, certificate and database.

- **Server without a desktop:** add `--no-install-recommends`. apt installs recommended packages everywhere by default, here GTK and WebKitGTK for the tray app, and a package cannot tell whether there is a desktop.
- **Who may administer:** root and the group `blickholm`. `sudo usermod -aG blickholm <user>`, then sign out and in again. The group may also read the log.
- **Tray app:** starts at sign-in and is in the applications menu; opening it there while it runs shows its window. GNOME on Debian shows tray icons only with the extension `gnome-shell-extension-appindicator`. To switch the start off for everybody, replace the link in `/etc/xdg/autostart/` by a file with the same name that holds `[Desktop Entry]` and `Hidden=true`; an update leaves it alone.
- **A new certificate:** the service reads the file as the user `blickholm-vms`, which may not look into most home folders. Copy it to `/tmp`, let only the group read it (`chgrp blickholm <file>`, `chmod 640 <file>`), and delete it afterwards.
- **Without systemd** (container): nothing is started and nothing fails. When Postgres does not run either, the package says how to prepare the database later.

| Where | What |
| --- | --- |
| `/usr/lib/blickholm-vms/` | the programs, `web` leads to `/usr/share/blickholm-vms/web` |
| `/etc/blickholm-vms/<service>/` | settings, with the database password |
| `/var/lib/blickholm-vms/<service>/` | certificate and data |
| `/var/log/blickholm-vms/<service>/` | log |
| `blickholm-management.service`, `blickholm-recording.service` | the units; the names come from the programs (`bh-service`) |

`<service>` is `management` or `recording`; the failover server is `recording` too.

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
