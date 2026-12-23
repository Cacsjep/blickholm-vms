# Releases

The workflow is `.github\workflows\release.yml`. It builds with the same scripts as CI (`installer\windows\build.ps1`, `installer\debian\build.sh`) and never publishes by itself.

## Make a release

1. Set `version` in `[workspace.package]` of `Cargo.toml`: three numbers, `1.2.3`, because Windows Installer takes nothing else. Run `cargo check` once without `--locked`, so that `Cargo.lock` follows, and commit both.
2. Wait until `ci-success` is green for that commit on `main`. The release workflow does not repeat format, clippy and the tests.
3. Dry run, when wanted: start `release` by hand (*Actions*, *release*, *Run workflow*). It does everything except the release; the files are the artifact `all-files`, kept for 5 days.
4. Tag that commit and push the tag: `git tag v1.2.3`, `git push origin v1.2.3`. An agent does this only when asked for exactly that.
5. The workflow checks that the tag is the version, builds on both systems with `--locked` and without a cache, installs and uninstalls the Windows installer on its runner, installs, updates and purges the packages in containers, writes `SHA256SUMS`, and makes a **draft** release with generated notes.
6. A person downloads the files **from the draft**, goes through the acceptance run below, corrects the notes, and publishes.

The draft holds eight files: `BlickholmVMS-<v>-x64.exe` and `.msi`, four `blickholm-vms-*_<v>_amd64.deb`, the source archive of FFmpeg (its licence asks for it, `tools\ffmpeg\README.md`; it stays attached as long as the release is offered), and `SHA256SUMS` (`sha256sum --check SHA256SUMS`; on Windows compare with `Get-FileHash`).

When something is wrong, delete the draft and the tag, and tag again. Delete the draft also before a run is repeated, or there are two. After publishing, a fix is a new version.

## Signing

Set aside by the owner; the files are not signed. Each system has a marked place, so it can be added without a new design.

| System | What it means | What signing takes | Place |
| --- | --- | --- | --- |
| Windows | SmartScreen warns, and the publisher is unknown | a code signing certificate; its key stays in a hardware token or a signing service, never in the repository | `Invoke-Signing` in `build.ps1`, made ready at the mark in the job `windows` |
| Debian, Ubuntu | a downloaded `.deb` is installed without a check of its origin | a signed apt repository and its key: apt checks the repository, not a single file | the mark in the job `debian` and in `build.sh` |

`SHA256SUMS` finds a broken download. It does not prove who made the files, as it lies beside them.

## Acceptance run

On fresh machines, with a snapshot: Windows, Debian and Ubuntu, with a desktop and systemd, and a second machine for the recording server. The numbers are the points of `docs\agents\v1.md`. More to try on Windows: `installer\windows\README.md`. What was not tried is said first.

Installer, on each system:

- [ ] (1) Management, recording and failover server each install as a service and run again after a restart of the computer. Recording and failover exclude each other.
- [ ] (2) The database is set up without a question. On Windows, a Postgres that was there before is untouched.
- [ ] (3) Update with data in it: settings, certificate, administrator and accepted servers are still there. For the first release: from a lower version built for this.
- [ ] (3) Uninstall with the data removed (Windows), purge (Debian, Ubuntu): only what the installer's README names is left.
- [ ] (4) The page answers over HTTPS only, with a certificate made at the installation.
- [ ] (6) The files come from the draft and their sums fit.

Tray app, on each system, for each service:

- [ ] (7, 17) It starts at sign-in, shows the status of its service, and has the look of the design in dark and light.
- [ ] (8) It restarts the service, and the service comes back.
- [ ] (9, 13) It changes the port, and the page answers on the new one, also from another computer.
- [ ] (5, 10) It exchanges the certificate by choosing a file, and the service shows the new one.
- [ ] (11, 12) It opens the page and the log file.
- [ ] (13) After installing a management server, the page opens and asks only for the administrator.

Two machines, once with Windows and once with Linux as the management server:

- [ ] (14) The address of the management server is entered in the tray app of a recording server and of a failover server. Each appears as newly registered, without a token.
- [ ] (15) It is accepted once, and still belongs to the system after both have restarted.
- [ ] (16) Another computer that reports under the same name is not taken for the accepted one.

End of the guide.
