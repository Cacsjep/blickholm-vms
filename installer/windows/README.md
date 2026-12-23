# The Windows installer

`build.ps1` makes two files in `installer\out\`:

| File | What it is |
| --- | --- |
| `BlickholmVMS-<version>-x64.exe` | what a person gets: installs what is missing from Microsoft (WebView2, Visual C++ runtime; both are inside, no internet needed), then opens the window of the MSI |
| `BlickholmVMS-<version>-x64.msi` | the product alone, for software distribution; WebView2 and the C++ runtime must be there already |

Both speak English and German and take the language of Windows; every other language gets English. German on any Windows: `msiexec /i <msi> TRANSFORMS=:1031`.

| Source | Subject |
| --- | --- |
| `product\Product.wxs` | name, version, update, the parts to choose, what an unattended call may say |
| `product\Files.wxs`, `Services.wxs`, `Firewall.wxs`, `Tray.wxs` | what is put in place |
| `product\Setup.wxs`, `Remove.wxs` | the calls of `bh-setup`, and how they are taken back |
| `product\Dialogs.wxs`, `DialogsEnd.wxs` | the windows |
| `texts\` | every text, English and German |
| `bundle\` | the `.exe` around the MSI |

## Build

Needs Windows x64, the .NET SDK, and WiX 5.0.2 (`dotnet tool install --global wix --version 5.0.2`). The script adds the four WiX extensions in the same version when they are missing.

```powershell
cargo build --release --workspace --exclude bh-sim-device --locked
.\installer\windows\build.ps1 -Binaries target\release
```

`bh-sim-device` is a test program. Built together with the others, its features would get into the programs that are shipped.

- `-Version` (else from `Cargo.toml`; three numbers), `-Output`, `-Cache` (downloads, else in the temporary folder; it is kept).
- **FFmpeg** must be in `installer\out\ffmpeg\windows-x64`, or the script stops: CI builds it (`.github\workflows\ffmpeg.yml`), locally `bash tools/ffmpeg/build.sh` does (needs Docker). `-Ffmpeg <folder>` takes the three DLLs `avutil-59.dll`, `swscale-8.dll` and `avcodec-61.dll` from elsewhere.
- **What is fetched is checked:** Postgres against the SHA-256 pinned in `build.ps1` (a new version needs a new value), the two files of Microsoft by their signature, because their addresses always give the newest file. The output of the build names version and SHA-256 of what it carried. Delete the cache to get newer ones.
- **`assets\blickholm.ico`** (inside: 16, 20, 24, 32, 40, 48, 64 and 256 pixels, 32 bit) and **`assets\blickholm.png`** (64 x 64 pixels) are made from `web\brand\favicon.svg`, never redrawn. Without them the script stops.
- **Signing** is not done yet. Its one place is `Invoke-Signing` in `build.ps1`. It gets our programs, the MSI and the bundle, not the files of Postgres and FFmpeg.

## What it brings from others

The addresses and versions are at the top of `build.ps1`, those of FFmpeg in `tools\ffmpeg\build.sh`.

| Part | Version | From | Installed |
| --- | --- | --- | --- |
| Postgres | 16.16, Windows x64 | the zip archive of EDB (`get.enterprisedb.com`), without tools and documentation | with a management server |
| Visual C++ 2015-2022 runtime, x64 | the newest 14.x on the day of the download | Microsoft (`aka.ms/vs/17/release/vc_redist.x64.exe`); Postgres needs it | silently, when none from 14.40 on is there |
| WebView2 runtime, x64 | the newest on the day of the download | Microsoft (Evergreen Standalone Installer) | silently, when none is there for the whole computer |
| FFmpeg, x64 | see `tools\ffmpeg\build.sh` | our own build of the unchanged source | with a recording server, in `ffmpeg\` beside `bh-worker.exe` |

**Licence of FFmpeg:** GNU LGPL 2.1 or later. Its text (`COPYING.LGPLv2.1`, `LICENSE.md`) is installed beside the DLLs, and `SOURCE.txt` there says where the source is: at `ffmpeg.org`, and with every release of Blickholm VMS. Anyone may replace the DLLs by their own build of the same major versions.

## Install

The person says what the computer is: management server, recording server or failover server. Recording and failover exclude each other. Nothing else is asked. At the end the tray app starts, and a first management server offers to open its web page.

Without a window, as administrator:

```powershell
BlickholmVMS-0.1.0-x64.exe /quiet BH_ROLES=management,recording
```

| Property | Meaning |
| --- | --- |
| `BH_ROLES` | `management`, `recording`, `failover`, or `management` with one of the others. Needed for a first installation without a window |
| `BH_PORT_MANAGEMENT`, `BH_PORT_RECORDING` | the port in new settings (else 7443, 7444). Settings that exist keep theirs |
| `BH_REMOVE_DATA=1` | only with `/uninstall`: deletes the data too |

`/passive` shows only the progress. `/log <file>` says where the log goes, else it is in `%TEMP%`. The MSI takes the same properties: `msiexec /i <msi> /qn /l*v <log> BH_ROLES=recording`.

| Where | What |
| --- | --- |
| `C:\Program Files\Blickholm VMS\` | programs, `web\`, `postgres\` with a management server, and `bh-worker.exe` (looks for motion) and `ffmpeg\` with a recording server |
| `C:\ProgramData\Blickholm VMS\<service>\` | settings, certificate, log, data |
| `C:\ProgramData\Blickholm VMS\postgres\` | the database |
| Services | `BlickholmManagement`, `BlickholmRecording` (LocalSystem), `blickholm-vms-postgres` (NetworkService). Ours start again after a failure and after exit code 75 |
| Firewall | "Blickholm VMS Management Server", "Blickholm VMS Recording Server": incoming TCP for that program, on whichever port it is set to. "Blickholm VMS recording server: video from cameras (UDP)": incoming UDP for `bh-recording.exe` on any port, because it picks the ports itself. All from any address, in all network profiles. Where a group policy ignores local rules, the administrator must add them there |
| Start menu, common Startup folder | the tray app, once for each service |

## Update, repair, other role

- **Change the role:** run the same installer again, or *Change* in Windows' list of apps, then *Change role*: the page of the first installation, with what the computer is now. What is added gets its service, tray app and firewall rule; what is unticked loses them and keeps its data. Between recording and failover only the setting changes, and the service restarts. The page shows what was chosen in the installer last, not a role changed at the service itself.
- **Update:** run the newer installer. Roles, settings, certificates and database stay. When it fails, the old version comes back. An older installer over a newer version is refused.
- **Repair:** the same window, *Repair*. *Uninstall* in Windows' list of apps opens it too. A repair stops the services and Postgres, puts the programs back and starts all of them again; settings and data stay.
- **Change the role without a window:** only with the MSI, by its parts `Management`, `Recording`, `RoleActive`, `RoleFailover`; `BH_ROLES` counts only at the first installation. From recording to failover: `msiexec /i <msi> /qn ADDLOCAL=RoleFailover REMOVE=RoleActive REINSTALL=Recording`.
- The tray apps of all signed-in people are ended. That of the person who installs starts again at once, those of others at their next sign-in.

## Uninstall: what is left

| Left on the computer | Data kept (default) | Data removed |
| --- | --- | --- |
| `C:\ProgramData\Blickholm VMS\`: settings, certificates, logs, the database and the password of its administrator | yes | no |
| `%LOCALAPPDATA%\Blickholm VMS\` of the person who uninstalls (tray app: log, language, web view) | yes | no |
| The same folder of other people who used the tray app | yes | **yes**, delete by hand |
| Programs, services, firewall rules, shortcuts, registry values | no | no |
| Microsoft WebView2, Visual C++ runtime | yes | yes: other programs may use them |

- "Removed" takes all data of ours, also that of a role this computer had before.
- Deleted data does not come back when a later step of the removal fails.

## Test without a person

```powershell
.\installer\windows\test.ps1 -Bundle installer\out\BlickholmVMS-0.1.0-x64.exe -Logs logs
```

As administrator, on a computer for tests: it installs management and recording server, looks at everything put in place, registers the recording server, restarts, installs again, repairs, uninstalls with the data kept, installs over it, and uninstalls with the data removed. **It deletes the data**, so it refuses to start where anything of the product is there already. It does not see the windows, German, an update to a higher version or a change of role: those are below.

## Try it by hand

On a fresh virtual machine, with a snapshot, once in English and once in German:

1. Each choice alone, and management with recording and with failover. `sc.exe qfailure BlickholmManagement` and `sc.exe qfailureflag BlickholmManagement` show the restart and the flag.
2. Restart from the tray app: the service comes back. Restart of the computer: services and tray apps are there.
3. Change the port in the tray app: the page is reachable from another computer.
4. `/quiet` with and without `BH_ROLES`, with both `recording` and `failover` (refused), without internet.
5. Update to a higher version with data in it; the older installer afterwards (refused).
6. A failure: put a file into an otherwise empty `C:\ProgramData\Blickholm VMS\postgres\` first. The installation is taken back, and *Open the log* leads to the reason.
7. Change the role: add management to a recording server, take it away again, switch to failover and back. Look at the services, the startup shortcuts and `role` in the settings each time.
8. Settings that name a database elsewhere, kept from before: the installation goes through and the management server starts.
9. Uninstall with data kept, install again: the administrator is still there. Uninstall with data removed: compare with the table above.
