# Architecture after V1: the heart

What the lead cuts sprints from, and what the owner still has to decide. Each item starts with its standing:

- [decided: source] by the owner. N1 to N12: `docs\agents\owner-notes.md`; C: the concept; A: `AGENTS.md`.
- [proposed] with the reason. "Not:" names the rejected alternative.
- [open Qn] the owner decides, see section 11. The text assumes the recommendation.

Facts: [D] from documentation, [U] not checked. Loads and sizes are estimates [U].

## 1. The picture

```
page, agent, MCP -- light: HTTPS + JSON --> management server --> Postgres
      |                                       ^
      | heavy, direct first                   | config, events, status, relay
      v                                       | (opened by the recording server)
recording server, site A ---------------------+---- recording/failover, site B
      ^
   devices (ONVIF, RTSP, RTMP in)
```

- [decided: N11] Light data goes through the management server. Live, playback and export go directly to the recording server; the management server relays only when that fails, and the user sees which way and why. This replaces the "single entry point" of the concept.
- [decided: N11] Several sites; links may be slow or down, recording and rules go on.
- [decided: C] Services speak HTTP with JSON over HTTPS, both with certificates. No bus, no gRPC.
- [proposed] Video uses one binary frame format of ours (section 3) over such connections. Not: base64 in JSON, a third more bytes.
- [proposed] The recording server opens every connection to the management server, also for a relay: it keeps a request waiting there and is told what to do. A site then opens no port toward it. Not: calls from the management server, which fail behind address translation.

## 2. The data model of the heart

[proposed] Only the management server writes to Postgres: one place for rights and audit. Not: database access from every site.

| Thing | What it is | Where | Who writes |
| --- | --- | --- | --- |
| Site | Place, name, time zone | `bh_site` | management |
| Server | Role, version, fingerprint, site | `bh_registration` | management |
| Address | `host:port`, local or external, order to try | `bh_server_address` | technician; server suggests |
| Device | A box with one address and login | `bh_device` | management |
| Channel | One picture or sound source, "a camera" to users | `bh_channel` | management |
| Stream | `main` or `sub`: codec, size, rate, GOP | `bh_stream`; measured: memory | management; recording server measures |
| Storage | A folder on a disk, with a limit | `bh_storage` | management |
| Segment | Minutes of one stream, with index | files | recording server |
| Archive home | Which server recorded a channel, from when to when | `bh_archive_home` | management, from reports |
| Lock | A span never deleted, who and why | `bh_lock`, copy at the server | management |
| Layer | Entry in a channel's stack, settings | `bh_layer` | management |
| Layer output | Regions, tracks, numbers | memory; tracks as files | recording server |
| Event | Something that happened | outbox file, then `bh_event` | finder; management stores |
| Rule | When, if, then | `bh_rule` | management |
| User, role, permission | Who; a named set; a right on a site, group or channel | `bh_user`, `bh_role`, `bh_permission` | management |
| Audit entry | Who changed what, before and after | `bh_audit`, only added to | management |
| Statistic | Name, value, unit, time | memory (fine), `bh_stat` (coarse) | each service; management collects |

- [decided: N4, N10, N11] Main and sub stream; one audit table; several addresses and a site per server.
- [proposed] Archive, rights and rules hang on the channel, so a replaced camera keeps them. Not: on the device.
- [proposed] Channels lie in nested groups (`bh_group`), and a permission holds for all in a group. Not: rights per camera only.
- [proposed] Camera passwords are encrypted in Postgres, the key is a file of the management server. Not: plain text; a copied database would open every camera.

**Configuration to a recording server**

- [proposed] Pulled by revision. The server asks `GET /api/server/config?after=812`, which waits up to 30 s:
  `{"revision":815,"full":false,"put":[{"kind":"channel","id":"..."}],"gone":[{"kind":"layer","id":"..."}]}`.
  After too long a gap it gets everything. Not: pushed changes, where a missed one is lost.
- [decided: N11] It keeps working without the management server. [proposed] It starts from its last good configuration, kept as a file with the camera logins encrypted. Not: waiting for the management server at start.
- [proposed] Each item is applied alone and reported (`applying` with step, `applied`, `failed` with an `ApiError`), as N1 and N2 ask. Not: all or nothing, where one bad camera blocks the rest.

## 3. The video pipeline of a recording server

```
source -> packets, undecoded -> ring in memory -+-> writer -> disk
                                                +-> live clients, relay, RTSP out
                                                +-> worker: decode sub stream -> layers
```

**In**

- [decided: C] ONVIF, generic RTSP, RTMP in; H.264, H.265, AV1; audio.
- [decided: N4] Adding a camera looks for main and sub stream; analysis takes the sub stream.
- [proposed] Over ONVIF we ask for a sub stream of about 640 x 360, 5 to 10 frames a second, a key frame each second, and show what the camera made of it: the cheapest lever on load. Not: factory settings.
- [proposed] One connection per stream for all users of it; reconnect after 1, 2, 5, 10, 30 s plus a random part. Not: one per viewer, which many cameras refuse.
- [proposed] Time is the recording server's clock in UTC, smoothed by the stream's timestamps; the camera's difference is shown. Not: camera clocks, often wrong.

**Writing**

- [decided: N12] Recording never decodes.
- [proposed] Fragmented MP4 from a muxer of ours, a fragment at most 2 s long whatever the GOP. Any player opens it, and a crash costs only the last fragment. The earlier project did so without FFmpeg. Not: a format nobody else reads, or video in a database.
- [proposed] A segment is 10 minutes or 1 GiB and starts with a key frame: about 43,000 files a day for 300 streams. Not: 1 minute, ten times the files.
- [proposed] Layout: `<storage>\<server>\<channel>\<stream>\<date>\<time>.mp4`, with `.idx` beside it (per fragment: time, offset, length, key frame, motion, checksum; can be rebuilt) and one `day.idx` (per segment: start, end, size, state, SHA-256). Not: an embedded database, one more dependency whose loss hides the whole archive.
- [proposed] Playback reads day, segment, then the key frame before the time wanted. Export copies fragments unencoded and adds who, when, why and the SHA-256 sums. Not: export by decoding, slow and no longer the original.
- [proposed] Modes: always, on motion or event, never. Seconds before an event come from the ring; 300 cameras at 4 Mbit/s need 150 MB for each such second, so the ring has a limit per server. Not: a free choice.

**Disks**

- [proposed] Retention is days per channel plus a limit per storage. Whole segments go, oldest first, never a locked one. Losing days to the limit is an event. Not: silently keeping less.
- [proposed] Below the free reserve (5 percent or 50 GB, the smaller) the oldest unlocked segments of all channels go. If only locked ones are left, recording stops with an error that names them. Not: deleting locked spans.
- [proposed] Each disk has its own writer and bounded queue. One that fails or hangs for 10 s is taken out, its channels move to another storage, the gap is an event, and it is tried again each minute. Not: one writer, where one disk stops all.

**Out**

- [proposed] The page decodes with WebCodecs, so we control stepping and speed. A codec the browser lacks is named and the sub stream offered. Not: transcoding on the server, against N12.
- [open Q1] The direct connection. A browser silently refuses a page's connection to a server whose self-signed certificate it does not trust. Unsolved, N11 needs work on every client.
- [proposed] The certificate for browsers is a second one, renewed by the server itself; the one other services recognise by fingerprint stays. Not: one for both; its short life (Q1) would break the registration.
- [proposed] The relay carries the same frames over a WebSocket, so the page has one player. A frame is a short header (version, kind, channel, stream, time, flags, length) and the packet; a topic file will hold it. Not: MP4 to the page, more delay.
- [proposed] A slow client skips to the next key frame; its queue is bounded. Not: letting it hold up the writer.
- [decided: C] RTSP out for other systems. [proposed] Off by default, with its own login. Not: open to the network.

**Crates**

| Crate | Layer | What | Heavy dependency |
| --- | --- | --- | --- |
| `bh-media`, `bh-mp4` | 0 | packets, codecs, frame format; MP4 over bytes | |
| `bh-rules` | 0 | event and rule to actions, no I/O | |
| `bh-archive` | 1 | segments, index, retention, disks | |
| `bh-rtsp`, `bh-rtmp` | 1 | streams | one crate each |
| `bh-onvif` | 1 | find, set up, events | XML parser |
| `bh-direct` | 1 | the way of Q1 | QUIC or WebRTC |
| `bh-decode`, `bh-infer` | 1 | packets to frames; frames to objects | FFmpeg (Q2); ONNX Runtime |
| `bh-mqtt`, `bh-opcua` | 1 | connectors | one client each |
| `bh-vision` | 2 | stack, motion, tracker | |
| `bh-pipeline` | 2 | source to ring to writer, clients, worker | |
| `bh-worker` | 4 | program that decodes | |

- [decided: A] One home per heavy dependency.
- [proposed] The layer rule changes: layer 1 may use every crate of layer 0. Not: all of it in `bh-model`, which would rebuild everything.
- [proposed] Decoding runs in child processes (`bh-worker`), restarted when they die: a crash in native code costs seconds of analysis, never recording. Not: in the recording process.
- [proposed] RTSP with the crate `retina` (MIT or Apache-2.0; H.264, H.265, AAC, ONVIF metadata; its page names neither AV1 nor TLS, UDP is experimental [D]). AV1 would be our addition. Not: FFmpeg for input, native code in the recording process. The owner approves each dependency (A).

## 4. Vision layers

- [decided: N5] Ordered: privacy mask, motion, object detection, tracker. Each uses what those below produced.
- [decided: C] A stream is decoded once for all layers. A layer is internal (we compute) or external (the camera delivers); the rest of the system sees no difference.
- [proposed] A layer is a function with state: `step(frame, below, settings) -> output`. `frame` is grey, colour on request; `below` holds the lower layers' outputs. `output` has `regions` (coordinates 0 to 1), `objects` (class, score, box, track), `events` and `gauges` (name, value, threshold, would trigger). Not: layers that call each other, which hides the order.
- [proposed] Each layer states its need (motion: grey, 5 a second; objects: colour, where motion is) and the stack decodes the largest one. Not: decoding per layer.
- [proposed] Without a sub stream only key frames of the main stream are decoded, and the page says so. Not: decoding 4K.
- [decided: N3] The live value stands beside the setting. [proposed] The worker runs the unsaved settings as a trial and sends `gauges` 5 times a second until the page closes. Not: saving in order to try.
- [open Q3] Does the privacy mask cover the recording too?
- [proposed] Tracks are files beside the segments; one summary row per track goes to Postgres. Not: every box, 130 million rows a day for 300 cameras.

**Cost per camera**

- [decided: N12] 200 to 300 cameras per server, little load with motion detection, the cost shown as a statistic, a test with hundreds of simulated cameras.
- [proposed] Budget for recording plus motion: 1 percent of a core and 20 MB without the ring per camera, so 3 cores for 300. Not: a number only at the end.
- [proposed] `cargo xtask load` plays test streams as N cameras from the first pipeline step on and prints processor, memory and disk per camera; workers count decode and layer time per channel. Not: only before a release.
- [proposed] Under too much load the analysis lowers its rate evenly and says so; recording goes first. Not: growing queues.
- [proposed] Decoding uses the processor first, graphics hardware comes with object detection. Not: a required graphics card.

## 5. The event layer

- [decided: C] One event layer, one schema; connectors bring no data model or page of their own.
- [proposed] The shape, in `bh-model`:

```
{"id":"...","server":"...","seq":48213,"time":"2027-03-01T08:15:02.120Z",
 "type":"motion","phase":"start","key":"...","source":{"kind":"layer","id":"..."},
 "channel":"...","level":"info","values":{"area":"0.12"},"cause":null}
```

  `source.kind`: `device`, `layer`, `connector`, `system`, `user`. `phase`: `start`, `end`, `once`; start and end share `key`. `cause` is an `ApiError` (N1); the page makes the sentence (N6). Not: free text or a shape per source.
- [open Q4] Own schema, or ONVIF Profile M.
- [proposed] The recording server writes events to an outbox file, sends batches (500, or each second) and deletes what is confirmed. `(server, seq)` is unique, so sending twice is harmless. Not: sending without an outbox.
- [proposed] With the link down the outbox keeps 7 days or 1 GB; then the oldest `info` events go first, and one event says how many. Not: unlimited.
- [proposed] Clients get one event stream from the management server, filtered by rights, and resume from the last number seen. Not: polling.
- [proposed] `bh_event` is partitioned by day, old days dropped whole; indexes on time, channel and time, type and time; a search always has a span. 3,000 cameras can make 3 million rows a day. Not: a search engine.
- [proposed] A rule has `when` (types, sources), `if` (schedule, state, values), `then` (actions). It runs on the recording server if event and actions belong there, else on the management server; the page shows which. Not: all in the middle, against N11.
- [proposed] A connector (MQTT, OPC UA, HTTP, TCP) runs on a chosen server, often the one at the machine's site. A mapping turns messages into events; sending is a rule action with time limit, bounded queue and an event on failure. Not: only at the management server.
- [proposed] A chain of rules ends after 5 steps with an event. Not: endless loops.

## 6. Clients and access

- [open Q5] Where users come from.
- [proposed] Session cookie, closed to scripts. Not: a token in browser storage.
- [proposed] Rights are verbs (live, playback, export, control, configure) on a site, group or channel. Roles add up, without "deny". Not: deny rules, which nobody can follow.
- [decided: N11] A recording server recognises a client without asking for each request. [proposed] By a ticket `{"user","roles","session","servers","until"}`, signed by the management server (Ed25519), valid 10 minutes, renewed in the background. Public key and rights of the roles come with the configuration. Not: a shared secret per server, which a failover server would need too.
- [proposed] Ended sessions and removed rights reach the servers with the configuration; open streams are checked again. Not: a check only at the start.
- [open Q6] What clients may do while the management server is away.
- [proposed] The page asks `GET /api/channels/{id}/ways`:
  `{"ticket":"...","ways":[{"kind":"direct","address":"192.0.2.10:8444","hash":"..."},{"kind":"relay","path":"..."}]}`.
  It tries the direct ones in order, 2 s each, then the relay, remembers what worked per server and tries direct again each minute. Not: both at once, which loads the slow link.
- [proposed] The relay has a total limit and says when it is full. Not: video that chokes sign-in.

## 7. Operations

- [decided: N9] Services report numbers, kept with an upper end. [proposed] Every 10 s in memory for an hour; 5-minute rows in `bh_stat` for 30 days, hourly ones for 2 years. Not: a time series database.
- [decided: N10] Service log as files, audit log in Postgres, no third; one action makes the support bundle. [proposed] The management server collects it over the open links and names servers that did not answer; a request id runs through all lines. Not: a shared folder.
- [decided: N7] New versions are found or given by hand, the maker's signature is checked, everything is updated from the page, recording servers one by one.
- [proposed] The management server goes first and understands recording servers one minor version older. It hands out the package, since sites may lack internet. The previous package is kept, and migrations only add. Not: all at once.
- [proposed] A small update service with the needed rights runs only for an update and takes only signed packages. The earlier project dropped self-update for lack of rights. Not: all services with full rights.
- [decided: N6] English and German; services send codes and values.
- [decided: N12] Thousands of devices from the first version. [proposed] Lists are paged by key (200 at a time) and searched in the database; events, statistics and adding cameras are batched; status is sent as changes only; `cargo xtask test-db` gets data with 5,000 channels. Not: pages by offset, slow and wrong when rows are added.

## 8. High availability

**Recording server**

- [decided: C] Failover is the recording server in a second role; SD cards in the cameras fill the gap afterwards.
- [proposed] It covers a named group of servers and holds their configuration beforehand. Not: fetching it in the emergency.
- [proposed] It asks its servers for a sign of life each second and takes over after 10 s, unless the management server says the server still records. With no answer from either it takes over: better twice than not at all. Not: the management server alone decides.
- [proposed] On return the original records first, then the failover server lets go, camera by camera. Not: a hard switch, a second gap.
- [open Q7] How the failed server's archive stays reachable. In every case the timeline is joined from `bh_archive_home` and shows "recorded, server not reachable", not a gap.
- Hard: 10 to 20 s are missing without SD cards; some cameras refuse a second connection while the first hangs; one failover server has room for one failed server, and the page must say so; outbox events come only on return.

**Management server and Postgres**

- [proposed] Independence comes first: recording, local rules and failover go on without it. Sign-in, configuration, relay and rules across servers stop. Not: doubling it before that is proven.
- [open Q9] Standby or several active ones.
- Hard: the service is easy to double, the database is not. A safe automatic switch needs a third voice, so three machines. Patroni on Windows is doubtful [U]. V1 reaches the database without encryption on the same computer only (A), so `bh-db` needs TLS first. Signing key, password key and certificate must reach the second server safely. Two active servers need a lock in Postgres for their single jobs.

## 9. The AI agent and MCP

- [decided: C] The agent is part of the product and uses the same API as the page; everything works by hand too. The VMS is an MCP server.
- [proposed] `bh-agent` and `bh-mcp` (layer 3) run in the management server and call the routes as the signed-in user, with one list of tools made from the routes. Not: a service with rights of its own.
- [proposed] It reads what the user may read. Pictures go to a model only when the request needs them, with an audit line. Passwords, keys and tickets never. Not: access to the database.
- [open Q10] What it may change, and which model.
- [proposed] A change is a plan with before and after; a person confirms it in the page, then it runs with a state per item and the audit line "user X, through the agent". The service enforces this. Not: consent reported by the model.
- [proposed] Never through agent or MCP: deleting recordings, removing locks, users and roles, certificates, updates. Not: a warning only; names and text in pictures can mislead a model.

## 10. Order of work after V1

[proposed] Steps 1 to 8 reach the first useful state: **the first camera records with motion and is seen in the page.** Not: all inputs before the first picture.

| Step | Result | To settle first |
| --- | --- | --- |
| 1 | Two throwaway trials: direct way in three browsers; decode cost of 300 sub streams | |
| 2 | Sign-in, administrator role, sessions, audit | Q5 |
| 3 | Site, address, device, channel, stream; configuration by revision | |
| 4 | RTSP in, ring, MP4, index; simulated cameras, `xtask load` | RTSP crate |
| 5 | Live in the page: ticket, ways, direct, relay | Q1 |
| 6 | Playback, timeline, retention, full and failed disk | Q8 |
| 7 | Worker, decoding, motion with live value | Q2 |
| 8 | Events, outbox, recording on motion; 300 cameras in budget | Q4 |
| 9 | ONVIF: find, add many, set sub stream, events | XML crate |
| 10 | Roles, groups, export, locks | |
| 11 | Rules, MQTT, HTTP events | Q11 |
| 12 | Failover and return | Q7 |
| 13 | Statistics, bundle, central update | maker's signing key |
| 14 | Privacy mask, objects, tracker, external layers | Q3, Q11 |
| 15 | MCP and agent: reading, then plans | Q10 |
| 16 | Redundant management server | Q9 |

[proposed] PTZ, audio layers, RTMP in, RTSP out, OPC UA, maps, views and SD card fill each get a topic file before their step. Not: designing them now.

## 11. Questions for the owner

1. [open] **Direct way from the browser.** A: WebTransport; the page gets the certificate's hash from the management server, the certificate is ECDSA and lives under two weeks, in current browsers since March 2026 [D]; needs UDP [U]. B: WebRTC, the concept's suggestion; many packages, playback harder to control. C: WebSocket with our own authority installed on every client, against N8. **Recommended: A**, if step 1 confirms it. With each, Chrome may ask before a public page reaches a local address [D].
2. [open] **FFmpeg as decoder.** Its LGPL is outside our allowed licences: dynamic linking, no GPL parts, source and notices supplied; codec patents may cost fees [D]. A: accept that. B: the systems' own decoders, two code paths. C: a permissive decoder, fewer codecs. **Recommended: A**, only in the worker, after legal advice.
3. [open] **Privacy mask and recording.** A: masked in analysis and display, the file holds everything. B: masked by the camera where it can, else A with a clear notice and a right "see without mask". C: decode and encode again, many times the load. **Recommended: B.** Without that right a client gets no raw stream of a masked channel.
4. [open] **Event and object schema.** A: ONVIF Profile M as it is. B: our own, mapped from and to it. **Recommended: B**; sensors, users and system faults do not fit a camera standard.
5. [open] **Users.** A: own only. B: own first, then OpenID Connect. C: Active Directory from the start. **Recommended: B**, always with one own administrator for emergencies.
6. [open] **Management server away.** A: tickets end after 10 minutes. B: signed-in clients go on for a set time, such as 12 hours. C: sign-in at the recording server. **Recommended: B**; the price is that a removed right lasts longer at a cut-off site.
7. [open] **Archive of a failed server.** A: away until it returns. B: shared storage. C: a copy on a second server, double disk and network. **Recommended: A first**, then C for chosen cameras.
8. [open] **Encrypted archive.** A: by the disk (BitLocker, LUKS). B: by us. **Recommended: A**; with B no player opens a file and a lost key loses everything.
9. [open] **Redundant management server.** A: the customer's virtual machine platform restarts it. B: two servers, switched by hand. C: several active ones with a three-node database. **Recommended: A first, then C on Linux.**
10. [open] **Agent.** Changes: A: only proposes. B: carries out after consent. C: small things alone. Model: cloud, local, or the customer's choice. **Recommended: B, customer's choice**, off until chosen, as pictures may leave the site.
11. [open] **First layers and connectors.** A: motion, privacy mask, camera health, then objects; ONVIF events, MQTT, HTTP, then OPC UA. B: objects or OPC UA earlier, for a first customer. **Recommended: A.**
12. [open] **Open source.** A: open. B: closed. C: open with paid parts. **Recommended:** decide before the first release outside; until then take no dependency that rules one out.

End of the guide.
