# Recording: how video is received, stored, found and played

Each item has its standing: **decided** (N = point in `docs\agents\owner-notes.md`), **[P]** proposed, **open** (section 12). Facts: [D] from documentation, [U] not confirmed, measure first. Loads and sizes are estimates [U]. The wider picture: `docs\architecture.md`; frames from a device: `drivers.md`.

Words. A **key frame** can be decoded alone. A **GOP** is a key frame and all that needs it. A **fragment** is up to 2 seconds of one stream. A **segment** is one file of about 10 minutes. The **small stream** is the sub stream of N4.

## 1. The answer in short

- **decided** (N12): recording never decodes and never encodes. (N14): playback starts at any moment, in any codec, in both directions. (N11): the client asks the recording server directly, the management server relays only when that fails.
- **[P]** Files, no database: fragmented MP4 with the index of a segment at its end. One file a segment.
- **[P]** The client is the player. It holds the clock, decodes, and discards the pictures before the wanted one. The server finds, reads and sends.
- **[P]** The small stream is recorded beside the large one. It makes dragging, reverse, many tiles and browsers without H.265 work without any encoding.
- **[P]** One media protocol: JSON requests, binary frames, over what a browser has.

## 2. What we learned

| System | Taken | Left |
|---|---|---|
| Milestone [D] | 200 to 300 cameras as the sensible size (over 500 possible); pre-buffer in memory (its limit: 15 s); a second storage for old data | A repair at start during which nothing is recorded; one database per device that others must not touch. Its block and index files are not documented publicly [U] |
| Nx Witness [D] | Plain files in folders by stream and date; index can be rebuilt | About one file a minute; a rebuild that loads the disks heavily |
| Frigate [D] | MP4 without encoding, folders in UTC | 10 s files, so the pre-buffer is only as exact |
| Moonfire NVR [D] | Few disk seeks as the main aim; staggered file starts; MP4 built from an index | Frames without framing: useless when the database is lost. (GPL: ideas only, no code) |

| Container | Good | Bad for us |
|---|---|---|
| **Fragmented MP4** | Readable after a crash up to the last whole fragment; B-frames; export is a copy; browsers and players open it | New codec parameters need a new file header; G.711 inside MP4 is not played by browsers |
| Matroska | All codecs | Seek index at the end; less support in browsers and on Apple devices |
| MPEG-TS | Can be cut anywhere | No index; AV1, MJPEG poor [U] |
| Own format | Free choice | No other program opens it |

**OpenXClient** (MIT; `src\` and `web\` of that project). It never receives RTSP, Milestone's server does. So receiving, writing and indexing are new.

| File | Worth carrying over | Weakness to leave there |
|---|---|---|
| `src\h26x.rs`, `src\av1.rs` | Parameter sets, picture size, codec string, `avcC`/`hvcC`, key frame test, all with tests | Knows whole pictures with start codes only; nothing on B-frames or open GOPs |
| `src\archive.rs`: `Clock`, `plan`, `due`, `skip` | Small pure functions for seek, step and gaps, with tests: the model for our player | The clock is in the server, so cameras of two servers cannot be in step; whole GOPs in memory (up to 128 MiB); backwards shows key frames only; a gap is guessed from a time |
| `src\export.rs`, `src\soundtrack.rs` | Fragmented MP4 writer with `mfra`; G.711 to FLAC | `stamps` respaces uneven times: wrong for B-frames and a changing frame rate |
| `src\live.rs`: `Relay`, `Shared` | One upstream for many viewers, late joiner gets the pictures since the key frame, slow viewer skips to the next key frame | One 200 KB file |
| `web\js\archive.js` | Decoder handling (in a worker: `web\kit\components\live\worker.js`); a decoder keeps back the last pictures until it is flushed | Page and player in one file |

## 3. From the driver to the disk

```
driver -> hub of the stream (frames in memory, shared, never copied)
             +-> writer -> fragments -> disk
             +-> live sessions, relay, RTSP out
             +-> worker process: decodes once for all vision layers
```

- **[P]** A stream is fetched once. All readers share each frame by reference. Each has a bounded queue. A slow one skips to the next key frame. The writer comes first and is never slowed by a viewer.
- **[P]** A frame has: media time, arrival time, the camera's UTC time if known, the kind of start point, "loss before this", and the bytes as length-prefixed units. MP4 and the browser's decoder take that form as it is.
- **decided** (N18): a decoded stream is shared. **[P]** Only the worker decodes, fed from the same hub.
- **[P]** Kinds of start point: `clean` (H.264 IDR, H.265 IDR and BLA, AV1 key frame, every MJPEG picture); `open` (H.265 CRA: pictures shown just before it may need the GOP before, so a jump to one of them starts one GOP earlier); none. An H.264 I-frame that is not an IDR is no start point: later pictures may refer behind it.
- **[P]** A stream without any start point (gradual refresh) is asked for a key frame at each new segment. If none comes, the page says "this camera sends no key frames", and what setting to change.

**Pre-buffer** (seconds before motion or an event)

- **[P]** In memory, from the hub. It goes back to the key frame at or before the wanted second. Default 10 s, at most 30 s.
- **[P]** Limits: 64 MB a stream, 4 GB a server (a setting). A stream that needs more, for example with 60 s between key frames, is written to disk always and trimmed later (section 4).
- **[P]** "On motion" costs one small decode of the small stream (N12). A camera that reports motion itself costs nothing. The writer only looks at a flag.
- **[P]** After the seconds after an event the recording ends with the fragment, not with the GOP.

## 4. On the disk

- **[P]** `<storage>\<server>\<sensor>\<stream>\<UTC date>\<UTC time>.mp4` and one `day.idx` per folder.
- **[P]** A **fragment** ends after 2 s and before every start point. So every start point begins a fragment.
- **[P]** A **segment** ends at the first start point after 10 minutes or 1 GiB, and at once when the codec or the parameter sets really change (compared by content, many cameras repeat them). So a segment has one set, in its header, and index entries need no reference.
- **[P]** When no start point comes, the driver asks the camera for one. After 20 minutes or 2 GiB the segment ends anyway and the next is marked "continues the one before". Axis allows a dynamic GOP of up to 1023 frames [D]. At 1 frame a second that is 17 minutes.
- **[P]** Sound and metadata are streams with files of their own. An export joins them.

**Index**: one entry of 96 bytes per fragment.

| Field | Bytes |
|---|---|
| Start in UTC microseconds, duration | 8 + 4 |
| Offset, length, length up to the end of the first picture | 8 + 4 + 4 |
| Number of frames, profiles that want it | 2 + 2 |
| Flags: starts `clean` or `open`, loss, motion, event, filled from SD card, clock was set | 4 |
| Camera clock minus server clock in ms, motion level | 4 + 4 |
| SHA-256 of the fragment, spare | 32 + 20 |

- **[P]** Times and sizes of single frames are in the fragment's own header (`moof`).
- **[P]** The open segment's entries are in memory. At its close they become the last box of the file, which players skip. `day.idx` gets one record: start, end, size, place of the index, a hash over the fragment hashes, motion per second as bits, and gaps **with their reason**. So a day's timeline is one read of about 40 KB.
- **[P]** Everything can be rebuilt from the MP4 files. Not Postgres: recording must not depend on a database, and it would be 26 million rows a day.

**Writing and power cuts**

- **[P]** Segment starts are spread over time. Fragments are collected per stream and written together at 2 MiB or 8 s, whichever is first. Few, large writes keep disks quiet. Space is reserved in steps of 64 MiB.
- **[P]** Each storage has one journal. Once a second it gets the new index entries of all streams in one write.
- **[P]** A file is flushed to the disk itself every 10 s. **A crash of the service loses at most 8 s, a power cut at most about 20 s** (open: question 4).
- **[P]** At start the journal names the open segments. For each, the last fragments are checked against their hashes, the file is cut after the last good one, and its index is written. New recording starts at once in new segments, the repair runs beside it and is shown.
- **[P]** A damaged fragment is skipped and shown in the timeline.

**Disks and retention**

- **[P]** Each profile names its storage. Each disk has its own writer and queue. Full, slow and missing disks: `operations.md` 6.
- **[P]** By time and by space, whole segments, oldest first, never a locked span. Deleting is spread out, some files a second.
- **[P]** When only parts of a segment are still wanted, the other parts are given back to the file system in place ("punching a hole", NTFS and ext4), and an MP4 `free` box covers them. The file stays playable, offsets and hashes stay true, nothing is copied. Elsewhere the wanted fragments are copied. [U] Try it first.
- **[P]** Moving to slower storage: copy a segment, check the hashes, switch, delete.

## 5. Time

- **decided** (N20): servers work in UTC, the page shows the user's zone. At the end of daylight saving the hour 02:00 to 03:00 is shown twice, marked with its offset, for example +02:00 and +01:00.
- **[P]** The archive's time is the recording server's clock, one clock for all its cameras. The page warns when the server's clock is not synchronised.
- **[P]** Distances between frames come from the stream's media time, not from arrival, so network jitter does not reach the archive. The link between both is corrected slowly (at most 0.5 ms per second), guided by the frames that arrived fastest.
- **[P]** A media time that jumps by more than 1 s, or a reconnect, starts the link anew. Time within a stream never runs backwards.
- **[P]** The camera's own time is stored as a difference in each fragment. The page shows one above 2 s.
- **[P]** The server's clock is set: up to 2 s are blended in slowly. More starts a new segment with a mark. Set back, the same time exists twice. Both are kept and played in the order recorded, and the page says why.
- **[P]** With B-frames the file has decoding order, the index and all requests use the time of showing.
- **[P]** A **gap** is what the recorder says is a gap, with a reason: `no_motion`, `stream_lost`, `server_stopped`, `disk_full`, `disabled`, `deleted`. A still scene with one frame a second is no gap.

## 6. Seeking and playing

**A click on 14:03:27.400**, key frames at 14:02:50 and 14:03:50, 25 frames a second, 4 Mbit/s:

1. The client sends `goto` with the time and a new request number. Older numbers are dropped on both sides.
2. The server reads `day.idx`, then the segment's index: two reads, or none when cached. It walks back from the fragment holding 27.400 to the one that begins with a start point: 14:02:50.
3. It reads from there to the wanted frame in one run: 37.4 s, about 18.7 MB, 935 frames.
4. It sends the decoder set-up, then the frames. All before 27.400 carry "decode only". Up to 8 more follow, also "decode only", because a decoder gives out a picture only after some later ones when there are B-frames.
5. The client decodes all, discards all but the newest picture not after 27.400, and shows it. If the decoder still holds it, the client flushes the decoder. After a flush a decoder accepts only a key frame [D], so to play on it feeds the GOP again from its own memory.

| Time to the exact picture [U] | 1080p | 4K |
|---|---|---|
| Finding, reading, sending at 1 Gbit/s (at 100 Mbit/s: 1.7 s) | 0.35 s | 0.35 s |
| Decoding 935 frames at 400 or 100 a second | 2.3 s | 9 s |
| **The same with a key frame every 2 s** | **under 0.5 s** | **under 0.9 s** |

How the wait is kept bounded and visible:

- **[P]** The small stream shows the moment first, usually in under 0.3 s. The large picture replaces it when ready. Without one the key frame is shown, marked with its own time.
- **[P]** The page says "decoding 400 of 935 pictures" after half a second.
- **[P]** A recording profile has a **longest key frame distance**. The driver sets it at the camera where it can, the server measures the real one, and above the limit the page warns: "Key frames are 60 s apart. Exact jumps can take 9 s. Set the GOP to 4 s or turn off dynamic GOP." (question 2)
- **[P]** In a gap the answer is the reason and the nearest recorded moments, before and after, to choose from.

**Moving**

- **[P] Forward**, up to 4 times: all frames. Faster: start points only, at most 10 pictures a second per camera, picked from the index and read as single ranges. If they are too far apart, the small stream is used.
- **[P] Backward**: the client fetches one GOP, decodes it forward and shows its pictures in reverse, while it fetches the one before. It keeps at most 48 decoded pictures at a time. For a longer GOP the page takes the small stream, which has a key frame each second. Where neither is fast enough, it shows start points only and says so.
- **[P] Step**: forward decodes one more frame. Back takes it from the 48 kept pictures, else the GOP is decoded again. Both work across files and gaps.
- **[P] Dragging the timeline**: small stream, start points only. The exact picture comes on release.
- **[P] Several cameras**: the client's clock is the only clock. All go to T, the clock starts when all are ready or after 2 s. A late one catches up, also across servers and sites. At normal speed sound leads the clock, at others there is none.
- **[P]** Borders of segments, codecs, storages and servers are not seen: the client sets up the next decoder before the border.

## 7. How a browser plays it

| Way | Judgement |
|---|---|
| **WebCodecs** | **[P] Chosen.** Exact pictures, any speed, reverse, low delay, runs in a worker, needs HTTPS [D]. Chrome, Edge, Safari 26, Firefox on desktop since 130; not Firefox on Android [D] |
| MSE with MP4 | Fine at normal speed; no reverse, no sure single step |
| WebRTC | Low delay for live, but no exact seek or reverse |
| HLS | Seconds of delay |

- **[P]** The page asks the browser per codec and size first (`isConfigSupported`). H.265 is partly supported in Chrome, Edge and Firefox and depends on the computer; Safari has it [D]. AV1 is not promised by every browser [D].
- **[P]** The server never encodes. When the browser lacks the codec, the page plays the small stream, best set to H.264, and says: "This browser cannot decode H.265 on this computer. Showing the small stream."
- **[P]** MJPEG is decoded as pictures. AAC and Opus go to WebCodecs. G.711 is a table of 256 values, decoded in our own script.
- **[P]** Browsers without WebCodecs get `clip.mp4` in a `<video>` element, plain playback only.

## 8. The media connection

**What we learn from Milestone's image server protocol.** Its ideas, not the protocol itself.

| Taken | Why |
|---|---|
| `goto` answers with a group from the key frame on | The server never sends what cannot be decoded |
| The times before, of and after the group in each answer | Steps and gaps without a second question |
| Time and key frame mark before every frame | The client can discard and skip without parsing video |
| Token renewed on the open connection | No interruption |
| State messages at least every 5 s | Silence means a broken connection |
| A hint of the tile's size | The server picks the right stream |

| Left | Why |
|---|---|
| Raw TCP | A browser cannot open it |
| XML, answers in parts without a total length | JSON is our rule; a reader must know where an answer ends |
| One connection per camera | 16 tiles would be 16 sign-ins; one connection carries numbered tracks |
| Only `next` and `previous` | A round trip per group is slow over far links; `play` sends ahead |
| Milliseconds, one time, key mark that OpenXClient had to check itself | Microseconds, clear start point kinds, set by the recorder |
| JPEG made by the server; a picture of a lock as refusal | N12; a refusal is an `ApiError` (N1) |

**Messages [P].** Requests and states are JSON, the same for live and archive:

```
{"do":"ticket","ticket":"..."}                              first message, and to renew
{"do":"open","track":1,"sensor":"...","stream":"auto","width":640}
{"do":"live","tracks":[1,2]}
{"do":"goto","req":7,"tracks":[1,2],"at":"2027-03-01T13:03:27.400Z"}
{"do":"play","req":8,"tracks":[1,2],"from":"...","direction":"forward","frames":"all"}
{"do":"more","bytes":4000000}        {"do":"stop","tracks":[2]}
```

Answers: `config` (codec string, decoder set-up, size), `position` (range sent, neighbours, gap with reason), `state` (recording, motion, delay, reconnecting with step), `error`, `end`. A frame is binary, a header of 32 bytes, big-endian, then the bytes:

| Bytes | Field |
|---|---|
| 0, 1 | Kind (video, sound, metadata, file); flags: start point, decode only, gap before, loss before, last of the answer |
| 2 to 3, 4 to 7 | Track; request number |
| 8 to 15 | Time of showing, microseconds since 1970 in UTC |
| 16 to 19, 20 to 23 | Duration; number of the `config` it needs |
| 24 to 27, 28 to 31 | Length; sequence number |

- **[P]** Speed is the client's matter. The server sends as fast as `more` allows, so a slow link, a relay or a paused tab never fills memory. Live has no `more`: a full queue skips to the next key frame.

**What it runs over**

- **decided** (section 1 of `AGENTS.md`): HTTP with JSON between services. **[P]** A WebSocket keeps close to it: it starts as an HTTPS request on the same port, and its requests are JSON. Only frames are binary, because base64 costs a third more.
- **[P]** WebSocket is the base: for the relay, later native clients, other services (they know the certificate by its fingerprint) and a browser that trusts the server.
- **open** (asked in `docs\architecture.md`: direct way from the browser): a browser refuses a direct connection to a self-signed certificate. That is the one reason for a second kind of connection, **WebTransport**, which accepts a certificate by its hash. The certificate must be ECDSA P-256 and valid for less than 2 weeks [D]. It needs UDP and a new dependency. The messages stay the same, each track gets a stream of its own.
- [D] Chrome asks the user for permission when a page from a public address opens a connection into the local network. The page explains this first.
- **[P]** Relay: the management server passes the bytes on unread. The page shows "through the management server, because ..." (N11).

## 9. The API

**decided** (N15): every call is described where it is defined, and the MCP tools come from that. The calls are **[P]**.

| Call | What it does |
|---|---|
| `GET /api/media/session` | Opens the media connection (section 8): live and playback |
| `GET /api/media/timeline?sensor=&from=&to=&step=` | What was recorded, by stream and profile, with motion, event and lock marks, gaps with reasons, and "recorded, disk or server not reachable". At most 2,000 entries |
| `GET /api/media/clip.mp4?sensor=&from=&to=` | A span as an ordinary MP4, copied, from the start point before; for players, programs and MCP |
| `GET /api/media/picture.jpg?sensor=&at=` | One picture, decoded by the worker, limited per minute; for MCP and previews (question 6) |
| `POST /api/exports`, `GET`, `DELETE /api/exports/{id}` | An export as a job with steps and result: several cameras, sound, hashes, who and why |
| `GET /api/media/state` | Per stream: recording or why not, reach of the archive, disks |

- **decided** (N11): the recording server recognises a client without asking for each request. **[P]** With the signed, short-lived ticket of `access.md`. The recording server checks signature, time, server and the right per sensor and kind (live, playback, export).
- **[P]** A ticket never stands in an address, because addresses reach logs. The address for a `<video>` element or a download works once, for one minute.
- **[P]** An export begins at the start point before the asked time and tells players to skip to it. G.711 becomes FLAC. A changed codec or size starts a second file. On the direct way a browser gets the file over the media connection (kind `file`), since it refuses a plain download from a self-signed server.

## 10. Numbers for one server with 300 cameras

Assumed: large stream 4 Mbit/s at 25 frames, small stream 0.5 Mbit/s at 10 frames, both always recorded, no sound.

| What | Estimate [U] |
|---|---|
| Network in | 1.35 Gbit/s: one 1 Gbit port is **not** enough |
| To disk | 169 MB/s, 14.6 TB a day, 437 TB in 30 days |
| Writes | about 110 a second (72 large of 2 MiB, 38 small), 60 flushes, 1 journal write per storage |
| Disk time | about 3.7 s of hard disk work per second: 4 disks at the limit, 8 with room. 30 days need over 20 disks of 20 TB anyway: space decides, not speed |
| Memory for video | about 1 GB when always recording, 2.4 GB with 10 s pre-buffer everywhere, never above the 4 GB limit |
| Index | 8.3 MB per camera and day (two streams), 2.5 GB per server and day, under 0.02 percent |
| Files | 600 open for writing, one or two per playing camera; 86,400 new a day, 144 per folder |
| Processor | goal: under 1 core for receiving and writing with hashes; with motion within 1 percent of a core per camera (`layers.md` 1) |

**[P]** `cargo xtask load` prints this table measured, with 300 simulated cameras, before recording is called done (N12, N14).

**Statistics [P]** (N9). Per stream: bit rate, frames a second, losses, reconnects, key frame distance, clock difference, last recorded moment. Per storage: free space, write rate and delay, queue, reach of the archive, days left. Per server: viewers, direct and relayed bytes, pre-buffer memory, repairs.

## 11. Failover and filling gaps, in outline

- **decided** (N13): the page assigns failover servers. **[P]** They write the same format to their own disks. `bh_archive_home` tells the client which server has which span, and it plays across the border.
- **[P]** After an outage a job compares the gaps `stream_lost` and `server_stopped` with what failover servers have. The rest comes from the camera's SD card through the driver: few cameras at a time, with progress.
- **[P]** It is marked "from the SD card", its times corrected by the last known clock difference. Where both exist, the server's own recording is shown.

## 12. Questions for the owner

1. **Record the small stream too?** A: always, unless turned off; about 12 percent more disk. B: only on wish. C: never. **Recommended: A.**
2. **Longest key frame distance.** A: we set 4 s when adding a camera and warn above 10 s. B: we leave the camera as it is and only warn. C: we force 1 s; fast, but more data. **Recommended: A.** Everything plays in all three.
3. **Recording profile of a new camera.** A: always, 30 days. B: on motion, 30 days. C: always for 24 hours, and motion for 30 days. **Recommended: C**, once motion detection exists; until then A.
4. **Loss at a power cut.** A: up to about 20 s, quiet disks. B: up to 5 s, clearly more disk load. **Recommended: A**, as a setting per storage; with a protected disk controller B costs little.
5. **Which time counts?** A: the recording server's, with the camera's stored beside it. B: the camera's where it is synchronised. **Recommended: A.**
6. **May the server decode a single picture**, for the agent, MCP and previews? A: yes, small and limited. B: no, only clients decode. **Recommended: A.**

## 13. Order of building

Steps 1 to 6 are the thinnest slice: one camera, one stream, record always, play from any moment.

| Step | Result | Test |
|---|---|---|
| 1 | Frames, start points, parameter sets, 32 byte header (`bh-media`, from `h26x.rs` and `av1.rs`) | Sample streams: H.264, H.265, MJPEG; long GOP, B-frames, CRA, changed parameters |
| 2 | MP4 fragments and index, as functions over bytes (`bh-mp4`) | Written, read back equal; opened by an independent player |
| 3 | Writer, journal, repair, `day.idx` (`bh-archive`) | File cut at every byte of its tail: nothing but the tail is lost |
| 4 | "What to send for time T", forward, back, step, gap: pure functions | `goto` to every frame of every sample stream gives exactly that frame |
| 5 | A simulated camera, then one real one through the RTSP driver, record always | A day of recording, one process kill, one cut connection |
| 6 | WebSocket, player in the page: goto, play, step | Pictures with their time burned in: shown equals asked |
| 7 | Live from the hub, many viewers, slow viewer; ticket and relay | Delay measured; a slow viewer does not disturb the writer |
| 8 | Timeline, gaps with reasons, retention, several disks, full disk | A small disk that fills; a disk taken away |
| 9 | Small stream recorded, dragging, fast, reverse, several cameras in step | Two servers, four cameras, times compared |
| 10 | 300 simulated cameras | The table of section 10, measured |
| 11 | Direct way from the browser, after the trial in `order.md` | Three browsers, three systems |
| 12 | Motion and event recording, pre-buffer, trimming in place | The asked seconds before are there, also with a 60 s GOP |
| 13 | Export with sound, `clip.mp4`, single picture, MCP tools | Opens in common players; hashes are right |
| 14 | AV1, live sound, slower storage, failover, SD card | A simulated case each |

End of the guide.
