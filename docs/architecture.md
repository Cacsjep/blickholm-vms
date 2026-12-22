# Architecture after V1: the heart

The entry to the design. It says what the heart is, what is decided, where the detail is, and what the owner still has to answer.

Marks in all files: **decided** by the owner (N1 to N26: `docs\agents\owner-notes.md`; C: the concept, `docs\agents\v1.md`; A: `AGENTS.md`), **[P]** proposed with its reason, **open**: a question. A proposal becomes a decision when the owner says so or when it is built and noted in `AGENTS.md` 8.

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
| `docs\architecture\recording.md` | Receiving, storing, finding and playing; live; the media connection |
| `docs\architecture\layers.md` | Vision and audio layers, events, rules, connectors |
| `docs\architecture\operations.md` | Installing, updates, statistics, logs, scale, full disks, failover |
| `docs\architecture\order.md` | The order of work and the new crates |

## 3. What is decided

**Shape**
- One data model from day zero: site, server, device (hardware), camera sensor, streams with their uses, recording profiles, inputs, outputs, metadata streams, failover servers and groups (N13).
- Several sites are one installation: a child management server under a parent, one tree, one set of users at the parent, sub-administrators for a site or a server (N13).
- HTTP with JSON over HTTPS, certificates on both sides. No bus, no gRPC (C, A).
- Heavy data goes directly to the recording server first, through the management server only when that fails, and the user sees which and why. A site records and keeps its rules when it is cut off (N11).
- IPv4 addresses by default, a full name later per server by choice. Servers in UTC, the page in the user's zone (N20).

**Use**
- Built for the technician: few steps, nothing typed twice (N8). Errors say what, why and what to do (N1). Everything that runs is seen (N2). Several languages (N6). Wizards where a task has steps (N17).
- Page, smart bar and MCP for every function, from one declaration (N22), MCP from the day a function is built (N15). Changes on many devices with a result for each (N15).
- User groups, nested camera folders, choice by site and model; rights and changes go on folders (N16).
- The page is the product, the tray app is small (N19). The installer sets up what it can (N23).

**Video**
- Drivers are a layer of their own with a fixed list of error codes: ONVIF first, generic RTSP, then makers (N24). RTMP in and RTSP out (C); RTSP out **[P]** is off by default and has a login of its own.
- H.264, H.265, AV1 and what comes, with sound (C, N14). Main and sub stream are sought when a camera is added (N4).
- Recording never decodes (N12). Playback starts at any moment, in every codec, in both directions (N14).
- Layers lie in an order and build on each other (N5), name their streams, and share what is decoded (N18). They are internal or come from the camera (C). Settings show their effect live (N3).
- One event layer; connectors for MQTT, OPC UA, TCP, HTTP and ONVIF without a model or page of their own (C).

**Running it**
- Thousands of devices, 200 to 300 cameras per recording server, measured against Milestone (N12).
- Statistics from every service (N9), the servers page as a status overview (N21). Two logs, one support bundle (N10). Updates of everything from one place (N7).
- Failover is the recording server in a second role; memory cards fill the gap (C).
- The agent uses the same functions as people; everything works by hand too (C).
- PolyForm Noncommercial, commercial use by licence (N25). Code signing is set aside (N26).

## 4. Questions for the owner

The earliest needed first. `drivers.md` 10 and `recording.md` 12 hold six each about their details. Of those, `drivers.md` 4 to 6 (what adding may change in a camera, the RTSP crate, cameras to lend) and `recording.md` 1 and 2 (small stream, key frame distance) block the first feature too.

**For the first feature**

1. **Direct way from the browser.** A browser refuses a recording server whose certificate it does not trust. A: WebTransport, which accepts it by a hash; needs UDP and one more dependency. B: WebRTC; many packages, no exact seeking. C: our own authority on every client; a trip to each. **Recommended: A**, after a trial. Until then live runs through the management server.
2. **FFmpeg as decoder**, for motion and all layers. Its LGPL is not on our list of licences (linked dynamically, no GPL parts, source supplied), and codec patents may cost fees. A: accept that. B: the systems' own decoders, two code paths. C: permissive ones, fewer codecs. **Recommended: A**, only in the worker, after legal advice.
3. **How long do last known rights hold** when the server above is away? A: 10 minutes. B: signed-in people go on for 12 hours at a recording server, and a child signs people in from its copy for 30 days. C: without end. **Recommended: B.** The price: a right taken away lasts longer at a cut-off site.
4. **What may a program or the agent change over MCP without a person's click?** A: nothing, each change waits in the page. B: like A, but the user can allow a key what can be undone. C: everything except what is lost for good. **Recommended: B.** Deleting, rights, certificates and updates always wait. Which model the agent uses is the customer's choice, off until chosen, because pictures may leave the site.

**Before the first release**

5. **Users from outside.** A: only our own. B: our own first, then OpenID Connect. C: Active Directory from the start. **Recommended: B.** Groups are ready for it.
6. **Checking an update file.** N7 wants the maker's signature checked, N26 sets signing aside. A: a key of our own signs the update file only; free, unseen, no certificate to buy. B: central update waits for code signing. C: no check. **Recommended: A**, when central update is built. C would let anybody who reaches the page run a program on every server.
7. **Child sites.** Changes at the parent while the child is away: A: refused with the reason. B: applied later, perhaps to something changed meanwhile. Levels: one below the parent, or more. **Recommended: A, and one level first**; the model allows more.
8. **Privacy mask and the recording.** N18 sets the mask per stream; the file is not said. A: masked when shown and analysed, the file holds everything. B: by the camera where it can, else as A, with a right "see without mask"; without it no unmasked stream leaves the server. C: encode again, many times the load, against N12. **Recommended: B.** Its price: when the camera cannot mask, people without the right see no video of it at all, because a mask drawn in the client can be taken off.
9. **Archive of a failed server.** A: away until it returns. B: shared storage. C: a copy on a second server, double disk and network. **Recommended: A first**, then C for chosen cameras.
10. **Does the product check its licence?** A: no, the contract is enough. B: a licence file with the number of cameras, which warns and never stops recording. C: as B, but it blocks new cameras. **Recommended: A now, B before the first sale**; nothing in the model depends on it.
11. **Redundant management server.** A: restarted by the platform of the virtual machine. B: two, switched by hand. C: several active ones with a database on three machines. **Recommended: A first, then C on Linux.**
12. **The word**: "vision layer" or "image layer" (N18). **Recommended: vision layer**, since a layer may also see without changing the picture. Needed before the first text in the page.

Answered since the last version: open source (N25); one set of users, groups and no set-up code (N13, N16, N19); every function as an MCP tool, marked where consent is needed (N15).

End of the guide.
