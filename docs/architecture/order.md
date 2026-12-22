# The order of work after V1, and the crates

Marks: **decided** (by the owner, with the note: N1 to N26 are `docs\agents\owner-notes.md`), **[P]** proposed. "Not:" names the rejected alternative. Q1 to Q12 are the questions of `docs\architecture.md`.

## 1. The first feature

The goal of the steps 1 to 8: one camera is added through ONVIF, is seen live, is recorded, plays back from any moment, and motion is detected.

- **decided** (N24): ONVIF is the driver that is built first. **[P]** The part that fetches RTSP comes just before it, because ONVIF gets its video over RTSP.
- **[P]** The management server comes first, the recording server second. A camera needs a place in the model, a right and an action before a recording server can be told about it. Not: cameras in a file of the recording server, which move later.
- **[P]** Sites, grants and owners are in from step 1 with one site and one group. Not: added later (N13).

| Step | Result | From | To settle first |
|---|---|---|---|
| 1 | Ids, site, server, groups and grants in the model; actions; the four server actions moved over | `model.md` 8, `ways.md` 12 (1 to 3) | |
| 2 | Trials: the direct way in three browsers; the cost of decoding 300 small streams | `recording.md` 8 | |
| 3 | MCP with access keys and plans | `ways.md` 12 (4) | Q4 |
| 4 | Device to profile in the model; configuration by revision; the tree by branch; jobs | `model.md` 3 to 7 | |
| 5 | Driver contract, simulated device, RTSP, ONVIF; the wizard "Add a camera" with its steps | `drivers.md` 9 (1 to 5) | its questions 4 to 6 |
| 6 | Frames, MP4, writer, repair; playback from any moment; live in the page | `recording.md` 13 (1 to 8) | its questions 1, 2 |
| 7 | Direct way with ticket, relay | `recording.md` 13 (7, 11) | Q1, Q3 |
| 8 | Worker, decoding, motion with its live value; events; recording on motion; 300 cameras in the budget | `layers.md` 1, 2 | Q2 |

Steps 2, 3 and 5 (contract and simulated device) do not wait for each other.

## 2. After it

| Step | Result | To settle first |
|---|---|---|
| 9 | Settings on many cameras, folders, sub-administrators, smart bar | |
| 10 | Inputs, outputs, events of the camera, sound, PTZ; export, locks | |
| 11 | Statistics, status overview, bundle, central update | Q6 |
| 12 | Child sites: join, users down, changes to the owner, reports up | Q7 |
| 13 | Rules, MQTT, HTTP events | |
| 14 | Failover and return, groups, filling gaps from the memory card | Q9 |
| 15 | Privacy mask, camera health, objects, tracker, layers from the camera; first maker's driver (Axis) | Q8 |
| 16 | Agent in the page | Q4 |
| 17 | Users from outside | Q5 |
| 18 | Redundant management server | Q11 |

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
| `bh-decode`, `bh-infer` | 1 | frames to pictures; pictures to objects | FFmpeg (Q2); ONNX Runtime |
| `bh-mqtt`, `bh-opcua` | 1 | connectors | one client each |
| `bh-action` | 2 | the catalogue and the running of actions | |
| `bh-rtsp`, `bh-rtmp` | 2 | streams | one crate each |
| `bh-direct` | 2 | the direct way of Q1 | QUIC |
| `bh-vision`, `bh-pipeline` | 2 | layers; source to memory to writer, clients and worker | |
| `bh-mcp`, `bh-agent` | 3 | callers of `bh-action` | |
| `bh-driver-onvif`, `-rtsp`, `-axis` | 3 | one crate a driver | XML parser |
| `bh-worker` | 4 | the program that decodes | |

- **[P]** Layer 0 may use `bh-model`; layer 1 may use every crate of layer 0. This changes `AGENTS.md` 3 and the check in `xtask`. Not: all of it in `bh-model`, rebuilt at each edit.
- **decided** (`AGENTS.md` 5.4): the owner approves each new outside dependency, in a change of its own. **decided** (N25): its licence must allow the commercial licence of the product.

End of the guide.
