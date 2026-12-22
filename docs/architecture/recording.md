# Recording: how video is received, stored, found and played

Standing: **decided** (N = point in `docs\agents\owner-notes.md`), **open** (section 12); **[P]** proposed: every item without another mark. Facts: [D] documented, [U] not confirmed; loads, sizes and times are [U]. The wider picture: `docs\architecture.md`; frames from a device: `drivers.md`.

Words. A **key frame** can be decoded alone. A **GOP** is a key frame and all that needs it. A **fragment** is up to 2 seconds of one stream. A **segment** is one file of about 10 minutes. The **small stream** is the sub stream (N4).

## 1. The answer in short

- **decided** (N12): recording never decodes and never encodes. (N14): playback starts at any moment, in any codec, in both directions. (N11): the client asks the recording server directly, the management server relays only when that fails.
- Files, no database: a segment is one fragmented MP4 with its index at the end.
- The client is the player: it holds the clock, decodes, and discards what comes before the wanted picture.
- **decided** (owner): only the stream chosen for recording is recorded. A second one is an option per camera, off unless a person turns it on. So jumps, dragging and reverse work from that one stream.
- **decided** (N27): a stream is pulled only while something needs it, and still nobody waits for seconds. The large stream is the camera's highest resolution, the small one a lower, as profiles of our own where the camera allows it.

## 2. What we learned

- **Milestone** [D]: 200 to 300 cameras as the sensible size, pre-buffer in memory (limit 15 s), a second storage for old data. Not: a repair at start during which nothing is recorded. Its file layout is not public [U].
- **Nx Witness**, **Frigate** [D]: plain files by stream and date, a rebuildable index. Not: short files (1 minute, 10 s).
- **Moonfire NVR** [D] (GPL: ideas only): few disk seeks. Not: frames useless without the database.

**Container**: fragmented MP4. Readable after a crash, B-frames, export is a copy, players open it. Price: new codec parameters need a new file. Not: Matroska (seek index at the end), MPEG-TS (no index), our own (no other program opens it).

**OpenXClient** (MIT; `src\` and `web\` of that project). It has no RTSP input: receiving, writing and indexing are new.

- `src\h26x.rs`, `src\av1.rs`: parameter sets, size, codec string, `avcC`/`hvcC`, key frame test. Lacks B-frames, open GOPs, units without start codes.
- `src\archive.rs` (`Clock`, `plan`, `due`, `skip`): pure functions for seek, step and gaps, the model for our player. Weak: clock in the server, whole GOPs in memory, backwards only key frames, gaps guessed.
- `src\export.rs`, `src\soundtrack.rs`: MP4 writer, G.711 to FLAC. Weak: `stamps` is wrong for B-frames.
- `src\live.rs` (`Relay`, `Shared`): one upstream, many viewers. `web\js\archive.js`, `web\kit\components\live\worker.js`: decoder handling.

## 3. From the driver to the disk

Driver, then the **hub** of the stream (frames in memory), then its readers: the writer, live viewers and relay, RTSP out, and the worker that decodes for the vision layers.

- A stream is fetched once. Readers share each frame by reference, each with a bounded queue. A slow one skips to the next key frame. The writer comes first and is never slowed by a viewer.
- A frame has: media time, arrival time, the camera's UTC time if known, the kind of start point, "loss before this", and the bytes as length-prefixed units. MP4 and browsers take that form.
- **decided** (N18): a decoded stream is shared. **[P]** Only the worker decodes, fed from the same hub.
- Kinds of start point: `clean` (H.264 IDR, H.265 IDR and BLA, AV1 key frame, every MJPEG picture); `open` (H.265 CRA: a jump to a picture shown just before it starts one GOP earlier); none. An H.264 I-frame that is no IDR is no start point.
- A stream without any start point (gradual refresh) is asked for a key frame at each new segment. If none comes, the page says so, and what setting to change.

**Pre-buffer** (seconds before motion or an event)

- In memory, from the hub. It goes back to the key frame at or before the wanted second. Default 10 s, at most 30 s.
- Limits: 64 MB a stream, 4 GB a server (a setting). A stream that needs more, as with 60 s between key frames, is written to disk always and trimmed later (section 4).
- "On motion" costs one small decode of the small stream (N12). A camera that reports motion itself costs nothing.
- Recording ends with a fragment, not a GOP.

**Only while needed, and at once** (**decided**: N27; the way there: **[P]**)

- The hub keeps a list per stream of who needs it: a profile, a viewer, a layer, a settings page. The page shows it: "running, for: recording, 2 viewers".
- With nobody on the list, the camera session stays **ready**: signed in, set up, kept alive, not playing. The first need sends "play" and "key frame now".
- After the last viewer a stream runs on for 15 s, so switching views does not restart it.
- A setting per camera and stream, "always keep running", is for cameras that must start instantly or handle pausing badly. After three failed starts the server does this by itself and says why.
- **Join buffer**: the hub holds each running stream from its last key frame on. A viewer gets that at once. Cost: up to 2 MB for a large stream (4 s between key frames), 0.06 MB for a small one; for 300 cameras 0.3 GB on average, 0.6 GB at most. Above 100 frames decoding takes too long: the hub asks for a new key frame instead, at most every 2 s.
- **Last known picture**: the hub keeps the last key frame of the smallest stream that ran, still encoded, after the stream stops (about 30 MB for 300 cameras); after a restart it comes from the archive. The page shows it dimmed with its age, never as live. It is as old as the last use of a stream; over 24 h it is not shown.

Cases, with the time from click to first picture:

- **Recorded always**: the large stream runs. Join buffer sent in 20 ms, up to 100 frames decoded: under 0.3 s.
- **On motion, our detection**: the small stream runs for the layer; the large one see below. Small under 0.1 s; large under 0.3 s if it runs, else as next.
- **Not needed by anyone**: not recorded, no layer, no viewer. Nothing runs, sessions are ready. Play 50 ms, key frame 50 to 200 ms, send and decode 50 ms: 0.2 to 0.4 s. A camera that ignores the request: until its next key frame.
- **Many viewers**: each stream runs once, tiles take the small one. Only the server's output grows.
- **Settings page**: the stream shown, and the small one while a layer is set up. A changed codec restarts the stream, step by step (N2).

The page keeps its media connection open, so a click waits for no sign-in. If a camera refuses waiting sessions, a start takes a full sign-in, 0.5 to 1.5 s, and the page suggests "always keep running".

**On motion: where do the seconds before come from?** A stream that does not run has no past.

- **A. The large stream runs into memory.** Full picture from the first second. Price: 4 Mbit/s per camera all the time and 7 MB memory; only the disk is spared.
- **B. From the small stream**: 0.5 Mbit/s, 0.7 MB. Price: the seconds before, and up to 0.5 s after the start, are small pictures.
- **C. The camera's own event starts it.** Nothing runs. Price: no seconds before, and trust in the camera's detection.

**Recommended: A** for a motion profile: the first second often matters most. B is the option "save bandwidth" for slow links; it records the small stream for those seconds, so a person must turn it on. C is for cameras without our detection. With "always for 24 hours" beside it, the large stream runs anyway and the trade is gone (question 2).

## 4. On the disk

- `<storage>\<server>\<sensor>\<stream>\<UTC date>\<UTC time>.mp4` and one `day.idx` per folder.
- A **fragment** ends after 2 s and before every start point. So every start point begins a fragment.
- A **segment** ends at the first start point after 10 minutes or 1 GiB, and at once when the codec or the parameter sets really change (compared by content). So a segment has one set, in its header.
- When no start point comes, the driver asks the camera for one. After 20 minutes or 2 GiB the segment ends anyway and the next is marked "continues the one before". Axis allows up to 1023 frames between key frames [D]: 17 minutes at 1 frame a second.
- Sound and metadata are streams with files of their own. An export joins them.

**Index**: one entry of 96 bytes per fragment: start (UTC, microseconds), duration, offset, length, length of the first picture, number of frames, profiles that want it, flags (starts `clean` or `open`, loss, motion, event, from SD card, clock was set), camera clock difference, motion level, SHA-256. Single frames are in the fragment's own header.

- The open segment's entries are in memory. At its close they become the last box of the file, which players skip. `day.idx` gets one record: start, end, size, place of the index, hash over the fragment hashes, motion per second as bits, gaps **with their reason**. So a day's timeline is one read of about 40 KB.
- Everything can be rebuilt from the MP4 files. Not Postgres: recording must not depend on it, and it would be 13 million rows a day.

**Writing and power cuts**

- Segment starts are spread over time. Fragments are collected per stream and written together at 2 MiB or 8 s, whichever is first. Few, large writes keep disks quiet.
- Each storage has one journal. Once a second it gets the new index entries of all streams in one write.
- A file is flushed to the disk itself every 10 s. **A crash of the service loses at most 8 s, a power cut at most about 20 s** (open: question 3).
- At start the journal names the open segments. Their last fragments are checked against the hashes, the file is cut after the last good one, its index written. Recording starts at once in new segments; the repair runs beside it and is shown. A damaged fragment is skipped and shown in the timeline.

**Disks and retention**

- Each profile names its storage. Each disk has its own writer and queue. Full, slow and missing disks: `operations.md` 6.
- By time and by space, whole segments, oldest first, never a locked span. Deleting is spread out. To slower storage: copy a segment, check the hashes, switch, delete.
- When only parts of a segment are still wanted, the other parts are given back to the file system in place ("punching a hole", NTFS and ext4), and an MP4 `free` box covers them. The file stays playable, nothing is copied. Elsewhere the wanted fragments are copied. [U] Try it first.

## 5. Time

- **decided** (N20): servers work in UTC, the page shows the user's zone. The hour that comes twice when daylight saving ends is marked with its offset.
- The archive's time is the recording server's clock, one clock for all its cameras. The page warns when it is not synchronised.
- Distances between frames come from the stream's media time, not from arrival. The link between both is corrected slowly (at most 0.5 ms per second), by the frames that arrived fastest.
- A media time that jumps by more than 1 s, a reconnect or a pause starts the link anew. Time within a stream never runs backwards.
- The camera's own time is stored as a difference in each fragment. The page shows one above 2 s.
- The server's clock is set: up to 2 s are blended in slowly, more starts a marked segment. Set back, the same time exists twice: both are played in the order recorded, with the reason.
- With B-frames the file has decoding order, index and requests use the time of showing.
- A **gap** is what the recorder says is a gap, with a reason: `no_motion`, `stream_lost`, `server_stopped`, `disk_full`, `disabled`, `deleted`. A still scene with one frame a second is no gap.

## 6. Seeking and playing

**A click on 14:03:27.400**, key frames at 14:02:50 and 14:03:50, 25 frames a second, 4 Mbit/s:

1. The client sends `goto` with the time and a new request number. Older ones are dropped.
2. The server reads `day.idx`, then the segment's index: two reads, or none when cached. It walks back to the fragment that begins with a start point: 14:02:50.
3. It reads from there to the wanted frame in one run: 37.4 s, about 18.7 MB, 935 frames.
4. It sends the decoder set-up, then the frames, all before 27.400 marked "decode only". Up to 8 more follow, so marked too: with B-frames a decoder gives out a picture only after later ones.
5. The client decodes all and shows only the newest picture not after 27.400. If the decoder still holds it, the client flushes it. After a flush a decoder accepts only a key frame [D], so to play on it gets the GOP again from the client's memory.

| Time to the exact picture [U] | 1080p | 4K |
|---|---|---|
| Finding, reading, sending at 1 Gbit/s (at 100 Mbit/s: 1.7 s) | 0.35 s | 0.35 s |
| Decoding 935 frames at 400 or 100 a second | 2.3 s | 9 s |
| **The same with a key frame every 2 s** | **under 0.5 s** | **under 0.9 s** |

How the wait is kept bounded and visible:

- The key frame before the moment is shown first, in about 0.2 s, marked with its own time. The exact picture replaces it. After half a second the page says "decoding 400 of 935 pictures".
- A recording profile has a **longest key frame distance**. The driver sets it at the camera where it can, the server measures the real one, and above the limit the page warns: "Key frames are 60 s apart. Exact jumps can take 9 s. Set the GOP to 4 s or turn off dynamic GOP." (question 1)
- In a gap the answer is the reason and the nearest recorded moments before and after.

**Moving**

- **Dragging the timeline**: key frames only. Each is one read of a known range, about 0.2 MB. When the hand rests for 0.2 s, the exact picture is decoded.
- **Forward**: all frames up to 4 times, if the decoder keeps up. Faster: key frames only, at most 10 a second per camera.
- **Backward**: the client decodes a GOP forward, keeps its last 48 pictures and shows them in reverse, then decodes it again up to the 48 before those, while it fetches the GOP before. Where the decoder is too slow, only key frames are shown; the page says so and offers a slower speed.

What the key frame distance means, at 25 frames a second:

| Distance | Dragging, fast play | Backward at normal speed: decoded per second |
|---|---|---|
| 2 s | A picture every 2 s of recording | 38: smooth |
| 4 s | Every 4 s; at 8 times speed 2 pictures a second | 50: smooth, also in 4K |
| 10 s | Every 10 s: coarse | 88: smooth in 1080p, 4K at its limit |
| 60 s | One a minute | 410: too much, key frames only |

- **Step**: forward decodes one more frame. Back takes it from the 48 kept pictures, else the GOP is decoded again. Both work across files and gaps.
- **Several cameras**: the client's clock is the only clock. All go to T, the clock starts when all are ready or after 2 s. A late one catches up, also across servers and sites. Sound plays at normal speed only and leads the clock.
- Borders of segments, codecs and servers are not seen: the next decoder is set up beforehand.

## 7. How a browser plays it

- **WebCodecs**: exact pictures, any speed, reverse, low delay, runs in a worker, needs HTTPS [D]. Chrome, Edge, Safari 26, Firefox on desktop since 130; not Firefox on Android [D]. Not: MSE (no reverse, no sure single step), WebRTC (no exact seek), HLS (seconds of delay).
- The page asks the browser per codec and size first (`isConfigSupported`). H.265 depends on the computer in Chrome, Edge and Firefox; Safari has it [D]. AV1 is not promised everywhere [D].
- The server never encodes. When the browser cannot decode the recorded codec, **there is no playback in that browser**, and the page says why: "This browser cannot decode H.265 on this computer." It offers what helps: another browser or the system's H.265 support; the clip as a file for a player; for new recordings, H.264 at the camera or a second recorded stream. Live falls back to the small stream if that can be decoded. The page warns when such a codec is chosen for recording.
- MJPEG is decoded as pictures, AAC and Opus by WebCodecs, G.711 in our own script. Browsers without WebCodecs get `clip.mp4` in a `<video>` element: plain playback only.

## 8. The media connection

From Milestone's image server protocol we use ideas only. **Taken:** `goto` answers with a group from the key frame on and the times around it; time and key frame mark before every frame; the token renewed on the open connection; a state at least every 5 s, so silence means broken; a hint of the tile's size.

**Left:** raw TCP (a browser cannot open it); XML and answers without a total length; one connection per camera (ours has numbered tracks); only `next` and `previous` (a round trip each; `play` sends ahead); JPEG made by the server (N12); a picture of a lock as refusal (ours is an `ApiError`).

**Messages.** Requests and states are JSON, the same for live and archive:

```
{"do":"ticket","ticket":"..."}      first, and to renew
{"do":"open","track":1,"sensor":"...","stream":"auto","width":640}
{"do":"live","tracks":[1,2]}
{"do":"goto","req":7,"tracks":[1,2],"at":"2027-03-01T13:03:27.400Z"}
{"do":"play","req":8,"tracks":[1,2],"from":"...","direction":"forward","frames":"all"}
{"do":"more","bytes":4000000}        {"do":"stop","tracks":[2]}
{"do":"shown","track":1,"ms":310}      click to first picture
```

Answers: `config` (codec, decoder set-up, size), `position` (range sent, neighbours, gap with reason), `state` (recording, motion, delay, starting or reconnecting with step, who needs the stream), `error`, `end`. A frame is binary: a header of 32 bytes, big-endian, then the data:

- Bytes 0, 1: kind (video, sound, metadata, file); flags (start point, decode only, last known picture, gap before, loss before, last of the answer). 2: track. 4: request number.
- 8: time of showing, microseconds since 1970 in UTC. 16: duration. 20: number of its `config`. 24: length. 28: sequence number.
- The server sends as fast as `more` allows; speed is the client's matter. So a slow link or a paused tab never fills memory. Live has no `more`: a full queue skips to the next key frame.

**What it runs over**

- **decided** (section 1 of `AGENTS.md`): HTTP with JSON between services. **[P]** A WebSocket stays close: it starts as an HTTPS request on the same port, its requests are JSON, only frames are binary (base64 costs a third more).
- WebSocket is the base: for the relay, native clients and other services (they know the certificate's fingerprint), and a browser that trusts the server.
- **open** (asked in `docs\architecture.md`: direct way from the browser): a browser refuses a direct connection to a self-signed certificate. Only this justifies a second kind of connection, **WebTransport**, which accepts a certificate by its hash (ECDSA P-256, valid under 2 weeks [D]). It needs UDP and a new dependency; the messages stay the same.
- Chrome asks for permission when a page from a public address connects into the local network [D]. The page explains it first.
- Relay: the management server passes the bytes on unread; the page shows it and why (N11).

## 9. The API

**decided** (N15): every call is described where it is defined, and the MCP tools come from that. The calls are proposed.

| Call | What it does |
|---|---|
| `GET /api/media/session` | Opens the media connection (section 8): live and playback |
| `GET /api/media/timeline?sensor=&from=&to=&step=` | What was recorded, with motion, event and lock marks, gaps with reasons, "recorded, but not reachable". At most 2,000 entries |
| `GET /api/media/clip.mp4?sensor=&from=&to=` | A span as an ordinary MP4, copied, from the start point before; for players and MCP |
| `GET /api/media/picture.jpg?sensor=&at=` | One picture, decoded by the worker, limited per minute (question 5) |
| `POST /api/exports`, `GET`, `DELETE /api/exports/{id}` | An export as a job with steps and result: several cameras, sound, hashes, who and why |
| `GET /api/media/state` | Per stream: recording or why not, reach of the archive, disks |

- **decided** (N11): the recording server recognises a client without asking for each request. **[P]** By the signed, short-lived ticket of `access.md`. The recording server checks signature, time, server and the right per sensor and kind.
- A ticket never stands in an address, because addresses reach logs. The address for a `<video>` element or a download works once, for one minute.
- An export begins at the start point before the asked time; players are told to skip to it. G.711 becomes FLAC. A changed codec or size starts a second file. On the direct way a browser gets the file over the media connection (kind `file`).

## 10. Numbers for one server with 300 cameras

Assumed: large stream 4 Mbit/s at 25 frames, small stream 0.5 Mbit/s at 10 frames, no sound. From "To disk" on: the large one always recorded.

| What | Estimate [U] |
|---|---|
| Network in, nobody watching | All recorded always: 1.2 Gbit/s, with motion detection (also way A) 1.35: one 1 Gbit port is **not** enough. Way B, 20 percent motion: 0.4. Motion detection only: 0.15. Nothing needed: 600 ready sessions, under 1 Mbit/s |
| To disk | 150 MB/s, 13 TB a day, 389 TB in 30 days. A second recorded stream adds 12 percent |
| Writes | about 72 a second of 2 MiB, 30 flushes, 1 journal write per storage |
| Disk time | about 2.4 s of hard disk work per second: 6 disks with room. 30 days need 20 of 20 TB anyway |
| Memory for video | about 1 GB when always recording, 2.4 GB with 10 s pre-buffer everywhere (way A), join buffers included; limit 4 GB |
| Index | 4.1 MB per camera and day, 0.01 percent |
| Files | 300 open for writing; 43,200 new a day, 144 per folder |
| Processor | goal: under 1 core for receiving and writing with hashes; with motion within 1 percent of a core per camera (`layers.md` 1) |

`cargo xtask load` measures this table with 300 simulated cameras before recording is called done (N12).

**Statistics** (N9). Per stream: bit rate, frames a second, losses, reconnects, key frame distance, clock difference, last recorded moment, for whom it runs, and **click to first picture** (median, slowest 5 percent, split into camera, sending, decoding; the client reports it). Aim: under 0.4 s in the local network, [U] until measured on the Axis test camera. Per storage: free space, write rate and delay, queue, reach of the archive, days left. Per server: viewers, direct and relayed bytes, memory, repairs.

## 11. Failover and filling gaps, in outline

- **decided** (N13): the page assigns failover servers. **[P]** They write the same format to their own disks. `bh_archive_home` tells the client which server has which span, and it plays across.
- After an outage a job compares the gaps `stream_lost` and `server_stopped` with what failover servers have. The rest comes from the camera's SD card through the driver: few cameras at a time, shown.
- That is marked, its times corrected by the last known clock difference. Where both exist, the server's own recording is shown.

## 12. Questions for the owner

1. **Longest key frame distance.** A: we set 4 s when adding a camera and warn above 10 s. B: we leave the camera as it is and only warn. C: we force 1 s; fast, but more data. **Recommended: A.** All three play, but dragging, fast and backward play are only as fine as this distance.
2. **Recording profile of a new camera.** A: always, 30 days. B: on motion, 30 days. C: always for 24 hours, and motion for 30 days. **Recommended: C**, once motion detection exists; until then A. B keeps the large stream running (section 3).
3. **Loss at a power cut.** A: up to about 20 s, quiet disks. B: up to 5 s, clearly more disk load. **Recommended: A**, as a setting per storage.
4. **Which time counts?** A: the recording server's, with the camera's stored beside it. B: the camera's where it is synchronised. **Recommended: A.**
5. **May the server decode a single picture**, for the agent, MCP and previews? A: yes, small and limited. B: no, only clients decode. **Recommended: A.**

## 13. Order of building

Steps 1 to 6: one camera, one stream, record always, play from any moment.

| Step | Result | Test |
|---|---|---|
| 1 | Frames, start points, parameter sets, header (`bh-media`) | Sample streams: each codec, long GOP, B-frames, CRA, changed parameters |
| 2 | MP4 fragments and index over bytes (`bh-mp4`) | Read back equal; an independent player opens it |
| 3 | Writer, journal, repair, `day.idx` (`bh-archive`) | File cut at every byte of its tail |
| 4 | "What to send for time T": pure functions | `goto` every frame of every sample stream gives that frame |
| 5 | A simulated camera, then a real one by RTSP, record always | A day, a process kill, a cut connection |
| 6 | WebSocket, player in the page: goto, play, step | Time burned in: shown equals asked |
| 7 | Live: needs counted, ready, join buffer, last picture; ticket, relay | Each case of section 3; a slow viewer |
| 8 | Timeline, gaps, retention, several disks | A disk that fills, a disk taken away |
| 9 | Dragging, fast, backward, cameras in step | Key frames 2 to 60 s apart; two servers |
| 10 | 300 simulated cameras | The table of section 10 |
| 11 | Direct way, after the trial in `order.md` | Three browsers, three systems |
| 12 | Motion, events, pre-buffer, trimming in place | The seconds before are there, also with a 60 s GOP |
| 13 | Export with sound, `clip.mp4`, picture, MCP | Common players open it |
| 14 | AV1, live sound, slower storage, failover, SD card | Simulated |

End of the guide.
