# Architecture after V1: the heart

The entry to the design. It says what the heart is, what is decided, where the detail is, and what a trial or a measurement still has to show.

Marks in all files: **decided** by the owner (N1 to N31, the owner's notes: 1 to 20 in `docs\agents\owner-notes.md`, 21 and after in `docs\agents\owner-notes-2.md`; C: the concept, `docs\agents\v1.md`; A: `AGENTS.md`), **built** (it is so in the code today), **[P]** proposed with its reason, [M] measured (where and when), [D] from documentation, [U] not checked or measured. A proposal becomes a decision when the owner says so or when it is built and noted in `AGENTS.md` 8.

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
| `docs\architecture\order.md` | The order of work, where we are, and the crates |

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
- Drivers are a layer of their own with a fixed list of error codes: ONVIF first and in full (N24, N30), generic RTSP, then makers. All drivers are ours and ship with the product, built from shared blocks (N29). RTMP in and RTSP out (C); RTSP out **[P]** is off by default and has a login of its own.
- Video comes over UDP by default; TCP, HTTP and secure are chosen per stream (N31).
- H.264, H.265, AV1 and what comes, with sound (C, N14). Main and sub stream are sought when a camera is added (N4), as profiles of our own where the camera allows it (N27), with a key frame each second and a warning above 4 s (N28).
- A stream is pulled only while something needs it and still starts at once; only the stream chosen for recording is recorded (N27).
- A camera's certificate is remembered silently and asked about when it changes. The strongest sign-in comes first; nobody is prevented from adding a camera, what is unprotected is a warning and a mark. The RTSP client is our own (N28).
- The direct way from the browser is WebTransport, on one UDP port per recording server with the number of its HTTPS port, opened by the installer; where it is blocked, video goes through the management server over TCP (N28). **Built** is the second way only, and the management server opens it: `recording.md` 8.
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

### What the code decided

Built in December 2026; where each stands is in the file named.

- The media connection: JSON messages and frames with 32 bytes before them, the same for live and archive (`recording.md` 8). No tickets yet.
- Files explain themselves: the index entry stands before each fragment, so there is no journal (`recording.md` 4).
- Motion without decoding, from the sizes of the frames, with a sensitivity of 1 to 100 per camera (`recording.md` 3). The decoding worker comes later.
- Devices are reached encrypted, trusted by the fingerprint of their certificate from first contact on (`drivers.md` 3).
- Every change of the system is an action, `POST /api/do/{name}`, with an audit entry (`ways.md`).
- Small protocols are our own code: RTSP, RTP, WebSocket, MP4, the HTTP that ONVIF needs, MD5 for old digest sign-in. The one crate is `roxmltree` for XML.

## 4. Trials and measurements

**Measured** [M]: Axis P3265-V, firmware 12.11, 22 December 2026, one camera on the same network.

| What | Result |
|---|---|
| First frame | 30 to 39 ms from a ready session, 7 ms after a pause |
| RTSP over UDP, over TCP and inside HTTP | each without a lost packet over 100 frames |
| Our two profiles, 1920x1080 and 640x360, both H.264 | run over UDP without lost packets |
| Encrypted | ONVIF over HTTPS works, with digest; the RTSPS port 322 is closed; video through the HTTPS tunnel, first frame 32 to 43 ms |
| Sign-in | digest, for RTSP and for ONVIF |
| Metadata stream (23 December) | first document after 4 ms, about 13 a second, nearly all empty |
| Wishes for our large profile (23 December) | 1280x720 and 2000 kbit/s applied; a rate not offered (15) refused with the list 50, 25, 12.5, 10, 5, 2.5, 2, 1 |
| Motion event over ONVIF | none: the camera offers no motion topic |
| A still, dark scene | about 150 bytes a frame, at 50 pictures a second |

**Still to try.** No question to the owner is open. The design rests on these:

| What | Why it matters | When (`order.md`) | If it fails |
|---|---|---|---|
| WebTransport with a certificate hash in Chrome or Edge, Firefox and Safari | the direct way from the browser | step 2 | that browser gets its video through the management server |
| Motion from the activity in the stream on real scenes: day, night, rain, a camera with a fixed bit rate | the shipped rule rests on it | step 8 | the decoding worker comes first |
| The cost of decoding 300 small streams, in software and in hardware | 300 cameras on one server with the decoding worker | step 2, again in 8 | fewer pictures a second for motion, or fewer cameras per server |
| Click to first picture in the page, on several makers | the aim of N27, well under half a second; only the camera's part is measured | steps 5 and 6 | small stream first; "always keep running" for chosen cameras |
| The bit rate at one key frame a second, against one every 4 s | network, disk and every number of `recording.md` 10 | step 5 | the number is shown when a camera is added |
| The network with the shipped rule: the large stream of every camera runs for the seconds before motion | 1.35 Gbit/s for 300 cameras, more than one common port | step 8 | "save bandwidth" in the rule (`recording.md` 3) |

End of the guide.
