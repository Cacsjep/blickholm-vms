# What the owner asks of the product

Notes from the owner, in the order given. The first two hold from V1 on, for every service, page and tray window. The others are for the phases after V1 and are to be read before designing the video pipeline and the vision layers. A note becomes a rule in `AGENTS.md` or a decision in its section 8 when the work reaches it.

## 1. Error messages say why (from V1 on)

"The camera could not be connected" is not a message. A message says **what** did not work, **why** as exactly as the system knows it, and **what to do**.

- The cause is kept on the whole way from where it happened to the screen: no layer replaces it by a general sentence. Refused connection, time limit, wrong user or password, wrong port, certificate not the remembered one, wrong stream address, codec not supported, no licence at the camera: each is a sentence of its own.
- When the cause is not known, the message says what was tried and what came back (address, port, step, the answer of the other side), not "unknown error".
- The sentence need not be polished. It must let the reader know why.
- Secrets stay out of it (`bh-log` `scrub`), text from a camera is shown as text.

## 2. The user always sees what the system does (from V1 on)

Nothing happens silently, and nothing happens in the background without a sign.

- Every action shows that it runs, then that it ended, or why it did not: a loading state at the thing that changes, not only a toast.
- A change that makes a camera, a driver or a service restart shows that restart with its steps (applying, restarting, connecting, running) until it is over.
- Work the system starts by itself (reconnect, failover, update, migration) is visible in the same way.
- For the services this means: a long action has states that can be asked for or are sent, not one answer at the end.

## 3. Settings show their effect live (vision layers)

While a detector is being set up, the page shows the live value against the setting: for motion, the level reached right now beside the threshold and the sensitivity, and whether the current settings would trigger. The user sees "too sensitive" or "would not trigger" before saving.

## 4. Main stream and sub stream (adding a camera)

Many cameras have a long GOP. When a camera is added, the system tries to get the main stream and also a sub stream, and the analysis uses the sub stream where there is one. The vision layers always decode, so what they decode should be the small stream.

## 5. Vision layers are ordered and build on each other

Layers lie in an order and a layer uses what the layers below it produced, so nothing is invented twice. Example of the order: privacy mask at the bottom, then motion detection, then object detection; a tracker builds on the object detection (or lives in it). The object detector does not bring a motion detector of its own.

## 6. Several languages from day one

The product is built for more than one language from the start, so that nothing has to be pulled out of the code later. English is the language of the code, the log and the fallback; German is the second language from the first page on.

- No text a person reads is typed inside a component or a tray window. Every text has a key and lives in a language file, one file a language; one function gives the text for a key and fills in its values.
- A service does not send a finished sentence only. An error carries a stable code, the values that belong to it (address, port, name) and the English sentence. The page and the tray app show the text of their language for that code and fall back to the English sentence when they have none.
- Log lines stay English.
- Dates, times and numbers are formatted by the page for the language, never by the service.
- A check compares the language files: a key missing in one language is a finding.

## 7. Updates: the system says so, and one place updates everything

- When the system has access to the internet, it finds out by itself that a new version exists and shows it in the page and in the tray app. Without access nothing fails and nothing nags; an update file can be given by hand.
- From the page, the owner updates every part of the system (management server, every recording server, failover servers, tray apps) without going to each machine. Each machine shows its progress and its result as point 2 asks, and a machine that failed says why (point 1).
- What this asks of the base, from V1 on: every service reports its version to the management server; an installer runs without questions and over a running installation; a service can start the update of itself and comes back afterwards; an update file is checked (signature of the maker) before anything runs it; the order is safe (recording servers one after another, so recording never stops everywhere at once).
- The check for a new version sends nothing about the system except the version it has.

## 8. The technician is the user we build for

The person who installs, sets up and repairs the system must like working with it. Every decision is asked: does this save the technician a step, a trip or a guess?

- Few steps, sensible defaults, nothing typed twice, nothing that needs a second tool or a manual to find.
- What goes wrong can be found and fixed on site: points 1 and 2, a log that is easy to open and to send, a state that says which part is not well.
- Work on many machines or many cameras is done once for all of them (point 7 is the first case).
- A page or tray window is judged done only after going through it as the technician would, from a fresh installation.

## 9. Statistics

Every service can report numbers about itself, and the management server collects them, so the page shows the whole system in one place and over time.

- What a service knows best about itself: load of processor, memory and disks, free space and how long the archive reaches, network in and out, per camera the bit rate, frames per second, lost frames and reconnects, per vision layer the time a frame takes, the state of each part (point 2).
- The base is ready for it from V1 on: the status of a service has room for values with a name, a unit and a time, and the management server knows every service it can ask.
- Numbers are kept with an upper end (how long, how fine), never without limit.
- A number that says something is wrong (disk nearly full, frames lost) is shown with its cause as point 1 asks.

## 10. Logs that show what broke, and an audit log

When a customer sends logs, we must see what went on. And the product will need what an enterprise asks for, an audit log first. Not seventeen different logs: exactly two, each with one format.

- **The service log** (what the program did, for us and the technician). Files, one folder a service, written by `bh-log` only, the same line format everywhere, with an upper end in size and age. Files, because the log must work exactly when the database or the network does not. A line that reports a failure carries the cause and the error code (point 1), and what it was doing for whom (which server, which camera, which request), so one line can be followed across services.
- **One bundle for support.** From the page or the tray app, one action collects the logs of every service of the system, the versions, the states and the settings without secrets into one file to send. Nobody goes to each machine (points 7 and 8).
- **The audit log** (who did what, for the customer). In Postgres, one table, written by the management server: who, when, from where, what was changed, the value before and after, and whether it was allowed. Lines are only added, never changed; how long they are kept is a setting. What the tray app changes at a service is reported there too.
- Secrets never reach either log (`scrub`).
- Decided by the lead: these two and no third. A new need (events of cameras, statistics) is data of the product with its own table, not another log.

## 11. Heavy data goes the direct way first; several sites from the start

Decided by the owner: video, audio and archive are not always routed through the management server. A client on the same site as the recording server must not send its video over a management server somewhere else.

- **Direct first.** For live streams, playback and export the client tries the recording server itself. Only when it cannot be reached does the heavy data go through the management server as a relay. The user sees which way is in use (point 2), and a relay that is in use because the direct way failed says why (point 1).
- **The management server stays the place for everything light**: sign-in, configuration, who may see what, where a camera's video is. It tells the client the ways to a recording server (its addresses, in the order to try) and gives it what it needs to be let in there.
- **Several sites.** A system is not one building: recording servers stand at sites, the management server may stand elsewhere, links between sites can be slow or down. A recording server keeps recording and keeps its rules while the management server cannot be reached.
- What this asks of the base: a recording server has more than one address (local, external) and a site it belongs to; a client is recognised at the recording server without asking the management server for every request; a route between services never assumes the other side is near.

## 12. Scale: thousands of devices, a recording server that needs little

- **The system** handles thousands of devices, spread over recording servers.
- **One recording server** handles 200 to 300 cameras, depending on which vision layers run.
- **The measure is Milestone**: with plain motion detection on, its recording server runs a lot of cameras on one machine and takes very little of it. For the simple tasks (recording, motion detection) we reach that.
- What follows for the design, to be measured and not guessed: recording never decodes (the stream is written as it comes); motion detection works on the sub stream (point 4) and does not decode every frame when key frames or a lower rate are enough; the cost of a camera is known as a number (processor, memory, disk per camera) and is part of the statistics (point 9); a test with hundreds of simulated cameras exists before the feature is called done; lists, pages and queries are built for thousands of entries from the first version.

## 13. The central data model, and several sites as one system

How to decide what the owner leaves to the lead: look at how the enterprise systems do it (Milestone first), take the parts that work and make life easier, leave the bad parts. The storage format, the event layer and the vision layers are the lead's to design against these notes; the owner wants one that works for enterprise use and does not care which.

**The model, in the shape from day zero** (like Milestone's, one level higher):

- A **site** holds servers and devices.
- A **device** has one or more **camera sensors**; a sensor has one or more **streams**.
- A stream is **used for** something, and the uses are chosen apart: one for live, one for recording, one for analysis (the vision layers).
- **Recording profiles**: more than one per camera, for example one that keeps 24 hours and one that keeps much longer, each with its stream and its time.
- A device also has **inputs**, **outputs** and a **metadata stream**; all of them are in the model from the start, not added later.
- **Failover** is set in the page: this recording server uses that failover server, or a failover group as in Milestone. Recording servers and failover servers are seen side by side.

**Several sites, one installation.** It must never feel as if multi-site was added later.

- Another Blickholm management server can be added as a **child site** under a parent. Everything is then configured from one page: one tree, the local site first, the remote sites beside it.
- **One set of users.** A child site is managed from the parent: users, roles and rights exist once, at the parent. Nobody keeps four users per site.
- Rights reach down to the part: an administrator gives a sub-administrator one site, or one recording server of a site and not the other.

**Reuse.** The byte format of Milestone's image server protocol can be used for video to the client instead of inventing one, and OpenXClient has Rust code for that side that can be taken over. Copy what works, not what hurts.

## 14. The archive plays from any moment, in any codec

- Recording works the same for every codec the product takes (H.264, H.265, AV1 and what comes), with long and short GOPs.
- Playback starts at **any** time asked for: never "cannot start here because there is no key frame". The player goes back to the key frame before that moment by itself and shows the picture of the moment asked for.
- Moving through the archive works in every way: forward and backward, fast, slow, frame by frame, jumps, across the border of two files and across a gap.
- This is tested for each codec and with long GOPs before recording is called done; a long GOP may make a jump slower, and then the page says what it is doing (point 2), it never fails.

## 15. Changes on many devices at once, and an MCP tool for everything

- **Many at once.** A setting is changed on many cameras in one action: the frame rate of stream 1 on all chosen devices, a profile, a layer. Chosen by hand, by folder, by site or by model (point 16). Each device shows its own progress and result, and one that failed says why and can be tried again (points 1 and 2).
- **MCP from day zero.** Everything a user can do in the page exists as an MCP tool from the day it is built, not later. The agent and MCP are then the last ten percent, not a second product.
- What this asks of every route, from now on: it is described where it is defined (what it does, what it takes, what it gives, who may call it), in a form a tool list is generated from; it works without the page (no step that only the page knows); a change on many things is one call with a list and an answer per item; what must not run without a person's consent says so in the same description.

## 16. Groups of users, folders of cameras

- **User groups**: rights are given to a group, and a user is in one or more groups.
- **Camera folders**: cameras lie in folders, a camera can be in several, and folders can be nested: by building (building A, building C), by site, or as the customer likes.
- **Rights and actions go on folders**: a group may see a folder; a change is sent to a folder (point 15).
- **Chosen by property too**: by site and by camera model, without filing them by hand, so "all cameras of this model" is a thing a right or a change can name.

## 17. Wizards: the page guides

Where a task has several steps or a right order, the page leads through it instead of leaving the user to find the places: add hardware, first set-up of a server, join a site, set up a detector. It should feel natural that such a wizard is there. The rules for building one are in the skill `blickdesign` ("Wizards").

## 18. A layer names its streams, and a decoded stream is shared

(The word is still open: "vision layer" or "image layer". Until the owner chooses, the documents say vision layer.)

- **Each layer says which streams it works on.** A privacy mask is set for one stream or for several streams of a camera. Motion detection takes the smallest stream. The choice is part of the layer's settings, with a sensible default (the smallest stream for analysis, every shown stream for a mask).
- **What is decoded once is used by all.** When several layers, or several other parts, use the same stream, it is fetched and decoded one time and the result is shared inside the server. Nothing decodes the same stream twice, and a second user of a stream costs almost nothing.
- This belongs with point 4 (main and sub stream), point 5 (layers build on each other) and point 12 (cost per camera).

## 19. The tray app is small; the web page is the product

- The tray app is only for the service itself and for what the web page cannot do: state, restart, port, certificate, log, the management server's address on a recording server. The database has no form (point 23). No list of recording servers, no role, no fingerprint, no set-up code.
- Everything else is done in the web page, which is built from the start the way it will look later (sign-in, the system tree as in OpenXClient, the settings views), reduced to what exists.
- A fresh management server needs no set-up code: the first administrator is created in the web page right after installation.
- Everything in the web page can be tested without a person at the computer (a browser driven by a script, the command-line tool, a database made for the run).

## 20. Addresses are IPv4, the UI stays plain

- **Servers are addressed by IPv4 address, never by host name**: what a technician types, what a server remembers of another, what the page shows. A name is only the display name of a server. The management server takes a recording server's address from the connection itself.
- **For later**: the address of a recording server can be changed from its IPv4 address to a full name (FQDN), set by an administrator in the page for that one server. IPv4 stays the default and what the system finds by itself; a name is a deliberate choice, checked when it is set (it must resolve and lead to the same server), and the page says when it stops resolving.
- **Never in the UI**: a certificate fingerprint; chips in a tree; an icon rail at the left; a set-up code. (The skill `blickdesign` holds these with the other UI rules: icon switches for theme and language, dates by region, wizards.)
- **Servers work in UTC**; the page shows times in the user's zone and in the format of the user's region.

## 21. The recording servers page becomes a status overview

For later: the page of the recording servers, today a list to accept and remove them, becomes a real overview of their state, as OpenXClient has one for its servers: per server at a glance whether it is well, its load, storage and how far the archive reaches, its cameras and what is wrong, its failover. It grows out of the list that exists (same page, same rows), fed by the statistics of point 9. Before building it, look at OpenXClient's status views and take their structure.

## 22. Three ways to everything: the page, the smart bar, MCP

Every function of the product is reached in three ways, and all three are fed from one description of that function:

- **The page**: the normal way, by clicking.
- **The smart bar**, as OpenXClient has it: one field to jump anywhere and to start an action by typing (a server, a camera, a view, "accept REC-02", a setting).
- **MCP**: the same functions as tools for the agent and for other programs (point 15).

What this asks from now on: a thing in the tree and an action on it are declared once (name, what it is found by, what it does, who may do it), and the tree, the search, the smart bar and the MCP tool list all read that declaration. Nothing is written three times. The search at the foot of the tree is the first step toward the smart bar. Before building it, look at OpenXClient's smart bar and take what works.

## 23. The installer sets up the database; nobody types a connection

After the installer has run, the technician opens the web page and creates the administrator. Nothing else.

- The installer of the management server installs Postgres (its own instance, on a port of its own, reachable from the same computer only), creates the database and a user for the service with a password it generates, writes the connection into the service's settings and starts the service. The password is shown to nobody and typed by nobody.
- **The tray app has no database form.** It shows the database as a part of the state: in order, or what is wrong, why, and what to do. The connection is not something a user changes.
- For repair and for the rare installation with a database elsewhere, the command line (`bh-ctl management database ...`) stays, and the installer can be given the connection as a parameter for an unattended installation. That is for experts and is not in any page.
- Uninstalling asks once whether the database and the recordings are kept or removed, and says what each choice means.
- The same thought for every later part: what the installer can know or create, it sets up; a page asks only what only a person can know.

## 24. Camera drivers are a layer of their own

A device is reached through a **driver**, and the heart of the product never knows which one.

- Drivers from the start: **ONVIF** (the main one, built first), **generic RTSP**; later drivers for one maker (Axis first, then such as Hanwha, Hikvision, Bosch) that use what that maker offers beyond ONVIF. Adding a device means choosing or finding its driver.
- One contract for every driver: find the device, sign in, say what it has (sensors, streams with codec and size, inputs, outputs, metadata, audio, PTZ), change its settings, deliver its streams and events, tell its state. A driver is added without touching the recording server's heart, by us or later by other people, so the contract is documented and versioned.
- **The major point: a well-defined error code for everything that can go wrong**, never "could not connect". The contract fixes the list (not reachable at this address; port closed; not this protocol; wrong user or password; user lacks a right, and which; clock too far off for the sign-in; certificate refused; stream profile missing; codec not supported; the device refuses more streams; firmware too old for a function, and which; time limit passed at which step; the device answered something the driver does not understand, with what it was). Each code carries its values, the step in which it happened and what to do, as every error here does (point 1), and a driver may not answer with a general failure where a code fits.
- A driver's work is visible (point 2): which step it is in while adding a device, and what it asked the device, in the log.
- Before designing it: study Milestone's driver framework (its driver SDK) for what it does well and where it falls short, above all its errors, and OpenXClient's device code, then propose the contract in `docs\architecture.md`. It runs with thousands of devices (point 12).

## 25. The licence: the source is public, commercial use is not allowed

The repository is public under the PolyForm Noncommercial License 1.0.0 (`LICENSE.md`): anybody may read, try and change the code for noncommercial purposes; nobody may use it in or as a commercial product. Commercial use is by a written licence from Blickholm only, which is how the product is sold. Code taken from elsewhere must allow this (`docs\agents\dependencies.md`), and a contribution from outside needs the contributor's agreement that Blickholm may license it commercially, before it is merged.

## 26. Signing is not a topic for now

Code signing of the installers and programs is set aside until the product is near a first customer. The build keeps its one marked place where signing will go and does nothing there. It is not asked about, not planned and not a reason to hold anything back; the warning Windows shows for an unsigned installer is accepted until then.

End of the guide.
