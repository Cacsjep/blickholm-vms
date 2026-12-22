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
cargo build --release --workspace --locked
.\installer\windows\build.ps1 -Binaries target\release
```

- `-Version` (else from `Cargo.toml`; three numbers), `-Output`, `-Cache` (downloads, else in the temporary folder; it is kept).
- **First run:** three SHA-256 values at the top of `build.ps1` are empty. The script downloads, prints the hashes and stops. Check the files as the comment there says, fill the values in, start again.
- **`assets\blickholm.ico`** (16, 24, 32, 48, 64, 256 pixels) and **`assets\blickholm.png`** (64 pixels) are made from `web\brand\favicon.svg`, never redrawn. Without them the script stops.
- **Signing** is not done yet. Its one place is `Invoke-Signing` in `build.ps1`.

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
| `C:\Program Files\Blickholm VMS\` | programs, `web\`, and `postgres\` with a management server |
| `C:\ProgramData\Blickholm VMS\<service>\` | settings, certificate, log, data |
| `C:\ProgramData\Blickholm VMS\postgres\` | the database |
| Services | `BlickholmManagement`, `BlickholmRecording` (LocalSystem), `blickholm-vms-postgres` (NetworkService). Ours start again after a failure and after exit code 75 |
| Firewall | "Blickholm VMS Management Server", "Blickholm VMS Recording Server": incoming TCP for that program, on whichever port it is set to |
| Start menu, common Startup folder | the tray app, once for each service |

## Update, repair, other role

- **Update:** run the newer installer. Roles, settings, certificates and database stay. When it fails, the old version comes back. An older installer over a newer version is refused.
- **Repair:** run the same installer again, or "Uninstall" in Windows' list of apps: both open the window with *Repair* and *Uninstall*.
- **Another role:** uninstall, keep the data, install again and choose anew.
- The tray apps of all signed-in people are ended. That of the person who installs starts again at once, those of others at their next sign-in.

## Uninstall: what is left

| Left on the computer | Data kept (default) | Data removed |
| --- | --- | --- |
| `C:\ProgramData\Blickholm VMS\`: settings, certificates, logs, the database and the password of its administrator | yes | no |
| `%LOCALAPPDATA%\Blickholm VMS\` of the person who uninstalls (tray app: log, language, web view) | yes | no |
| The same folder of other people who used the tray app | yes | **yes**, delete by hand |
| Programs, services, firewall rules, shortcuts | no | no |
| Microsoft WebView2, Visual C++ runtime | yes | yes: other programs may use them |

- The data of a service that is not installed now, kept from an earlier time, is not touched.
- Deleted data does not come back when a later step of the removal fails.

## Try it by hand

On a fresh virtual machine, with a snapshot, once in English and once in German:

1. Each choice alone, and management with recording and with failover. `sc.exe qfailure BlickholmManagement` and `sc.exe qfailureflag BlickholmManagement` show the restart and the flag.
2. Restart from the tray app: the service comes back. Restart of the computer: services and tray apps are there.
3. Change the port in the tray app: the page is reachable from another computer.
4. `/quiet` with and without `BH_ROLES`, with both `recording` and `failover` (refused), without internet.
5. Update to a higher version with data in it; the older installer afterwards (refused).
6. A failure: put a file into an otherwise empty `C:\ProgramData\Blickholm VMS\postgres\` first. The installation is taken back, and *Open the log* leads to the reason.
7. Uninstall with data kept, install again: the administrator is still there. Uninstall with data removed: compare with the table above.
