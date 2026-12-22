# Architecture after V1: the heart

Each item starts with its standing:

- [decided: source] by the owner. N1 to N13: `docs\agents\owner-notes.md`; C: the concept; A: `AGENTS.md`.
- [P] proposed, with the reason. "Not:" names the rejected alternative.
- [open Qn] the owner decides, see section 11. The text assumes the recommendation.

Facts: [D] from documentation, [U] not checked. Loads and sizes are estimates [U].

Words: a **sensor** is N13's camera sensor, one picture source, "camera" in the page. A **child** is a management server under a **parent**.

## 1. The picture

```
page, agent, MCP -- light: HTTPS + JSON --> management server (parent) --> its Postgres
      | heavy, direct first                   ^ config, users, events, relay
      v                                       | (opened from below)
recording server, site A --------------------+-- management server (child, site B) --> its Postgres
      ^                                                ^
   devices (ONVIF, RTSP, RTMP in)               recording/failover, site B
```

- [decided: N11] Light data goes through the management server. Live, playback and export go directly to the recording server; the management server relays only when that fails, and the user sees which way and why. (C had a single entry point.)
- [decided: N11, N13] Several sites are one installation: one tree, one page, one set of users. With links slow or down, recording and rules go on.
- [decided: C] HTTP with JSON over HTTPS, certificates on both sides. No bus, no gRPC.
- [P] The lower service opens every connection upward, also for a relay: it keeps a request waiting there and is told what to do. Not: an open port at each site.

## 2. The data model of the heart

[P] Only a management server writes to Postgres, each to its own, so rights and audit have one place. Not: database access from every site.

| Thing | What it is | Where |
|---|---|---|
| Site | Name, time zone, parent site, the management server that runs it | `bh_site` |
| Server | Role, version, fingerprint, site | `bh_registration` |
| Address | `host:port`, local or external, order to try | `bh_server_address` |
| Failover | A server uses one failover server or one group; a group has servers in order | `bh_failover`, `bh_failover_group` |
| Device | A box with one address and login; site, home server | `bh_device` |
| Sensor | One picture source of a device | `bh_sensor` |
| Device part | Input, output, metadata stream, microphone, speaker | `bh_device_part` |
| Stream, use | Of a sensor, any number: codec, size, rate, GOP; which one is for `live`, which for `analysis` | `bh_stream`, `bh_stream_use`; measured: memory |
| Recording profile | Sensor, name, stream, mode, days, storage | `bh_recording_profile` |
| Storage | A folder on a disk, with a limit | `bh_storage` |
| Segment | Minutes of one stream, with index | files of the recording server |
| Archive home | Which server recorded a sensor, from when to when | `bh_archive_home`, from reports |
| Lock | A span never deleted, who and why | `bh_lock`, copy at the server |
| Layer | Entry in a sensor's stack, settings; its output | `bh_layer`; memory, tracks as files |
| Event | Something that happened | outbox file, then `bh_event` |
| Rule | When, if, then | `bh_rule` |
| User, role, permission | Who; a named set; a right on a part of the tree | `bh_user`, `bh_role`, `bh_permission` |
| Audit entry | Who changed what, before and after | `bh_audit`, only added to |
| Statistic | Name, value, unit, time | memory (fine), `bh_stat` (coarse) |

- [decided: N13] Everything from site to recording profile is in the model from the start.
- [P] Archive, rights and rules hang on the sensor. Not: on the device, which gets replaced.
- [P] A device part has its own id, so rights, rules and events can name it. Sound and metadata are recorded as streams of their own. Not: device settings.
- [P] `live` may name a large and a small stream; the page picks. Not: 16 tiles in 4K.
- [P] Sensors lie in nested groups (`bh_group`) that a permission can name. Not: rights per camera only.
- [P] Camera passwords are encrypted in Postgres, the key is a file of the management server that owns the device; a parent gets no copy. Not: plain text.

**Configuration to a recording server**

- [P] Pulled by revision: `GET /api/server/config?after=812` waits up to 30 s and answers
  `{"revision":815,"full":false,"put":[{"kind":"sensor","id":"..."}],"gone":[{"kind":"layer","id":"..."}]}`.
  After too long a gap everything comes. Not: pushed changes, where a missed one is lost.
- [decided: N11] It keeps working without the management server. [P] It starts from its last configuration, a file with the logins encrypted. Not: waiting at start.
- [P] Each item is applied alone and reported (`applying` with step, `applied`, `failed` with an `ApiError`; N1, N2). Not: all or nothing.

**Parent and child**

From other systems:

- Milestone Federated Architecture [D]: we take the tree of complete systems, where a child runs alone, and leave roles kept at each site [U].
- Milestone Interconnect [D]: we take recordings fetched later over a slow link, and leave remote cameras as a lesser kind.
- Genetec Federation [D]: we take names and states copied up, so the tree stays visible, and leave configuration at the remote system [U].

- [P] **Each row has one owner that writes it; others have a copy.** Users, roles, permissions and the site tree: the parent. Everything else: the management server of its site. Ids are UUIDs. Not: two writers and conflicts settled by hand.
- [P] A change goes to the owner, from whichever page. The parent hands it down over the waiting request:
  `{"id":"...","user":"...","method":"PATCH","path":"/api/devices/...","seen":812,"body":{}}`.
  The child checks the right with its copy, writes, audits the real user and answers. If the row is newer than `seen`, it refuses. Not: one shared account for the parent.
- [P] Down: `GET /api/site/config?after=57`, as for a recording server, brings the users, roles and permissions that reach this site, and ended sessions. Not: all users to every site.
- [P] Up: `POST /api/site/report` with `{"site":"...","from":4100,"to":4118,"put":[],"gone":[]}` for tree and states; in batches by `(server, seq)`
  events from `warning` up and those a rule of the parent names, all audit entries, hourly statistics. A search asks the child for the rest. Not: everything over a slow link.
- [P] Joining: the parent's address is typed at the child and accepted once at the parent, which maps the old users of the child to its own or drops them. On leaving, the child owns its copy. Not: a new installation.
- [P] Parent away: the child records, runs rules, configures its devices and signs people in from its copy (Q3). Users and roles cannot be changed there, and the page says why; the parent shows the last known state and its age. Not: a child that waits.
- [open Q6] Changes made at the parent while the child is away. [open Q7] How deep the tree goes.
- [P] A place without a management server is a site too, run by the parent. Not: one everywhere.

## 3. The video pipeline of a recording server

```
source -> packets, undecoded -> ring in memory -+-> writer -> disk
                                                +-> live clients, relay, RTSP out
                                                +-> worker: decode analysis stream -> layers
```

- [decided: C] ONVIF, generic RTSP, RTMP in; H.264, H.265, AV1; audio.
- [decided: N4] Adding a camera looks for main and sub stream; analysis takes the sub stream. [P] Over ONVIF we ask for about 640 x 360, 5 to 10 frames and one key frame a second, and show what the camera made of it. Not: factory settings, a high load.
- [P] One connection per stream for all uses; reconnect after 1, 2, 5, 10, 30 s plus a random part. Not: one per viewer.
- [P] Time is the recording server's clock in UTC, smoothed by the stream's timestamps. Not: camera clocks.

- [decided: N12] Recording never decodes. [P] Fragmented MP4 from a muxer of ours, a fragment at most 2 s long: any player opens it, and a crash costs only the last fragment. Not: a format of our own.
- [P] A segment is 10 minutes or 1 GiB and starts with a key frame. Not: 1 minute, 430,000 files a day for 300 streams.
- [P] Layout: `<storage>\<server>\<sensor>\<stream>\<date>\<time>.mp4`, with `.idx` beside it (per fragment: time, offset, length, key frame, motion, profiles, checksum; can be rebuilt) and one `day.idx` (per segment: start, end, size, state, SHA-256). Not: a database.
- [P] A profile's mode: always, on motion or event, never. Seconds before an event come from the ring, limited per server (300 cameras at 4 Mbit/s: 150 MB each). Not: a free choice.
- [P] A stream is written once, however many profiles use it. The index names the profiles that want a fragment, not dates, so changed retention holds for old recordings too. Not: a file per profile.
- [P] Playback shows the best stream for each moment and says which. Export copies fragments unencoded and adds who, when, why and the SHA-256 sums. Not: a decoded export, no longer the original.
- [P] Encryption is the disk's (BitLocker, LUKS). Not: ours; a lost key loses everything.

- [P] Retention is days per profile plus a limit per storage. When the shorter profile ends, what a longer one wants moves to that one's storage, cut at key frames, undecoded; the rest goes, never a locked span. Losing days to the limit is an event. Not: silently keeping less.
- [P] Below the free reserve (5 percent or 50 GB, the smaller) the oldest unlocked segments go. With only locked ones left, recording stops with an error naming them. Not: deleting those.
- [P] Each disk has its own writer and bounded queue. One that hangs for 10 s is taken out (an event), its sensors move to another storage, and it is tried again each minute. Not: one writer for all.

- [P] The page decodes with WebCodecs, so we control stepping and speed. A codec the browser lacks is named and another stream offered. Not: transcoding, against N12.
- [open Q2] The direct connection: a browser silently refuses a server whose self-signed certificate it does not trust.
- [P] Browsers get a second certificate, renewed by the server itself. Not: one for both; its short life (Q2) would break the registration.
- [P] Frames, direct and relay (WebSocket), are the packets of Milestone's image server protocol ("GenericByteData", N13): big-endian; type (video, sound, ONVIF metadata), length, codec, sequence, flags, times in ms; a header of 32 bytes, 42 for sound [D]. It covers our codecs, and the Rust reader of OpenXClient (`imageserver.rs`, MIT) has read a real system. Not: a format of ours, or base64 in JSON.
- [P] Its XML requests and multipart answers are not taken; ours are JSON. A packet does not name its stream, so each stream has its own connection. Not: a changed header.
- [U] Whether Milestone's terms or patents limit the format in another product: clear before the first release.
- [P] A slow client skips to the next key frame; its queue is bounded. Not: holding up the writer.
- [decided: C] RTSP out. [P] Off by default, with its own login. Not: always open.

| Crate | Layer | What | Heavy dependency |
|---|---|---|---|
| `bh-media`, `bh-mp4` | 0 | packets, frame format; MP4 over bytes | |
| `bh-rules`, `bh-rights` | 0 | event to actions; user and tree to yes or no | |
| `bh-archive` | 1 | segments, index, retention, disks | |
| `bh-rtsp`, `bh-rtmp` | 1 | streams | one crate each |
| `bh-onvif` | 1 | find, set up, events | XML parser |
| `bh-direct` | 1 | the way of Q2 | QUIC or WebRTC |
| `bh-decode`, `bh-infer` | 1 | packets to frames; frames to objects | FFmpeg (Q4); ONNX Runtime |
| `bh-mqtt`, `bh-opcua` | 1 | connectors | one client each |
| `bh-vision`, `bh-pipeline` | 2 | layers; source to ring to writer, clients, worker | |
| `bh-worker` | 4 | program that decodes | |

- [P] Layer 1 may use every crate of layer 0 (a change of A). Not: all in `bh-model`, rebuilt each time.
- [P] Decoding runs in processes of its own, restarted when they die. Not: where a crash ends recording.
- [P] RTSP with the crate `retina` (MIT or Apache-2.0; H.264, H.265, AAC, ONVIF metadata; AV1 and TLS not named, UDP experimental [D]). Not: FFmpeg, native code while recording. The owner approves each dependency (A).

## 4. Vision layers

- [decided: N5] Ordered: privacy mask, motion, object detection, tracker. Each uses what those below produced.
- [decided: C] A stream is decoded once for all layers. A layer is internal or external (the camera delivers); the rest sees no difference.
- [P] Built in the order motion, camera health, privacy mask, objects, tracker. Not: objects first.
- [P] A layer is a function with state: `step(frame, below, settings) -> output`, with `regions` (coordinates 0 to 1), `objects` (class, score, box, track), `events` and `gauges` (name, value, threshold, would trigger). `below` holds the lower outputs. Not: layers that call each other.
- [P] Each layer states its need (motion: grey, 5 a second; objects: colour) and the stack decodes the largest. Not: decoding per layer.
- [P] Without a sub stream only key frames of the main stream are decoded, and the page says so. Not: decoding 4K.
- [decided: N3] The live value stands beside the setting. [P] The worker tries the unsaved settings and sends `gauges` 5 times a second. Not: saving in order to try.
- [open Q9] The privacy mask and the recording.
- [P] Tracks are files beside the segments, with one summary row each in Postgres. Not: every box, 130 million rows a day.

- [decided: N12] 200 to 300 cameras per server, the cost shown as a statistic, a test with hundreds of simulated cameras.
- [P] Budget for recording plus motion: 1 percent of a core and 20 MB (without the ring) per camera, printed by `cargo xtask load` with N simulated cameras from the first pipeline step on. Not: a number only at the end.
- [P] Under too much load the analysis lowers its rate and says so. Not: lost recording.
- [P] Decoding uses the processor; graphics cards come with objects. Not: one required.

## 5. The event layer

- [decided: C] One event layer, one schema; connectors bring no data model or page of their own.
- [P] The schema is ours, mapped from and to ONVIF Profile M. Not: Profile M itself, a camera standard without machines, users and system faults.

```
{"id":"...","server":"...","seq":48213,"time":"2027-03-01T08:15:02.120Z",
 "type":"motion","phase":"start","key":"...","source":{"kind":"layer","id":"..."},
 "sensor":"...","level":"info","values":{"area":"0.12"},"cause":null}
```

  `source.kind`: `device`, `part`, `layer`, `connector`, `system`, `user`. `phase`: `start`, `end`, `once`; start and end share `key`. `cause` is an `ApiError` (N1); the page makes the sentence (N6).
- [P] The recording server writes events to an outbox file, sends batches (500, or each second) and deletes what is confirmed; `(server, seq)` is unique, so twice is harmless. Not: no outbox.
- [P] The outbox keeps 7 days or 1 GB; then the oldest `info` events go, and one event says how many. Not: unlimited.
- [P] Clients get one event stream, filtered by rights, and resume from the last number. Not: polling.
- [P] `bh_event` is partitioned by day, old days dropped whole; a search always has a span. Not: a search engine for 3 million rows a day.
- [P] A rule has `when` (types, sources), `if` (schedule, state, values), `then` (actions). It runs at the lowest server that holds its events and actions: recording server, child, parent; the page shows which. A chain ends after 5 steps. Not: all in the middle, against N11.
- [P] A connector runs on a chosen server, often at the machine's site: ONVIF events, MQTT and HTTP first, then TCP and OPC UA. A mapping turns messages into events; sending is a rule action with time limit and bounded queue. Not: only in the middle.

## 6. Clients and access

- [open Q1] Where users come from. [decided: N13] Once, at the parent.
- [P] Rights are verbs (live, playback, export, control, configure, give rights) on a site, recording server, group or sensor, and hold for all below. Roles add up, without "deny". Not: deny rules nobody can follow.
- [decided: N13] A sub-administrator gets one site, or one recording server of it. [P] They see only that part and give only rights they hold there. A sensor counts to its home server also during failover. Not: rights that move with the recording.
- [decided: N11] A recording server recognises a client without asking for each request. [P] By a ticket `{"user","roles","session","servers","until"}`, signed (Ed25519) by the management server it belongs to, valid 10 minutes, renewed in the background. Public key and rights of the roles come with the configuration. Not: a shared secret.
- [P] For a camera of a child, the parent passes the question for the ways down; the child checks and signs. Not: a second signer at every recording server.
- [P] A session is a cookie closed to scripts; not: a token in browser storage. Ended sessions and removed rights come with the configuration and are applied to open streams. Not: a check only at the start.
- [open Q3] How long last known rights hold while the server above is away.
- [P] The page asks `GET /api/sensors/{id}/ways`:
  `{"ticket":"...","ways":[{"kind":"direct","address":"192.0.2.10:8444","hash":"..."},{"kind":"relay","path":"..."}]}`.
  It tries the direct ones in order, 2 s each, then the relay (through child and parent), and direct again each minute. Not: both at once.
- [P] The relay has a limit and says when it is full. Not: video that chokes sign-in.

## 7. Operations

- [decided: N9] Services report numbers. [P] Every 10 s in memory for an hour; 5-minute rows for 30 days, hourly ones for 2 years. Not: a time series database.
- [decided: N10] Service log as files, audit log in Postgres, no third; one action makes the support bundle. [P] The management server collects it over the open links, children included, and names who did not answer. Not: a shared folder.
- [decided: N7] New versions are found or given by hand, the maker's signature is checked, everything is updated from the page.
- [P] Order: parent, child, its recording servers one by one; each still understands a lower one that is one minor version older. The upper one hands out the package, the previous one is kept, migrations only add. Not: all at once.
- [P] A small service with the needed rights runs only for an update. Not: full rights for all.
- [decided: N12] Thousands of devices from the first version. [P] Lists are paged by key and searched in the database; the tree loads a branch when opened; status is sent as changes; `cargo xtask test-db` gets 5,000 sensors. Not: pages by offset.

## 8. High availability

- [decided: C] Failover is the recording server in a second role; SD cards in the cameras fill the gap afterwards.
- [decided: N13] The page assigns a failover server or a group to each recording server and shows both side by side. [P] All are under the same management server; in a group the first free one takes over. Each holds the configuration beforehand. Not: fetching it in the emergency.
- [P] It asks its servers for a sign of life each second and takes over after 10 s (the next in a group 5 s later), unless the management server says the server still records. With no answer from either it takes over: better twice than not at all. Not: the management server alone decides.
- [P] On return the original records first, then the failover server lets go. Not: a second gap.
- [open Q8] How the failed server's archive stays reachable. The timeline, joined from `bh_archive_home`, shows "recorded, server not reachable", not a gap.
- Hard: 10 to 20 s are missing without SD cards; some cameras refuse a second connection; one failover server has room for one failed server.

- [P] Management server: independence first. Recording, local rules, failover and child sites go on without it; sign-in, configuration, relay and rules across servers stop. Not: doubling it first.
- [open Q11] Standby or several active ones.
- Hard: a safe automatic switch needs three machines; Patroni on Windows is doubtful [U]; `bh-db` needs TLS first (V1 stays on one computer, A); its keys and certificate must reach the second server safely.

## 9. The AI agent and MCP

- [decided: C] The agent uses the API of the page; everything works by hand too. The VMS is an MCP server.
- [P] `bh-agent` and `bh-mcp` (layer 3) run in the management server and call the routes as the signed-in user. Not: a service with rights of its own.
- [P] It reads what the user may read. Pictures reach a model only when needed, with an audit line; secrets never. Not: access to the database.
- [open Q10] What it may change, and which model.
- [P] A change is a plan with before and after; a person confirms it in the page, then it runs with the audit line "user X, through the agent". The service enforces it. Not: consent told by the model.
- [P] Never through agent or MCP: deleting recordings, removing locks, users and roles, certificates, updates. Not: a warning; pictures can mislead a model.

## 10. Order of work after V1

[P] Steps 1 to 8 reach the first useful state: a camera records with motion and is seen in the page. Q5 comes before any release. Not: all inputs first.

| Step | Result | To settle first |
|---|---|---|
| 1 | Trials: direct way in three browsers; decode cost of 300 sub streams | |
| 2 | Sign-in, administrator role, sessions, audit | Q1 |
| 3 | The whole tree of section 2 with parent link and owners; configuration by revision | |
| 4 | RTSP in, ring, MP4, index; simulated cameras, `xtask load` | RTSP crate |
| 5 | Live in the page: ticket, ways, direct, relay | Q2, Q3 |
| 6 | Playback, timeline, retention by profile, full and failed disk | |
| 7 | Worker, decoding, motion with live value | Q4 |
| 8 | Events, outbox, recording on motion; 300 cameras in budget | |
| 9 | ONVIF: find, add many, set sub stream, inputs, outputs, events | XML crate |
| 10 | Roles, sub-administrators, groups, export, locks | |
| 11 | Child sites: join, one tree, users down, changes to the owner, reports up | Q6, Q7 |
| 12 | Rules, MQTT, HTTP events | |
| 13 | Failover and return, groups | Q8 |
| 14 | Statistics, bundle, central update | maker's signing key |
| 15 | Privacy mask, objects, tracker, external layers | Q9 |
| 16 | MCP and agent: reading, then plans | Q10 |
| 17 | Redundant management server | Q11 |

[P] From step 3 on every change goes through one function that finds the row's owner, tested with two management servers. Not: sites added later.

[P] PTZ, audio layers, RTMP in, RTSP out, OPC UA, maps, views and SD card fill are designed before their step. Not: now.

## 11. Questions for the owner

All [open], the earliest needed first.

1. **Users.** A: own only. B: own first, then OpenID Connect. C: Active Directory from the start. **Recommended: B**, with an own emergency administrator per management server; a cut-off child signs in only own users.
2. **Direct way from the browser.** A: WebTransport; the page gets the hash of a short-lived certificate (two weeks) from the management server; in current browsers since March 2026 [D]; needs UDP [U]. B: WebRTC, the concept's suggestion; many packages, less control. C: WebSocket with our own authority on every client, against N8. **Recommended: A**, if step 1 confirms it.
3. **Last known rights** while the server above is away. A: end after 10 minutes. B: signed-in clients go on for 12 hours at a recording server; a child signs in from its copy for 30 days, then only the emergency administrator. C: without end. **Recommended: B**; the price: a removed right lasts longer at a cut-off site, and password hashes lie at the child.
4. **FFmpeg as decoder.** Its LGPL is outside our allowed licences (dynamic linking, no GPL parts, source supplied); codec patents may cost fees [D]. A: accept that. B: the systems' own decoders, two code paths. C: a permissive one, fewer codecs. **Recommended: A**, only in the worker, after legal advice.
5. **Open source.** A: open. B: closed. C: open with paid parts. **Recommended:** decide before the first release; until then no dependency that rules one out.
6. **Changes at the parent while a child is away.** A: refused with the reason; the child's own page works. B: applied later, perhaps to something changed meanwhile. **Recommended: A.** Users and roles change at the parent at once; the child gets them when it is back.
7. **Levels of sites.** A: parent and children. B: children of children, for groups of companies. **Recommended: A first**; the model allows B.
8. **Archive of a failed server.** A: away until it returns. B: shared storage. C: a copy on a second server, double disk and network. **Recommended: A first**, then C for chosen cameras.
9. **Privacy mask and recording.** A: masked in analysis and display, the file holds everything. B: by the camera where it can, else A with a notice and a right "see without mask"; without it no raw stream. C: encode again, many times the load. **Recommended: B.**
10. **Agent.** Changes: A: only proposes. B: carries out after consent. C: small things alone. Model: cloud, local, or the customer's choice. **Recommended: B, customer's choice**, off until chosen; pictures may leave the site.
11. **Redundant management server.** A: restarted by the virtual machine platform. B: two servers, switched by hand. C: several active ones with a three-node database. **Recommended: A first, then C on Linux.**

End of the guide.
