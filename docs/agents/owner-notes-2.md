# The owner's notes, points 21 and after

The owner's standing wishes, binding, continued from `docs\agents\owner-notes.md` (points 1 to 20). Same rules: said once, as it is.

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

## 27. Streams are pulled only while something needs them, and still start at once

- **Adding a camera** creates the stream profiles we need in the camera, of our own, where the camera allows it (existing profiles are never touched). Where it does not, we take what is there: the highest resolution as the big stream and a lower one as the small stream.
- **Bandwidth stays low when nobody watches.** A stream is requested from the camera only while something needs it: the recording, a viewer (live or in the settings), a layer that analyses. The big live stream is not pulled for a camera nobody looks at; the stream for analytics is pulled only while a layer runs on it.
- **But nobody waits two or three seconds** for a picture, in live or in the settings. How that is reached is the lead's decision. The line taken: the connection to the camera is kept ready (signed in, the stream set up, only not playing), starting asks the camera for a key frame at once, a stream that already runs for the recording or a layer is shared with the viewer, and the page shows the last known picture until the first frame arrives. The time from click to picture is measured and shown in the statistics; the aim is well under half a second in the local network.
- The page says for each stream of a camera whether it is running and for whom (owner's notes 2).
- **Only the stream chosen for recording is recorded.** Recording the small stream as well is uncommon and is not the default; it is an option per camera that a person turns on.

## 28. Answers to the design questions (22 December 2026)

- **Key frame distance.** One key frame a second is the common setting, and ours: adding a camera sets 1 second in our own profile. The page warns above 4 seconds. Modes with a dynamic distance (such as Axis Zipstream) are a choice per camera, with the warning.
- **A camera's certificate** is remembered silently when the camera is added; a person is asked only when it changes.
- **Signing in to a camera.** Always the strongest way first: HTTPS before HTTP, digest before basic. The user is never prevented from adding a camera; a weak result (for example HTTP with basic) is a warning and a mark on the camera that says what is unprotected.
- **The direct way from the browser** to a recording server is WebTransport, on one UDP port per recording server with the same number as its HTTPS port. The installer opens it in the firewall. Where it is blocked, video goes through the management server over TCP, and the page says which way and why.
- **FFmpeg is the decoder, used in depth**: linked as libraries in a worker program of our own, never the `ffmpeg` binary started per camera; hardware decoding wherever the machine offers it, software as the fallback; optimised hard for scale (a stream is decoded once and shared, analysis on the small stream, only the frames a layer needs, no copies), and measured. Licence and patents are checked before the first sale.
- **MCP changes nothing by itself.** Every change a program or the agent asks for waits in the page until a person confirms it. Reading within the key's rights is allowed.
- **Our own RTSP client**, not a ready-made crate: it must hold connections ready without playing, pause and play, ask for key frames, carry encrypted video and give every error its code. It is tested against broken and hostile input. The RTSP part is built just before the ONVIF driver, which stays the first real driver.
- The test camera the owner lends is an Axis; its address and login are given at run time only.

## 29. Answers to the later design questions (22 December 2026)

- **Tokens live at most about an hour.** The permission a recording server accepts without asking back is short; a cut-off recording server serves the people already signed in for that long. A cut-off child site keeps signing its own operators in from its copy of the users (lead's proposal, not objected to: up to 30 days).
- **Users**: our own first, later sign-in through the company's identity system (OpenID Connect).
- **An update file is signed with a key of our own** and refused otherwise; built with central update. This is not the code signing of point 26.
- **Child sites**: a change made at the parent while the site is away is refused with the reason. One level of sites under a parent first.
- **Privacy mask**: the camera masks where it can. Where it cannot, the mask is applied when the video is shown and analysed, there is a right "see without mask", and without it no unmasked stream leaves the server.
- **Failover: the recordings come back.** When the recording server returns, it asks the failover server, and what was recorded there is filled back into its own archive; then the failover server frees its copy. The page shows the backfill and playback works throughout. The older archive of a failed server is away until it returns.
- **No licence check in the product for now.** The business model is open (device licences later, or paid enterprise support in the way of Red Hat). The repository stays public.
- **A failing management server is not ours to solve**: that is left to the platform (virtual machines, a load balancer, a hot standby outside the product). The management server restarts cleanly and recording servers carry on without it.
- **No defaults node and no default recording profile.** A newly added camera gets the default storage of its recording server (one storage is marked default where there are several), and that is all. **Rules decide what happens with a camera**: recording is something a rule starts. The system comes with a global rule "when motion is detected on any camera, record that camera", which a person can change.
- **At a power cut** anything under 30 seconds of loss is fine.
- **The recording server's clock counts.** The camera's own clock time is not stored with the recording: it is often wrong and not needed. (The stream's own frame spacing is used for smooth timing; a driver reads the camera's clock only where a function needs it at that moment.)
- **The server may decode single pictures**, and nothing is decoded twice: a picture comes from the frames a vision layer decodes anyway; only where nothing decodes, one key frame is decoded on request. A stream is decoded once on a server and shared.
- **The word is "vision layer".**
- **Drivers are ours and ship with the product's updates.** No mechanism for drivers by other people; nobody else comes into the project. What is wanted is a framework of building blocks that makes writing a driver easy for us, without reinventing the wheel each time. Not overcomplicated.

## 30. Dependencies, the first goal, ONVIF in full

- **A small, well-used crate is fine** where writing it ourselves would be a waste: an XML parser is the example. What is avoided are the really big dependencies. It still comes in a change of its own, with its reason, and with default features off.
- **The first goal after V1**: a real camera is in the system, records on motion (the sensitivity can be set), is seen live, and its recordings can be inspected. The live view and the archive view work and look as in OpenXClient; its code may be read and copied where it fits.
- **ONVIF is taken in full**: video, audio, metadata, events, inputs, outputs, and whatever else it gives. It gets the depth it needs.

## 31. How video comes from the camera

- **RTSP over UDP is the default.** RTSP over TCP and RTSP over HTTP are supported too. Which one is a setting of the **stream**, changed in the stream's settings.
- **Secure RTSP is supported as well** (RTSP over TLS, and through HTTPS where a camera offers it that way). The stream's transport is one of: UDP, TCP, HTTP, secure.

End of the guide.
