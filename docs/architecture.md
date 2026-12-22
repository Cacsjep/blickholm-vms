# Architecture after V1: the heart

The entry to the design. It says what the heart is, what is decided, where the detail is, and what a trial or a measurement still has to show.

Marks in all files: **decided** by the owner (N1 to N29, the owner's notes: 1 to 20 in `docs\agents\owner-notes.md`, 21 and after in `docs\agents\owner-notes-2.md`; C: the concept, `docs\agents\v1.md`; A: `AGENTS.md`), **[P]** proposed with its reason, [U] not checked or measured. A proposal becomes a decision when the owner says so or when it is built and noted in `AGENTS.md` 8.

## 1. The picture

```
page, smart bar, MCP -- light: HTTPS + JSON --> management server (parent) --> its Postgres
      | heavy, direct first                      ^ configuration, users, events, relay
      v                                          | (opened from below)
recording server, site A -----------------------+-- management server (child, site B) --> its Postgres
      ^                                                   ^
   devices, through drivers                        recording and failover servers, site B
```

One recording server fetches a stream once, writes it as it is, hands it to viewers, and decodes it once for all layers. One management server holds what is wanted and who may do it. One declaration per function feeds the page, the smart bar and MCP.

## 2. The files

| File | What it answers |
|---|---|
| `docs\architecture\model.md` | Every thing, its fields and tables; how a recording server learns its part; several sites; the tree with thousands of devices |
| `docs\architecture\access.md` | Users, groups, roles, grants on places, sub-administrators, sessions, tickets |
| `docs\architecture\ways.md` | The declaration of an action and what is derived from it: page, smart bar, MCP, changes on many, jobs, consent |
| `docs\architecture\drivers.md` | The camera drivers: contract, steps, error codes |
| `docs\architecture\onvif.md` | ONVIF in full: calls, sign-in, media, events, finding devices, the XML parser, the order of building |
| `docs\architecture\recording.md` | Receiving, storing, finding and playing; live; the media connection |
| `docs\architecture\layers.md` | Vision and audio layers, events, rules, connectors |
| `docs\architecture\operations.md` | Installing, updates, statistics, logs, scale, full disks, failover |
| `docs\architecture\order.md` | The order of work and the new crates |

## 3. What is decided

**Shape**
- One data model from day zero: site, server, device (hardware), camera sensor, streams with their uses, storages, rules, inputs, outputs, metadata streams, failover servers and groups (N13).
- Several sites are one installation: a child management server under a parent, one tree, one set of users at the parent, sub-administrators for a site or a server (N13). One level of sites first; a change made at the parent while a site is away is refused with the reason (N29).
- HTTP with JSON over HTTPS, certificates on both sides. No bus, no gRPC (C, A).
- Heavy data goes directly to the recording server first, through the management server only when that fails, and the user sees which and why. A site records and keeps its rules when it is cut off (N11). Tokens live at most about an hour, and a cut-off recording server serves signed-in people for that long; a cut-off child signs its operators in from its copy of the users (N29).
- IPv4 addresses by default, a full name later per server by choice. Servers in UTC, the page in the user's zone (N20).

**Use**
- Built for the technician: few steps, nothing typed twice (N8). Errors say what, why and what to do (N1). Everything that runs is seen (N2). Several languages (N6). Wizards where a task has steps (N17).
- Page, smart bar and MCP for every function, from one declaration (N22), MCP from the day a function is built (N15). Changes on many devices with a result for each (N15).
- MCP changes nothing by itself: every change a program or the agent asks for waits in the page until a person confirms it. Reading within the key's rights is allowed (N28).
- User groups, nested camera folders, choice by site and model; rights and changes go on folders (N16). Our own users first, later OpenID Connect (N29).
- The page is the product, the tray app is small (N19). The installer sets up what it can (N23).

**Video**
- Drivers are a layer of their own with a fixed list of error codes: ONVIF first, generic RTSP, then makers (N24). All drivers are ours and ship with the product, built from shared blocks (N29). RTMP in and RTSP out (C); RTSP out **[P]** is off by default and has a login of its own.
- H.264, H.265, AV1 and what comes, with sound (C, N14). Main and sub stream are sought when a camera is added (N4), as profiles of our own where the camera allows it (N27), with a key frame each second and a warning above 4 s (N28).
- A stream is pulled only while something needs it and still starts at once; only the stream chosen for recording is recorded (N27).
- A camera's certificate is remembered silently and asked about when it changes. The strongest sign-in comes first; nobody is prevented from adding a camera, what is unprotected is a warning and a mark. The RTSP client is our own (N28).
- The direct way from the browser is WebTransport, on one UDP port per recording server with the number of its HTTPS port, opened by the installer; where it is blocked, video goes through the management server over TCP (N28).
- FFmpeg decodes, as libraries in a worker of our own, in hardware where there is any, optimised hard and measured (N28).
- **Rules decide what happens with a camera; recording is something a rule starts.** No defaults node, no default recording profile: a new camera gets the default storage of its recording server. The system ships with "when motion is detected on any camera, record that camera" (N29).
- The recording server's clock counts; a camera's clock time is not stored. Under 30 s of loss at a power cut is fine (N29).
- Recording never decodes (N12). Playback starts at any moment, in every codec, in both directions (N14).
- Layers lie in an order and build on each other (N5), name their streams, and share what is decoded (N18). They are internal or come from the camera (C). Settings show their effect live (N3). The word is "vision layer". Single pictures come from frames that are decoded anyway (N29).
- Privacy mask: in the camera where it can; else when shown and analysed, with a right "see without mask", without which no unmasked stream leaves the server (N29).
- One event layer; connectors for MQTT, OPC UA, TCP, HTTP and ONVIF without a model or page of their own (C).

**Running it**
- Thousands of devices, 200 to 300 cameras per recording server, measured against Milestone (N12).
- Statistics from every service (N9), the servers page as a status overview (N21). Two logs, one support bundle (N10). Updates of everything from one place (N7); the update file is signed with a key of our own (N29).
- Failover is the recording server in a second role; memory cards fill the gap (C). The returning server fills the recordings back into its own archive, then the copy is freed (N29).
- A failing management server is left to the platform; ours restarts cleanly, and recording servers carry on (N29).
- The agent uses the same functions as people; everything works by hand too (C).
- PolyForm Noncommercial, commercial use by licence (N25). No licence check in the product for now (N29). Code signing is set aside (N26).

## 4. Open for trial or measurement

No question to the owner is open. These have to be tried, because the design rests on them:

| What | Why it matters | When (`order.md`) | If it fails |
|---|---|---|---|
| WebTransport with a certificate hash in Chrome or Edge, Firefox and Safari | the direct way from the browser | step 2 | that browser gets its video through the management server |
| The cost of decoding 300 small streams, in software and in hardware | 300 cameras on one server with the shipped rule | step 2, again in 8 | fewer pictures a second for motion, or fewer cameras per server |
| Click to first picture on the Axis camera | the aim of N27, well under half a second | steps 5 and 6 | small stream first; "always keep running" for chosen cameras |
| The bit rate at one key frame a second, against one every 4 s | network, disk and every number of `recording.md` 10 | step 5 | the number is shown when a camera is added |
| The network with the shipped rule: the large stream of every camera runs for the seconds before motion | 1.35 Gbit/s for 300 cameras, more than one common port | step 8 | "save bandwidth" in the rule (`recording.md` 3) |

End of the guide.
