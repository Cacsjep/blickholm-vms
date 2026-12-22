# Recording: how video is received, stored, found and played

Standing: **decided** (N = the owner's notes, see `docs\architecture.md`), **[P]** proposed: every item without another mark. Facts: [D] documented, [U] not confirmed; loads, sizes and times are [U]. The wider picture: `docs\architecture.md`; frames from a device: `drivers.md`.

Words. A **key frame** can be decoded alone. A **GOP** is a key frame and all that needs it. A **fragment** is up to 2 seconds of one stream. A **segment** is one file of about 10 minutes. The **small stream** is the sub stream (N4).

## 1. The answer in short

- **decided** (N12): recording never decodes and never encodes. (N14): playback starts at any moment, in any codec, in both directions. (N11): the client asks the recording server directly, the management server relays only when that fails.
- The client is the player: it holds the clock, decodes, and discards what comes before the wanted picture.
- **decided** (N29): rules start recording; nothing else does. What a rule's "record" carries: `model.md` 3. How rules run: `layers.md` 3.
- **decided** (N27): only the stream chosen for recording is recorded. The small one beside it is an option per camera, off unless a person turns it on.
- **decided** (N28): our own profile in the camera has a key frame every second. The page warns above 4 s.

## 2. What we learned

- **Milestone** [D]: pre-buffer in memory, a second storage for old data. Not: a repair at start that stops recording.
- **Nx Witness**, **Frigate** [D]: plain files by stream and date, a rebuildable index. Not: short files. **Moonfire NVR** [D] (GPL: ideas only): few disk seeks.

**Container**: fragmented MP4. Readable after a crash, export is a copy, players open it. Price: new codec parameters need a new file. Not: Matroska, MPEG-TS (no index while it is written), our own (no other program opens it).

**OpenXClient** (MIT). It has no RTSP input.

- `src\h26x.rs`, `src\av1.rs`: parameter sets, size, codec string, `avcC`/`hvcC`, key frame test. Lacks B-frames, open GOPs, units without start codes.
- `src\archive.rs` (`Clock`, `plan`): pure functions for seek, step and gaps, the model for our player.
- `src\export.rs`, `src\soundtrack.rs`: MP4 writer (wrong for B-frames), G.711 to FLAC.
- `src\live.rs`: one upstream, many viewers. `web\js\archive.js`, `web\kit\components\live\worker.js`: decoder handling.

## 3. From the driver to the disk

Driver, then the **hub** of the stream (frames in memory), then its readers: the writer, live viewers and relay, RTSP out, and the worker that decodes for the vision layers.

- A stream is fetched once. Readers share each frame by reference, each with a bounded queue. A slow one skips to the next key frame. The writer comes first and is never slowed by a viewer.
- A frame has: media time, arrival time, the kind of start point, "loss before this", and the bytes as length-prefixed units. MP4 and browsers take that form.
- **decided** (N18): a decoded stream is shared. **[P]** Only the worker decodes, fed from the same hub; single pictures come from it too (`layers.md` 1).
- Kinds of start point: `clean` (H.264 IDR, H.265 IDR and BLA, AV1 key frame, every MJPEG picture); `open` (H.265 CRA: a jump to a picture shown just before it starts one GOP earlier); none. An H.264 I-frame that is no IDR is no start point.
- A stream without any start point (gradual refresh) is asked for a key frame at each new segment. If none comes, the page says so, and what setting to change.

**Pre-buffer** (seconds before motion or an event)

- In memory, from the hub. It goes back to the key frame at or before the wanted second. A rule says how many: 10 s at first, at most 30 s.
- Limits: 64 MB a stream, 4 GB a server (a setting). A stream that needs more, as with 60 s between key frames, is written to disk always and trimmed later (section 4).
- "On motion" costs one small decode of the small stream (N12). A camera that reports motion itself costs nothing.

**Only while needed, and at once** (**decided**: N27; the way there: **[P]**)

- The hub keeps a list per stream of who needs it: a rule, a viewer, a layer, a settings page. The page shows it: "running, for: rule 'Motion everywhere' (seconds before), 2 viewers".
- With nobody on the list, the camera session stays **ready**: signed in, set up, kept alive, not playing. The first need sends "play" and "key frame now".
- After the last need a stream runs on for 15 s, then the driver pauses it. How a driver does all this: `drivers.md` 3.
- A setting per stream, "always keep running", is for cameras that must start instantly or handle pausing badly. The page suggests it, with the reason; the server never turns it on by itself, because it costs bandwidth.
- **Join buffer**: the hub holds each running stream from its last key frame on. A viewer gets that at once. Cost at one key frame a second: up to 0.5 MB for a large stream, 0.06 MB for a small one; for 300 cameras under 0.2 GB. Above 100 frames decoding takes too long: the hub asks for a new key frame instead, at most every 2 s.
- **Last known picture**: the hub keeps the last key frame of the smallest stream that ran, still encoded, after the stream stops (about 30 MB for 300 cameras); after a restart it comes from the archive. The page shows it dimmed with its age, never as live, and not when over 24 h old.

Cases, with the time from click to first picture:

- **A rule "record always"**: the large stream runs. Join buffer sent in 10 ms, up to 25 frames decoded: under 0.1 s, 4K under 0.3 s.
- **The shipped rule, on motion**: the small stream runs for motion detection, the large one into memory (below). Both start as above.
- **Not needed by anyone**: no rule, no layer, no viewer. Nothing runs, sessions are ready. Play 50 ms, key frame 50 to 200 ms, send and decode 50 ms: 0.2 to 0.4 s. A camera that ignores the request: until its next key frame, at most 1 s with our profile.
- **Many viewers**: each stream runs once, tiles take the small one.

The page keeps its media connection open, so a click waits for no sign-in. A camera that does not hold ready sessions (`cold` in `drivers.md`) needs connection, sign-in and set-up at each start, 0.5 to 1.5 s.

**On motion: where do the seconds before come from?** The shipped rule reaches every camera, so this decides what a system costs. A stream that does not run has no past.

- **A. The large stream runs into memory**, its need is the rule. Full picture from the first second. Price: 4 Mbit/s and 6 MB memory per camera all the time. Only the disk is spared, not the network: N27 saves nothing here for a camera nobody watches.
- **B. From the small stream**, which runs for motion anyway: 0.7 MB. The large one is ready and starts at motion. Price: the seconds before, and up to 0.5 s after the start, are small pictures; the small stream is recorded for those seconds.
- **C. The camera's own event starts it.** Nothing runs. Price: no seconds before, and trust in the camera's detection.

**[P] Recommended: A** for the shipped rule: the first second often matters most, and all large systems work so. B is one choice in the rule ("save bandwidth"), for slow links and many cameras; the wizard names it when the cameras need more than the server's network port gives. C is for cameras whose own detection is used. A rule without seconds before needs only ready streams.

## 4. On the disk

- `<storage>\<server>\<sensor>\<stream>\<UTC date>\<UTC time>.mp4` and one `day.idx` per folder.
- A stream is written once, however many rules want it. The index says for each fragment the days a rule named (the longest) or "those of the storage", and the storage it goes to later, if any. So a rule can be deleted without losing what it recorded. Not: a file per rule.
- A **fragment** ends after 2 s and before every start point. So every start point begins a fragment, and with our profile a fragment is 1 s.
- A **segment** ends at the first start point after 10 minutes or 1 GiB, and at once when the codec or the parameter sets really change (compared by content).
- When no start point comes, the driver asks the camera for one. After 20 minutes or 2 GiB the segment ends anyway and the next is marked "continues the one before".
- Sound and metadata have files of their own.

**Index**: one entry of 96 bytes per fragment: start (UTC, microseconds), duration, offset, length, length of the first picture, number of frames, days to keep, later storage, flags (starts `clean` or `open`, loss, motion, event, from the failover server, from the SD card, clock was set), motion level, SHA-256. Single frames are in the fragment's own header.

- The open segment's entries are in memory. At its close they become the last box of the file, which players skip. `day.idx` gets one record: start, end, size, place of the index, hash over the fragment hashes, motion per second as bits, gaps **with their reason**. So a day's timeline is one read of about 40 KB.
- Everything can be rebuilt from the MP4 files. Not Postgres: recording must not depend on it, and it would be 26 million rows a day.

**Writing and power cuts**

- Segment starts are spread over time. Fragments are collected per stream and written together at 2 MiB or 8 s, whichever is first.
- Each storage has one journal. Once a second it gets the new index entries of all streams in one write.
- A file is flushed to the disk itself every 10 s. A crash of the service loses at most 8 s, a power cut about 20 s. **decided** (N29): anything under 30 s is fine.
- At start the journal names the open segments. Their last fragments are checked against the hashes, the file is cut after the last good one, its index written. Recording starts at once in new segments; the repair runs beside it and is shown. A damaged fragment is skipped and shown in the timeline.

**Disks and retention**

- A camera records to its storage, unless a rule names another. When two rules that run together name different ones, the stream goes to the one with fewer days first, and what the other wants moves on when those are over. Each disk has its own writer and queue. Full, slow and missing disks: `operations.md` 6.
- By time and by space, whole segments, oldest first, never a locked span. Deleting is spread out. To slower storage: copy a segment, check the hashes, switch, delete.
- A fragment goes when its days are over. When only parts of a segment are still wanted, the other parts are given back to the file system in place ("punching a hole", NTFS and ext4), and an MP4 `free` box covers them. The file stays playable. Elsewhere the wanted fragments are copied. [U] Try it first.

## 5. Time

- **decided** (N20): servers work in UTC, the page shows the user's zone. The hour that comes twice when daylight saving ends is marked with its offset.
- The archive's time is the recording server's clock, one clock for all its cameras. The page warns when it is not synchronised.
- Distances between frames come from the stream's media time, not from arrival. The link between both is corrected slowly (at most 0.5 ms per second), by the frames that arrived fastest.
- A media time that jumps by more than 1 s, a reconnect or a pause starts the link anew. Time within a stream never runs backwards.
- **decided** (N29): the server's clock counts. The camera's own clock time is not stored.
- The server's clock is set: up to 2 s are blended in slowly, more starts a marked segment. Set back, the same time exists twice: both are played in the order recorded, with the reason.
- With B-frames the file has decoding order, index and requests use the time of showing.
- A **gap** is what the recorder says is a gap, with a reason: `no_motion`, `stream_lost`, `server_stopped`, `disk_full`, `disabled`, `deleted`. A still scene with one frame a second is no gap.

## 6. Seeking and playing

**A click on 14:03:27.400**, a key frame each second, 25 frames a second, 4 Mbit/s:

1. The client sends `goto` with the time and a new request number. Older ones are dropped.
2. The server reads `day.idx`, then the segment's index: two reads, or none when cached. It walks back to the fragment that begins with a start point: 14:03:27.000.
3. It reads from there past the wanted frame in one run: about 0.4 MB.
4. It sends the decoder set-up, then the frames, all before 27.400 marked "decode only". Up to 8 more follow, so marked too: with B-frames a decoder gives out a picture only after later ones.
5. The client decodes all and shows only the newest picture not after 27.400. If the decoder holds it back, the client flushes it; to play on, it then feeds the GOP again from its memory [D].

The distance decides everything. At 25 frames a second, 1 Gbit/s, decoding 400 (1080p) or 100 (4K) frames a second [U]:

| Distance | Exact picture, at worst: 1080p, 4K | Dragging, fast play | Backward at normal speed: decoded per second |
|---|---|---|---|
| **1 s** (ours) | 0.15 s, 0.4 s | A picture each second of recording; 8 a second at 8 times speed | 25: smooth, also in 4K |
| 4 s (warning above) | 0.4 s, 1.2 s | Every 4 s; 2 a second at 8 times speed | 50: smooth, also in 4K |
| 10 s | 0.8 s, 2.7 s | Every 10 s: coarse | 88: smooth in 1080p, 4K at its limit |
| 60 s | 4.5 s, 16 s | One a minute | 410: too much, key frames only |

All of them play (N14); a long distance is slower, never refused. How the wait is kept bounded and visible:

- When the exact picture takes longer than 0.2 s, the key frame before it is shown first, marked with its own time. After half a second the page says "decoding 400 of 935 pictures".
- The server measures the real distance of each stream. Above 4 s the page warns: "Key frames are 60 s apart. Exact jumps can take 16 s. Set 1 s, or turn off the dynamic distance in the camera."
- In a gap the answer is the reason and the nearest recorded moments before and after.

**Moving**

- **Dragging the timeline**: key frames only. Each is one read of a known range, about 0.2 MB. When the hand rests for 0.2 s, the exact picture is decoded.
- **Forward**: all frames up to 4 times, if the decoder keeps up. Faster: key frames only, at most 10 a second per camera.
- **Backward**: the client decodes a GOP forward, keeps its last 48 pictures and shows them in reverse, then decodes it again up to the 48 before those, while it fetches the GOP before. Where the decoder is too slow, only key frames are shown; the page says so and offers a slower speed.
- **Step**: forward decodes one more frame. Back takes it from the 48 kept pictures, else the GOP is decoded again. Both work across files and gaps.
- **Several cameras**: the client's clock is the only clock. All go to T, the clock starts when all are ready or after 2 s. A late one catches up, also across servers and sites. Sound plays at normal speed only and leads the clock.
- Borders of segments and codecs are not seen: the next decoder is set up beforehand.

## 7. How a browser plays it

- **WebCodecs**: exact pictures, any speed, reverse, low delay, runs in a worker, needs HTTPS [D]. Chrome, Edge, Safari 26, Firefox on desktop since 130; not Firefox on Android [D]. Not: MSE (no reverse), WebRTC (no exact seek), HLS (seconds of delay).
- The page asks the browser per codec and size first (`isConfigSupported`). H.265 depends on the computer in Chrome, Edge and Firefox; Safari has it [D]. AV1 is not promised everywhere [D].
- The server never encodes. When the browser cannot decode the recorded codec, **there is no playback in that browser**, and the page says why: "This browser cannot decode H.265 on this computer." It offers what helps: another browser or the system's H.265 support; the clip as a file; for new recordings, H.264 at the camera or a second recorded stream. Live falls back to the small stream if that can be decoded. The page warns when such a codec is chosen for recording.
- MJPEG (also masked pictures, `layers.md` 1) is decoded as pictures, AAC and Opus by WebCodecs, G.711 in our own script. Browsers without WebCodecs get `clip.mp4` in a `<video>` element.

## 8. The media connection

From Milestone's image server protocol we use ideas only. **Taken:** `goto` answers with a group from the key frame on and the times around it; time and key frame mark before every frame; the token renewed on the open connection; a state at least every 5 s, so silence means broken; a hint of the tile's size.

**Left:** raw TCP; XML; one connection per camera (ours has numbered tracks); only `next` and `previous` (`play` sends ahead); a picture of a lock as refusal (ours is an `ApiError`).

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

- **decided** (N28): the direct way from a browser is **WebTransport**, on one UDP port per recording server with the same number as its HTTPS port. Where it is blocked, video goes through the management server over TCP, and the page says which way and why.
- It accepts a self-signed certificate by its hash (ECDSA P-256, valid under 2 weeks [D]). So the recording server has a second certificate for browsers only, made and changed each week by itself; the page gets the hashes of this and the next one with the ways (`access.md` 5). Not: one for both, since other servers remember the first (`AGENTS.md` 8).
- The way through the management server is a **WebSocket** on its HTTPS port; the recording server opens the other half from below (`model.md` 6), and the bytes pass unread. Native clients and other services use the WebSocket directly, as they know the certificate's fingerprint. Messages and frames are the same on both.
- Chrome asks first when a page from a public address connects into the local network [D]; the page explains it.
- WebTransport needs a QUIC crate: a change of its own (`AGENTS.md` 5.4), after the trial (`order.md`, step 2). RTSP out is off by default, with a login of its own.

## 9. The API

**decided** (N15): every call is described where it is defined, and the MCP tools come from that. The calls are proposed.

| At the recording server, with a ticket | What it does | Action (`ways.md`) |
|---|---|---|
| `GET /api/media/session` | Opens the media connection (section 8): live and playback | |
| `GET /api/media/timeline` | What was recorded, with motion, event and lock marks, which rule, gaps with reasons, "recorded, but not reachable". At most 2,000 entries | `archive.timeline` |
| `GET /api/media/clip.mp4` | A span as an ordinary MP4, copied, from the start point before; for players | `archive.clip` |
| `GET /api/media/picture.jpg` | One picture with its own time, without a second decode (`layers.md` 1) | `archive.picture` |
| `GET /api/media/state` | Per stream: recording or why not, reach of the archive, disks | `stream.state` |

An export is the action `export.start`: a job at the management server with several cameras, sound, hashes, who and why; the recording servers do their parts.

- **decided** (N11): the recording server recognises a client without asking for each request. **[P]** By the signed, short-lived ticket of `access.md`. The recording server checks signature, time, server and the right per sensor and kind.
- A ticket never stands in an address, because addresses reach logs. The address for a `<video>` element or a download works once, for one minute.
- An export begins at the start point before the asked time; players are told to skip to it. G.711 becomes FLAC. A changed codec or size starts a second file. On the direct way a browser gets the file over the media connection (kind `file`).

## 10. Numbers for one server with 300 cameras

Assumed: large stream 4 Mbit/s at 25 frames, small stream 0.5 Mbit/s at 10 frames, a key frame each second, no sound. From "To disk" on: "record always".

| What | Estimate [U] |
|---|---|
| Network in, nobody watching | The shipped rule, way A: 1.35 Gbit/s, so one 1 Gbit port is **not** enough. Way B at 20 percent motion: 0.4. "Record always" without motion detection: 1.2. Motion detection only: 0.15. Nothing needed: 600 ready sessions, under 0.2 Mbit/s |
| To disk | 150 MB/s, 13 TB a day, 389 TB in 30 days; on motion only its share, at 20 percent 78 TB. The small stream too: 12 percent more |
| Writes | about 72 a second of 2 MiB, 30 flushes, 1 journal write per storage |
| Disk time | about 2.4 s of hard disk work per second: 6 disks with room. 30 days need 20 of 20 TB anyway |
| Memory for video | about 1 GB when always recording, 2 GB with 10 s pre-buffer everywhere (way A), join buffers included; limit 4 GB |
| Index | 8.3 MB per camera and day, 0.02 percent |
| Files | 300 open for writing; 43,200 new a day, 144 per folder |
| Processor | goal: under 1 core for receiving and writing with hashes; with motion within 1 percent of a core per camera (`layers.md` 1) |

`cargo xtask load` measures this table with 300 simulated cameras before recording is called done (N12).

**Statistics** (N9). Per stream: bit rate, frames a second, losses, reconnects, key frame distance, last recorded moment, for whom it runs, and **click to first picture** (median, slowest 5 percent, split into camera, sending, decoding; the client reports it). Aim: under 0.4 s in the local network [U]. Per storage: free space, write rate and delay, queue, reach of the archive, days left. Per server: viewers, direct and relayed bytes, memory, repairs.

## 11. Failover, backfill and gaps

- **decided** (N13): the page assigns failover servers. **[P]** They write the same format to their own disks and follow the same rules. `bh_archive_home` tells the client which server has which span, and it plays across.
- **decided** (N29): the returning server pulls what the failover server recorded into its own archive; then the copy there is freed. When and how it is shown: `operations.md` 7.
- Merging: it asks for the list of segments with their hashes and takes them one by one, newest first. A pulled segment stays a file of its own beside the others, marked "from the failover server". `day.idx` gets its record only when the file is whole and its hashes are right, so a break costs one segment. What is past its days is not pulled.
- Where both recorded, the server's own fragments win.
- **Playback during it**: a span belongs to the failover server until its record is in `day.idx`. Then `bh_archive_home` changes for that span, and after 10 minutes the copy is deleted, so nobody playing it notices.
- What is still missing afterwards (`stream_lost`, `server_stopped`) comes from the camera's memory card, few cameras at a time. The driver reads the camera's clock at that moment and shifts the times by the difference; the spans are marked.

## 12. Order of building

Steps 1 to 6: one camera, one stream, a rule "record always", play from any moment.

| Step | Result | Test |
|---|---|---|
| 1 | Frames, start points, parameter sets, header (`bh-media`) | Sample streams: each codec, long GOP, B-frames, CRA, changed parameters |
| 2 | MP4 fragments and index over bytes (`bh-mp4`) | Read back equal; an independent player opens it |
| 3 | Writer, journal, repair, `day.idx` (`bh-archive`) | File cut at every byte of its tail |
| 4 | "What to send for time T": pure functions | `goto` every frame of every sample stream gives that frame |
| 5 | A simulated camera, then a real one by RTSP, by the rule "record always" (`bh-rules`) | A day, a process kill, a cut connection |
| 6 | WebSocket through the management server, player in the page: goto, play, step | Time burned in: shown equals asked |
| 7 | Live: needs counted, ready, join buffer, last picture; ticket, relay | Each case of section 3; a slow viewer |
| 8 | Timeline, gaps, retention, several disks | A disk that fills, a disk taken away |
| 9 | Dragging, fast, backward, cameras in step | Key frames 1 to 60 s apart; two servers |
| 10 | 300 simulated cameras | The table of section 10 |
| 11 | Direct way (WebTransport) | Three browsers, three systems |
| 12 | The shipped motion rule, pre-buffer, trimming in place | The seconds before are there, also with a 60 s GOP |
| 13 | Export with sound, `clip.mp4`, picture, MCP | Common players open it |
| 14 | AV1, live sound, slower storage | Simulated |
| 15 | Failover with backfill, then the SD card | Playback while it runs; either side killed in the middle; empty disks; both recorded |

End of the guide.
