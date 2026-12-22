# Operations and availability

Marks: **decided** (by the owner, with the note: N1 to N29 are the owner's notes, see `docs\architecture.md`; C is the concept, `docs\agents\v1.md`), **[P]** proposed. "Not:" names the rejected alternative. [U] is not checked.

## 1. Installing, and the tray app

- **decided** (N23): the installer sets up what it can know or create. The one of the management server brings Postgres, reachable from the same computer only, creates database, user and password and writes the settings. After it, the technician opens the page and creates the administrator, nothing else. A page asks only what only a person can know.
- **decided** (N23): uninstalling asks once whether the database and the recordings are kept, and says what each choice means. **[P]** Kept is the default, and an uninstall without questions keeps them unless told otherwise.
- **decided** (N19): the tray app is only for the service itself and for what the page cannot do: state, restart, port, certificate, log, and on a recording server the management server's address. Everything else is in the page. No new function of this folder's files goes into the tray app.
- **decided** (N28): the installer opens the UDP port of a recording server in the firewall, the same number as its HTTPS port. **[P]** On Windows the rule names the program, as the one for TCP does today, so a port changed in the tray app needs no new rule. On Debian and Ubuntu the package adds the rule where `ufw` is active and says the port otherwise. Uninstalling removes it. A firewall in between is not ours: then video goes through the management server, and the page says why.
- **decided** (N20): servers are addressed by IPv4 and work in UTC. The page shows the zone and format of the user. **[P]** A server whose clock is more than 2 s off its management server's says so as a part of its state, because recordings, tickets and rules depend on it. We do not set the clock of the computer.
- **decided** (N25): the source is public under PolyForm Noncommercial 1.0.0; commercial use needs a written licence from Blickholm. A contribution from outside needs the agreement that Blickholm may license it commercially. Every dependency must allow this. FFmpeg (LGPL, as separate libraries) is decided (N28); its licence and the patents on codecs are checked before the first sale. **decided** (N29): the product checks no licence for now.
- **decided** (N26): code signing of installers and programs is set aside until the product is near a first customer. It holds nothing back.

## 2. Updates

- **decided** (N7): the system finds out by itself that there is a new version and sends nothing but its own version. Without internet nothing fails or nags, and a file can be given by hand.
- **decided** (N7): the page updates every part, on every machine, with progress and result for each. An update file is checked for the maker's signature before anything runs it.
- **decided** (N29): the update file is signed with a key of our own and refused otherwise. It is built together with central update and is not the code signing of N26. **[P]** Every program carries the public key, and a second one for the day the first is lost. The secret key lies outside the repository and outside CI. An installer started by hand is not touched by this.
- **[P]** Order: parent, child, then its recording servers one by one, so recording never stops everywhere. Each server understands a lower one that is one minor version older. Not: all at once.
- **[P]** The upper server hands out the package. The previous one is kept and comes back when the new one does not report within 5 minutes. Migrations only add. Not: a download at every machine.
- **[P]** A failover server takes over while its recording server is updated. Without one, the page says before the start how long recording will pause.
- **[P]** A small service with the needed rights runs only for an update. Not: full rights for every service all the time.
- **[P]** An update is an action with a job, one item per machine (`ways.md`).

## 3. Statistics and the status overview

- **decided** (N9): every service reports numbers about itself and the management server collects them, with an upper end. A number that says something is wrong is shown with its cause.
- **[P]** Every 10 s in memory for one hour; 5-minute rows for 30 days, hourly ones for 2 years. Not: a time series database.
- **[P]** A number is declared once, like an action: name, unit, sentence, and the limits from which it warns. The page, rules and MCP read that.
- **decided** (N21): the page of the recording servers becomes an overview of their state: at a glance whether each is well, its load, its storage and how far the archive reaches, its cameras and what is wrong, its failover. It grows out of the list that exists, same page, same rows. OpenXClient's status views are studied before it is built.
- **[P]** What the overview needs of the base: state and causes per part (exists in `bh-node`), the ready state of a server's cameras (`model.md` 7), free space and the oldest recording per storage.

## 4. Two logs and one bundle

- **decided** (N10): the service log as files, written by `bh-log` only, and the audit log in Postgres, written by the management server, only added to. No third.
- **decided** (N10): one action, in the page or the tray app, collects logs, versions, states and settings without secrets of every service into one file.
- **[P]** The management server collects it over the open connections, children included, and the file names who did not answer and why. Not: a shared folder.
- **[P]** A request carries an id from the first server to the last, and each log line about it names that id. So one click can be followed through three services.
- **[P]** The audit log is kept 1 year unless set otherwise. Taking the bundle and changing how long it is kept are entries in it.

## 5. Scale

- **decided** (N12): thousands of devices in a system, 200 to 300 cameras on a recording server, measured against Milestone with plain motion detection. Recording never decodes. Lists, pages and queries are built for thousands from the first version.
- **[P]** Three sets for tests exist before the features: 5,000 devices in the database (`cargo xtask test-db`), 300 simulated cameras at one recording server (`cargo xtask load`), two management servers as parent and child. How lists stay fast: `model.md` 7. The budget per camera: `layers.md` 1.

## 6. When a disk fills or fails

How files are written, kept and repaired is in `recording.md`. What the server does when a disk does not play along:

- **[P]** Keeping is the days of the storage or of a rule, and the limit of the storage (`model.md` 3). Losing days to the limit is an event. Not: silently keeping less.
- **[P]** Below the free reserve (5 percent or 50 GB, the smaller) the oldest unlocked recordings go. With only locked ones left, recording stops with an error that names them. Not: deleting those.
- **[P]** Each disk has its own writer and a queue with an upper end. One that hangs for 10 s is taken out (an event), its cameras record to the default storage, or to another one when it is the default itself, and it is tried again each minute. Not: one writer for all.
- **[P]** Encryption of recordings is the disk's (BitLocker, LUKS). Not: ours; a lost key loses everything.

## 7. When a recording server fails

- **decided** (C): failover is the recording server in a second role. Memory cards in the cameras fill the gap afterwards.
- **decided** (N13): the page assigns a failover server or a group to each recording server and shows both side by side.
- **[P]** Both are under the same management server. In a group the first free one takes over. Each holds the configuration beforehand. Not: fetching it in the emergency.
- **[P]** A failover server asks its servers for a sign of life each second and takes over after 10 s (the next in a group 5 s later), unless the management server says that the server still records. With no answer from either it takes over: better twice than not at all. Not: the management server alone decides.
- **[P]** On return the original records first, then the failover server lets go. Not: a second gap.
- **decided** (N29): **the recordings come back.** The returning recording server asks the failover server, fills what was recorded there into its own archive, and then the failover server frees its copy. The page shows the progress, and playback works throughout. The older archive of a failed server is away until it returns.
- **[P]** The backfill is a job (`ways.md`) the system starts by itself, one item per camera, with hours and size left. It goes on after a restart of either side, gives way to live recording and to viewers, and can be paused. How it merges and which server plays: `recording.md` 11.
- **[P]** The failover server keeps its copy until the other confirms it. When its disk fills first, the oldest goes, with an event. A server that comes back with empty disks gets the same. One that is taken out of the system for good leaves the copy where it is, until its time is over.
- **[P]** The timeline is joined from the reports of who recorded when. It shows "recorded, server not reachable" and not a gap.
- What stays hard: 10 to 20 s are missing without memory cards; some cameras refuse a second connection; one failover server has room for one failed server, and the page says so when a group is too small.

## 8. When the management server fails

- **decided** (N29): this is left to the platform: virtual machines, a load balancer, a hot standby outside the product. The management server restarts cleanly, and recording servers carry on without it. We build no standby of our own.
- **decided** (N11): recording and local rules go on. **[P]** Failover and child sites go on too. People who are signed in keep their streams for up to an hour (`access.md` 5). New sign-ins, configuration, the way through the management server and rules across servers stop.
- **[P]** What we do for the platform: a start without a person in under 10 s, no state outside the database, the data folder and the key files, and one address that answers whether the server is well.
- **[P]** A backup is an action: database, keys and settings in one file with a password the person types, and a restore in the installer. Without the key file the camera passwords are lost, so a dump of the database alone is no backup, and the page says so.

End of the guide.
