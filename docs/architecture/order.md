# The order of work after V1, and the crates

Marks: **decided** (by the owner, with the note: N1 to N28 are the owner's notes, see `docs\architecture.md`), **[P]** proposed. "Not:" names the rejected alternative. Q1 to Q10 are the questions of `docs\architecture.md`.

## 1. The first feature

The goal of the steps 1 to 8: one camera is added through ONVIF, is seen live, is recorded, plays back from any moment, and motion is detected.

- **decided** (N24, N28): ONVIF is the first real driver. Our own RTSP client is built just before it, because ONVIF gets its video over RTSP.
- **[P]** The management server comes first, the recording server second. A camera needs a place in the model, a right and an action before a recording server can be told about it. Not: cameras in a file of the recording server, which move later.
- **[P]** Sites, grants and owners are in from step 1 with one site and one group. Not: added later (N13).

| Step | Result | From | To settle first |
|---|---|---|---|
| 1 | Ids, site, server, groups and grants in the model; actions; the four server actions moved over | `model.md` 8, `ways.md` 12 (1 to 3) | |
| 2 | Trials: WebTransport with a certificate hash in Chrome, Edge, Firefox and Safari, on Windows and Linux, and with UDP blocked; the cost of decoding 300 small streams, in software and hardware | `recording.md` 8, `layers.md` 1 | |
| 3 | MCP with access keys and plans | `ways.md` 12 (4) | |
| 4 | Device to profile in the model; configuration by revision; the tree by branch; jobs | `model.md` 3 to 7 | |
| 5 | Driver contract, simulated device, RTSP, ONVIF; the wizard "Add a camera" with its steps | `drivers.md` 8 (1 to 5) | |
| 6 | Frames, MP4, writer, repair; playback from any moment; live in the page | `recording.md` 13 (1 to 8) | Q1; its questions 1 to 3; the WebSocket: a crate or our own lines |
| 7 | Direct way over WebTransport | `recording.md` 13 (11) | the QUIC crate, a change of its own |
| 8 | Worker, decoding, motion with its live value; events; recording on motion; 300 cameras in the budget | `layers.md` 1, 2 | the FFmpeg libraries, a change of its own |

Until step 7 video runs through the management server (`recording.md` 8), so step 6 needs no UDP. Tickets come with step 6. Steps 2, 3 and 5 (contract and simulated device) do not wait for each other.

## 2. After it

| Step | Result | To settle first |
|---|---|---|
| 9 | Settings on many cameras, folders, sub-administrators, smart bar | |
| 10 | Inputs, outputs, events of the camera, sound, PTZ; export, locks | |
| 11 | Statistics, status overview, bundle, central update | Q3 |
| 12 | Child sites: join, users down, changes to the owner, reports up | Q4 |
| 13 | Rules, MQTT, HTTP events | |
| 14 | Failover and return, groups, filling gaps from the memory card | Q6 |
| 15 | Privacy mask, camera health, objects, tracker, layers from the camera; first maker's driver (Axis) | Q5 |
| 16 | Agent in the page | Q9 |
| 17 | Users from outside | Q2 |
| 18 | Redundant management server | Q8 |

- **[P]** From step 1 on, every change goes through the one function that finds the owner of a row. From step 4 on it is tested with two management servers.
- **[P]** Views, maps, RTMP in, RTSP out, OPC UA and audio layers are designed before their step. Not: now.

## 3. New crates

| Crate | Layer | What | Outside code of its own |
|---|---|---|---|
| `bh-rights` | 0 | user, grants, place: yes or no | |
| `bh-media`, `bh-mp4` | 0 | frames and their format; MP4 over bytes | |
| `bh-rules` | 0 | event to actions | |
| `bh-driver` | 1 | the contract of the camera drivers | |
| `bh-archive` | 1 | segments, index, keeping, disks | |
| `bh-decode`, `bh-infer` | 1 | frames to pictures; pictures to objects | FFmpeg libraries; ONNX Runtime |
| `bh-mqtt`, `bh-opcua` | 1 | connectors | one client each |
| `bh-action` | 2 | the catalogue and the running of actions | |
| `bh-rtsp` | 2 | our own RTSP client (N28) | none |
| `bh-onvif` | 2 | ONVIF, shared by its driver and those of makers | XML parser |
| `bh-rtmp` | 2 | RTMP in | one crate |
| `bh-direct` | 2 | WebTransport for browsers | QUIC |
| `bh-vision`, `bh-pipeline` | 2 | layers; source to memory to writer, clients and worker | |
| `bh-mcp`, `bh-agent` | 3 | callers of `bh-action` | |
| `bh-driver-onvif`, `-rtsp`, `-axis` | 3 | one crate a driver | |
| `bh-sim-device`, `bh-driver-check` | 2, 3 | simulated device; the test every driver has to pass | |
| `bh-worker` | 4 | the program that decodes | |

- **[P]** Layer 0 may use `bh-model`; layer 1 may use every crate of layer 0. This changes `AGENTS.md` 3 and the check in `xtask`. Not: all of it in `bh-model`, rebuilt at each edit.
- **decided** (`AGENTS.md` 5.4): the owner approves each new outside dependency, in a change of its own. **decided** (N25): its licence must allow the commercial licence of the product.

End of the guide.
