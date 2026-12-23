# Recording: how video is received, stored, found and played

Standing: **decided** (N = the owner's notes, see `docs\architecture.md`), **built** (in the crate named, it is so today), **[P]** proposed: every item without another mark. Facts: [D] documented, [M] measured, [U] not confirmed; loads, sizes and times are [U]. The wider picture: `docs\architecture.md`; frames from a device: `drivers.md`.

Words. A **key frame** can be decoded alone. A **GOP** is a key frame and all that needs it. A **fragment** is up to 2 seconds of one stream. A **segment** is one file of about 10 minutes. The **small stream** is the sub stream (N4).

## 1. The answer in short

- **decided** (N12): recording never decodes and never encodes. (N14): playback starts at any moment, in any codec, in both directions. (N11): the client asks the recording server directly, the management server relays only when that fails.
- The client is the player: it holds the clock, decodes, and discards what comes before the wanted picture.
- **decided** (N29): rules start recording; nothing else does. What a rule's "record" carries: `model.md` 3. How rules run: `layers.md` 3.
- **decided** (N27): only the stream chosen for recording is recorded. The small one beside it is an option per camera; today a rule that records the small stream does it.
- **decided** (N28): our own profile in the camera has a key frame every second. The page warns above 4 s.

## 2. The container

Fragmented MP4: readable after a crash, export is a copy, players open it. Price: new codec parameters need a new file. Not: Matroska, MPEG-TS (no index while it is written), our own (no other program opens it).

## 3. From the driver to the disk

**built**: `bh-pipeline` (hub, needs, rules, motion, writer threads), `bh-media` (frames), `bh-recording` (drivers, configuration).

Driver, then the **hub** of the stream (frames in memory), then its readers: the writer, the viewers and the worker that decodes; later RTSP out.

- A stream is fetched once. Readers share each frame by reference, each with a bounded queue. A viewer that is 160 frames behind skips to the next key frame. The writer is never slowed by a viewer; when more than 512 MB wait for one storage, frames are left out and marked as lost.
- A frame has: media time, arrival time, the kind of start point, "loss before this", and the bytes as length-prefixed units.
- Kinds of start point: `clean` (H.264 IDR, H.265 IDR and BLA, AV1 key frame, every MJPEG picture); `open` (H.265 CRA: a jump to a picture shown just before it starts one GOP earlier); none. An H.264 I-frame that is no IDR is no start point.
- **decided** (N18): a decoded stream is shared. Today only for motion.

**Only while needed, and at once** (**decided**: N27; the way: **built**)

- The needs of a stream are counted: recording, the seconds before of a rule, motion, viewers, "always keep running". The page shows them.
- With nobody on the list, the session stays **ready**: signed in, set up, not playing. The first need sends "play" and asks for a key frame. After the last need a stream runs on for 15 s, then it is paused.
- A stream without any use (no rule, not chosen for live or analysis) has no session until somebody asks for it: phase `idle`.
- **Join buffer**: the hub holds each running stream from its last key frame on, up to 100 frames; a viewer gets that at once. With more, the camera is asked for a new key frame, at most every 2 s.
- **Last known picture**: the last key frame that ran stays in memory after the stream stops. The page shows it dimmed with its age, never as live. Left out: taking it from the archive after a restart.
- Lost connections are tried again as `drivers.md` 4 says. A stream that ran for 60 s begins the count anew.
- A camera that does not hold ready sessions is started `cold` (`drivers.md` 3).

Time from click to first picture: [M] in `docs\architecture.md` 4 for the camera's part. The page reports the whole time with `shown`; today it only reaches the log. Expected with join buffer: under 0.1 s, 4K under 0.3 s.

**Pre-buffer** (seconds before motion), **built**: in memory, from the hub, back to the key frame at or before the wanted second. A rule says how many: 10 s at first, at most 30. Limits: 64 MB a stream, 4 GB a server. Where that is not enough, fewer seconds are kept; the pipeline knows it (`before_is_short`), the page does not say it yet. Left out: writing such a stream to disk always and trimming it.

**Motion**, **built**. The worker finds it in the pictures (`layers.md` 1). While it cannot, the sizes of the frames decide; the state says which of the two, and why (`detected_by`, `detected_why`).

- **Settings** per camera, 1 to 100, 50 at first (`Device.settings`, `model.md` 3). **Sensitivity**: how small a change counts. **Threshold**: the value from which it is motion. The page shows both live (N3).
- **Pictures** (`bh-motion`): 5 a second, 64 x 36 cells of mean brightness, each compared with the picture before. Value 0 to 100, logarithmic: 1 % of the cells is 49, a quarter 100. Motion lasts 2 s after the last picture that showed it. Light switched on counts too.
- **Frame sizes** (`activity.rs`): the mean size per second against the usual of this stream; 100 at six times the usual. The threshold set is ignored: it is 100 less the sensitivity, at least 5. Motion ends after 2 s under 70 percent of it. It learns for 3 s, is blind at a fixed bit rate and cannot say where.
- Both use the analysis stream, which runs only while a motion rule reaches the camera or a person looks at the value.
- Later: the camera's own motion event, which no rule uses yet. The camera of the first trial offers none [M].

**Where the seconds before come from.** The shipped rule reaches every camera, so this decides what a system costs.

- **A. The large stream runs into memory**, **built**, the shipped rule. Full picture from the first second. Price: 4 Mbit/s and 6 MB memory per camera all the time.
- **B. From the small stream** ("save bandwidth" in a rule): the large one is ready and starts at motion. **Built in part**: it starts at motion, but the seconds before are **not recorded** yet.
- **C. The camera's own event starts it.** Not built. No seconds before.

## 4. On the disk

**built**: `bh-mp4` (the file over bytes), `bh-archive` (writer, index, repair, keeping, reader).

- `<storage>\<server>\<sensor>\<stream>\<UTC date>\<UTC time>.mp4` and one `day.idx` per folder.
- A stream is written once, however many rules want it. Each fragment says the days a rule named (the longest) or "those of the storage". So a rule can be deleted without losing what it recorded. When rules name different storages, that of the rule that keeps the longest is taken.
- **Codecs**: H.264 and H.265. MJPEG and AV1 are neither unpacked (`bh-rtp`) nor recorded yet: such a stream is `unusable`.
- **Sound and metadata**, **built**: streams of a kind of their own (`model.md` 3). A rule's flags decide (`bh_model::rule::beside`). Each has its own session, opened after the video and given up first when the camera's sessions are full: a notice, the video goes on. They lie in files of their own beside the video, folders `<stream id>.sound` and `<stream id>.metadata` in its storage, and live and die with the video of the same time. Sample entries: `ulaw`, `alaw`, `mp4a`, `Opus`; `metx` with the ONVIF namespace (ONVIF Export File Format). Empty metadata documents are counted, not stored. Export: section 12.
- A **fragment** ends after 2 s, 8 MB or 4,096 frames, and before every start point. So every start point begins a fragment.
- A **segment** ends at the first start point after 10 minutes or 1 GiB; the first one of a stream after 5 to 10, so that ends are spread. It ends at once when the codec or its parameters change, when the clock was set, and at a pause of 10 minutes. Without a start point it ends after 20 minutes or 2 GiB, and the next is marked "continues".

**The file**: `ftyp`, `moov`, then a box of ours with start and marks; per fragment a box of ours with its index entry, then `moof` and `mdat`; at the end the index with all entries, the reason of the end and a hash. Players skip our boxes (type `uuid`).

**Index entry**, 96 bytes: start and duration (microseconds), offset, length, end of the first picture, first time shown after, number of frames, days, flags (starts `clean` or `open`, loss, motion, event), motion level, the gap before it with its reason, room for later, SHA-256.

**`day.idx`**: records of 48 bytes for segments, gaps **with their reason** and spans of motion; so the timeline of a day is one small read. It is rebuilt from the MP4 files when missing or wrong. Not Postgres: recording must not depend on it. In memory about 100 bytes per segment.

**Writing and power cuts**

- Fragments are collected per stream and written at 2 MiB or 8 s, flushed to the disk itself every 10 s. A crash of the service loses at most 8 s, a power cut about 20 s. **decided** (N29): under 30 s is fine.
- There is **no journal**: since each entry stands before its fragment, an open file explains itself. At start the repair walks the entries, checks the hashes of the last 60 s, cuts after the last good fragment and writes the index. Recording starts at once in new segments beside it. A damaged fragment becomes a `free` box and a gap `damaged`.

**Disks and retention**

- Each storage has one writer thread. Whole segments go, oldest first: by days, by the limit of the storage, and by its free reserve. Checked each minute, at most 50 files a round. A segment somebody plays stays until it is closed.
- **Left out**: locks (the call knows them, nothing sets them), giving back parts of a segment ("punching a hole" [U]), moving to slower storage, marks for failover and memory card. Full, slow and missing disks: `operations.md` 6.

## 5. Time

- **decided** (N20): servers work in UTC, the page shows the user's zone. The hour that comes twice when daylight saving ends is marked with its offset.
- **decided** (N29): the recording server's clock counts, one for all its cameras. The camera's own clock time is not stored.
- **built** (`bh-archive`, `clock.rs`): distances between frames come from the stream's media time. The link to the server's clock is corrected by at most 0.5 ms per second, by the frames that arrived fastest. A media time that jumps by more than 1 s, a reconnect or a pause starts the link anew. Time within a stream never runs backwards.
- The server's clock is set: up to 2 s are blended in slowly, more starts a marked segment. Set back, the same time exists twice.
- With B-frames the file has decoding order, index and requests use the time of showing.
- A **gap** is what the recorder says is a gap, with a reason: `no_motion`, `stream_lost`, `server_stopped`, `disk_full`, `disk_failed`, `disabled`, `deleted`, `damaged`. A still scene with one frame a second is no gap.

## 6. Seeking and playing

**built**: `bh-session` (what to send), `web\app\js\viewing\` (the player). The client is the player and its clock the only clock.

**A click on 14:03:27.400**: the client sends `goto` with a new request number; older ones are dropped. The server finds the start point at or before it (14:03:27.000) and sends from there past the wanted frame, all before it marked "decode only", and those after it that the decoder needs with B-frames. The client shows the newest picture not after 27.400. If the decoder holds it back, the client flushes it.

The distance decides everything. At 25 frames a second, 1 Gbit/s, decoding 400 (1080p) or 100 (4K) frames a second [U]:

| Distance | Exact picture, at worst: 1080p, 4K | Dragging, fast play | Backward at normal speed: decoded per second |
|---|---|---|---|
| **1 s** (ours) | 0.15 s, 0.4 s | A picture each second of recording; 8 a second at 8 times speed | 25: smooth, also in 4K |
| 4 s (warning above) | 0.4 s, 1.2 s | Every 4 s; 2 a second at 8 times speed | 50: smooth, also in 4K |
| 10 s | 0.8 s, 2.7 s | Every 10 s: coarse | 88: smooth in 1080p, 4K at its limit |
| 60 s | 4.5 s, 16 s | One a minute | 410: too much, key frames only |

All of them play (N14); a long distance is slower, never refused. How the wait is kept bounded and visible:

- When the exact picture takes longer than 0.2 s, the key frame before it is shown first, marked with its own time.
- The server measures the real distance of each stream. Above 4 s the page warns: "Key frames are 60 s apart. Exact jumps can take 16 s. Set 1 s, or turn off the dynamic distance in the camera."
- In a gap the answer is the reason and the nearest recorded moments before and after.

**Moving**

- **Dragging the timeline**: key frames only, one every 0.1 to 0.4 s. When the hand rests for 0.2 s, the exact picture is decoded.
- **Speeds** 0.25 to 32. Forward: all frames up to 4 times, faster only key frames. Backward: all frames at normal speed, faster only key frames. A decoder that stays more than 1 s behind for 2 s gets key frames only.
- **Backward**: the server sends whole GOPs, the newest first, each in decoding order. The client decodes one forward, keeps its last 48 pictures, shows them in reverse, and decodes again for those before.
- **Step**: forward decodes one more frame. Back takes it from the kept pictures, else the GOP is decoded again. Both work across files and gaps.
- **Several cameras**: all go to T, the clock starts when all are ready or after 2 s. A late one catches up. Where no camera has recordings, the clock jumps on.
- The newest 10 s may still be in memory and not yet playable. When the wanted stream has nothing at a time, another stream of the camera is played.

## 7. How a browser plays it

- **WebCodecs**: exact pictures, any speed, reverse, low delay, runs in a worker, needs HTTPS [D]. Chrome, Edge, Safari 26, Firefox on desktop since 130; not Firefox on Android [D]. Not: MSE (no reverse), WebRTC (no exact seek), HLS (seconds of delay).
- The page asks the browser per codec and size first (`isConfigSupported`). H.265 depends on the computer in Chrome, Edge and Firefox; Safari has it [D]. AV1 is not promised everywhere [D].
- The server never encodes. When the browser cannot decode the recorded codec, **there is no playback in that browser**, and the page says why: "This browser cannot decode H.265 on this computer." It offers what helps: another browser or the system's H.265 support; the clip as a file; for new recordings, H.264 at the camera or a second recorded stream. Live falls back to the small stream if that can be decoded. The page warns when such a codec is chosen for recording.
- G.711 in our own script, AAC and Opus by WebCodecs. Browsers without WebCodecs get `clip.mp4` in a `<video>` element (not built).

## 8. The media connection

**built**: `bh-session` at the recording server, `bh-management` (`media.rs`) for the way through, `bh-ws` (RFC 6455, our own), `bh-media` (the header).

**The way today: a WebSocket through the management server, for everybody.** The page opens `/api/media/session?server=<id>` there, one per recording server. The management server checks the right to see, opens a WebSocket to `/api/media/session` of the recording server (known by its fingerprint), says `hello` and passes the bytes unread. Every 30 s it looks again whether sign-in, right and server still hold. What is to change: `access.md` 5.

**Requests** are JSON, the same for live and archive. `tracks` is a list, a track is a number the client chose (at most 256):

```
{"do":"hello","user":{"id":"...","name":"..."}}     first, within 10 s, from the management server
{"do":"open","track":1,"sensor":"...","stream":"auto","width":640}
{"do":"live","req":6,"tracks":[1,2]}
{"do":"goto","req":7,"tracks":[1,2],"at":"2027-03-01T13:03:27.400Z","frames":"all"}
{"do":"play","req":8,"tracks":[1,2],"from":"...","direction":"forward","frames":"key"}
{"do":"parts","tracks":[1],"sound":true,"metadata":false,"from":"..."}
{"do":"motion","tracks":[1],"on":true}
{"do":"more","track":1,"bytes":4000000}
{"do":"stop","tracks":[2]}
{"do":"shown","track":1,"ms":310}                   click to first picture
```

- `stream`: `auto`, `live`, `live_small`, `analysis`, `recording`. `auto` takes the small one when it is as wide as `width`, else the large one. `direction`: `forward`, `backward`. A newer request on a track ends the older one.
- **Credit**: `play` sends nothing before `more` allows bytes (the data of all kinds counts), at most 64 MB ahead; without `track` it is for every playing one. Speed is the client's matter. Live and `goto` need none; live skips to the next key frame when the queue is full, and leaves out what is over 3 s late.
- `parts`: sound and metadata both off after `open`; each message sets both from then on, and the video goes on. `from`: the time the page shows now; a part switched on while playing begins there.

- `motion`: off after `open`. While on, pictures are compared even without a motion rule, and `say: motion` comes about 5 times a second, always of the camera now; a slow line drops it before video.

| Request | Brings beside the video |
|---|---|
| `live` | Both, while a rule records them. On a slow line, or over 3 s late, they are dropped before video |
| `play` forward, all frames | Both, each before the first picture shown later; none is dropped |
| `goto`, all frames | Metadata, from 1 s before |
| Backward, or key frames only | Nothing |

**Answers**:

```
{"say":"config","track":1,"config":3,"kind":"video","codec":"avc1.640028","description":"<base64>","width":1920,"height":1080}
{"say":"config","track":1,"config":4,"kind":"sound","codec":"mp4a.40.2","description":"<base64>","sample_rate":16000,"channels":1}
{"say":"parts","track":1,"parts":[{"kind":"sound","codec":"aac","sample_rate":16000,"channels":1}]}
{"say":"position","track":1,"req":7,"from":"...","to":"...","before":null,"after":"...","gap":{"reason":"no_motion","from":"...","to":"..."},"frames":25}
{"say":"state","track":1,"stream":"...","phase":"running","step":null,"error":null,"again_in":null,"recording":true,
 "needed_by":[{"kind":"viewers","count":2}],"motion":{"on":true,"value":62,"threshold":50,"detected_by":"pictures","detected_why":null},
 "sound":{"on":true,"phase":"running","error":null,"dropped":0},"metadata":{...}}
{"say":"motion","track":1,"time":"...","on":true,"value":62,"cells":"<base64>"}
{"say":"error","track":1,"req":7,"error":{}}        {"say":"end","track":1,"req":8}
```

- `config`: one for each kind. `description` is the decoder set-up (`avcC`, `hvcC`, AudioSpecificConfig) or null. `codec` can also be `opus`, `alaw`, `ulaw`, or `onvif_metadata` without rate and size.
- `parts`: what there is live, or recorded at any time, with the model's codec names, null when unknown; said with the first answer and when it changes.
- `position` counts video only. With 0 frames: nothing is recorded there; `gap` says why, `before` and `after` where there is something. `gap` is null without one.
- `state` comes when it changes (looked at each 0.5 s) and at least every 4 s; 15 s of silence means broken. `phase`: `idle` (no session, nobody needs it), `preparing`, `ready`, `starting`, `running`, `waiting` (tries again in `again_in` s), `unusable` (waiting does not heal it, such as a codec we cannot take). `needed_by`: `recording` and `seconds_before` with their rule, `motion`, `viewers`, `always`. `sound` and `metadata` have the same fields; their `phase` is null when there is none live, `dropped` counts since `open`.
- `detected_by`: `pictures`, `frame_sizes`, null while not signed in. `cells`: 288 bytes, 64 x 36 row by row, lowest bit first; null without pictures. `time`: when it was said.
- An `error` with a `kind` is about that part alone.
- An error that ends the connection is said first; then it closes with 4000 and the code as the reason.

**A frame** is binary: 32 bytes, big-endian, then the data: a picture, a packet of sound or one XML document.

| Byte | What |
|---|---|
| 0 | kind: 1 video, 2 sound, 3 metadata, 4 file |
| 1 | flags: 1 start point, 2 decode only, 4 last known picture or document, 8 gap before, 16 loss before, 32 last of the answer |
| 2, 4 | track (2 bytes), request number (4) |
| 8, 16 | time of showing, microseconds since 1970 in UTC (8); duration in microseconds (4), for live sound the distance to the packet before, for live metadata 0 |
| 20, 24, 28 | number of its `config`, length, sequence number (4 each), counted for each kind, for sound and metadata anew with each request; a hole: dropped |

**The direct way**, not built: `access.md`.

## 9. The API

**built** at the recording server (`bh-session`), for its management server only. People and programs reach them as actions:

| Call | What it does | Action (`ways.md`) |
|---|---|---|
| `GET /api/media/session` | Opens the media connection (section 8) | |
| `GET /api/media/timeline` | `sensor`, `from`, `to`: spans recorded and gaps with reasons, motion, the nearest before and after. At most 2,000 spans, small holes are closed | `archive.timeline` |
| `GET /api/media/state` | `sensor`: motion; per stream phase, transport and why not the wanted one, frames, bytes, lost, recording; recorded from and the storages, read from the disk at most every 30 s per camera | `stream.state` |
| `POST /api/devices/search` (`bh-cameras`) | `seconds`, 1 to 15: the cameras that answer in its network; one search at a time | |

**Not built**, **[P]**: `clip.mp4` (`archive.clip`), `picture.jpg` (`archive.picture`), `export.start` as a job; lock and event marks in the timeline; tickets and one-time addresses (`access.md` 5).

## 10. Numbers for one server with 300 cameras

Assumed: large stream 4 Mbit/s at 25 frames, small stream 0.5 Mbit/s at 10 frames, a key frame each second, no sound. From "To disk" on: "record always".

| What | Estimate [U] |
|---|---|
| Network in, nobody watching | The shipped rule, way A: 1.35 Gbit/s, so one 1 Gbit port is **not** enough. Way B at 20 percent motion: 0.4. "Record always" without motion detection: 1.2. Motion detection only: 0.15. Nothing needed: 600 ready sessions, under 0.2 Mbit/s |
| To disk | 150 MB/s, 13 TB a day, 389 TB in 30 days; on motion only its share, at 20 percent 78 TB. The small stream too: 12 percent more |
| Writes | about 72 a second of 2 MiB, 30 flushes |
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

**built**: frames, MP4, writer with repair and `day.idx`, reader; live and playback in the page through the management server; timeline, gaps, retention; dragging, fast, backward, several cameras; the motion rule with its seconds before.

| Still open | Test |
|---|---|
| Locks, a disk that fills or is taken away | On both systems |
| 300 simulated cameras | The table of section 10 |
| Tickets, direct way (WebTransport) | Three browsers, three systems |
| Seconds before from the small stream; trimming in place | The seconds are there, also with a 60 s GOP |
| Export with sound, `clip.mp4`, picture, MCP | Common players open it |
| Sound and metadata in the page (the server sends them); AV1, slower storage | Simulated |
| Failover with backfill, then the SD card | Playback while it runs; either side killed in the middle; empty disks; both recorded |

End of the guide.
