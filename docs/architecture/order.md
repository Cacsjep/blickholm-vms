# The order of work after V1, and the crates

Marks: **decided** (by the owner, with the note: N1 to N29 are the owner's notes, see `docs\architecture.md`), **built**, **[P]** proposed. "Not:" names the rejected alternative.

## 1. The first feature

The goal of the steps 1 to 8: one camera is added through ONVIF, is seen live, is recorded by a rule, plays back from any moment, and records on motion by the rule the system ships with.

- **decided** (N24, N28): ONVIF is the first real driver. Our own RTSP client is built just before it, because ONVIF gets its video over RTSP.
- **decided** (N29): rules start recording. Not: a switch at the camera that is taken away later.
- Sites, grants and owners are in from step 1 with one site and one group. Not: added later (N13).

**Where we are** (22 December 2026): a real camera is added through ONVIF, seen live, recorded by a rule, and played back in the page. Recording by motion is proven end to end with the simulated camera: the end-to-end test adds it, sees it live, sees motion, finds the recording that motion started and plays it, in CI on Linux too. With the real camera it was not yet seen (a still, dark scene).

| Step | Result | State |
|---|---|---|
| 1 | Ids, site, server, groups and grants in the model; actions; the four server actions moved over | **done** |
| 2 | Trials: WebTransport with a certificate hash in Chrome, Edge, Firefox and Safari, on Windows and Linux, and with UDP blocked; the cost of decoding 300 small streams, in software and hardware | open |
| 3 | MCP with access keys and plans (`ways.md` 6, 10) | **done** in the services; the page for keys and plans is open |
| 4 | Device to stream, storage and rule in the model; configuration by revision; the tree by branch; jobs | **done**, but jobs |
| 5 | Driver contract, simulated device, RTSP, ONVIF; the wizard "Add a camera" with its steps | **done**, but the search in the wizard |
| 6 | Rules and their page; frames, MP4, writer, repair; playback from any moment; live in the page | **done**, over WebSocket through the management server; tickets open |
| 7 | Direct way over WebTransport; needs the QUIC crate, a change of its own | open |
| 8 | Motion with its live value; the shipped rule with the seconds before; worker, decoding, events; 300 cameras in the budget | **partly**: motion from the activity in the stream (`recording.md` 3), the shipped rule. Open: the worker with the FFmpeg libraries (a change of its own), events, the load test |

**[P]** Next: what is open in step 5, then the load test and the worker (8), then tickets and the direct way (2, 7), then the page for keys and plans, and jobs (3, 4).

## 2. After it

| Step | Result | To settle first |
|---|---|---|
| 9 | Settings on many cameras, folders, sub-administrators, smart bar | |
| 10 | Inputs, outputs, events of the camera, sound, PTZ; export, locks | |
| 11 | Statistics, status overview, bundle, central update with our own key | |
| 12 | Child sites: join, users down, changes to the owner, reports up | |
| 13 | The rest of the rules (moments, schedules, inputs, actions), MQTT, HTTP events | |
| 14 | Failover, return and backfill, groups; then filling gaps from the memory card | |
| 15 | Privacy mask, camera health, objects, tracker, layers from the camera; first maker's driver (Axis) | |
| 16 | Agent in the page | |
| 17 | Sign-in through the company's identity system (OpenID Connect) | |

- **[P]** From step 1 on, every change goes through the one function that finds the owner of a row. From step 4 on it is tested with two management servers.
- **[P]** Views, maps, RTMP in, RTSP out, OPC UA and audio layers are designed before their step. Not: now.

## 3. The crates

**The crates of the heart that exist**, with their layers (all crates: `cargo xtask map`):

| Crate | Layer | What | Outside code of its own |
|---|---|---|---|
| `bh-media` | 0 | frames, codecs, times, the 32 bytes before a frame; the names of transports and device functions (`Transport`, `Function`) | |
| `bh-ws` | 0 | WebSocket messages, without a connection | none |
| `bh-mp4` | 1 | MP4 and index over bytes | |
| `bh-rtp` | 1 | packets to frames, SDP, RTCP | |
| `bh-rtsp-wire` | 1 | RTSP as text and bytes, without a socket | none |
| `bh-soap` | 1 | ONVIF's messages and answers | roxmltree |
| `bh-driver` | 1 | the contract of the camera drivers, error list, sign-in | none (MD5 is ours) |
| `bh-db` | 1 | Postgres | tokio-postgres |
| `bh-archive` | 2 | segments, index, keeping, repair, reader | |
| `bh-action` | 2 | the catalogue and the running of actions | |
| `bh-rtsp` | 2 | our own RTSP client (N28) | none |
| `bh-onvif` | 2 | ONVIF, shared by its driver and those of makers | |
| `bh-fake-camera` | 2 | the invented RTSP camera of the tests | |
| `bh-driver-onvif`, `bh-driver-rtsp` | 3 | one crate a driver | |
| `bh-pipeline` | 3 | source to memory to writer and viewers; needs, rules, motion | |
| `bh-session` | 3 | the media connection, timeline and state at the recording server | |
| `bh-upward` | 2 | configuration and reports between recording and management server | |
| `bh-cameras` | 3 | what a recording server knows of cameras through their drivers; the search | |
| `bh-devices` | 3 | devices, cameras, rules, storages at the management server; the configuration for recording servers | |
| `bh-signin` | 3 | sign-in, sessions, the first set-up at the management server | |
| `bh-mcp` | 3 | MCP for programs, access keys, plans | none |
| `bh-management`, `bh-recording` | 4 | the programs | |
| `bh-sim-device` | 4 | a simulated RTSP camera, for tests only | |

Not needed as crates of their own: rights (`bh_model::access`), rules (`bh_model::rule`), finding devices (`bh-driver-onvif`).

**[P]** To come:

| Crate | Layer | What | Outside code of its own |
|---|---|---|---|
| `bh-decode`, `bh-infer` | 1 | frames to pictures; pictures to objects | FFmpeg libraries; ONNX Runtime |
| `bh-mqtt`, `bh-opcua` | 1 | connectors | one client each |
| `bh-rtmp` | 2 | RTMP in | one crate |
| `bh-direct` | 2 | WebTransport for browsers | QUIC |
| `bh-vision` | 2 | layers | |
| `bh-agent` | 3 | a caller of `bh-action`, as `bh-mcp` is | |
| `bh-driver-axis` | 3 | a maker's driver | |
| `bh-driver-check` | 3 | the test every driver has to pass | |
| `bh-worker` | 4 | the program that decodes | |

- **decided** (`AGENTS.md` 5.4): the owner approves each new outside dependency, in a change of its own. **decided** (N25): its licence must allow the commercial licence of the product.

End of the guide.
