# Layers, events, rules, connectors

Marks: **decided** (by the owner, with the note: N1 to N28 are the owner's notes, see `docs\architecture.md`; C is the concept, `docs\agents\v1.md`), **[P]** proposed, **open** (a question of `docs\architecture.md`). "Not:" names the rejected alternative. [U] is not measured.

How packets come in and are written is in `docs\architecture\recording.md`. This file begins where a packet is decoded.

## 1. Vision layers

(The word is **open**: "vision layer" or "image layer", N18.)

- **decided** (C): vision layers are part of the core, not plug-ins. A layer is anything that happens to the picture: it changes regions or makes metadata.
- **decided** (N5): layers lie in an order and use what those below produced: privacy mask, motion, object detection, tracker. The object detector brings no motion detector of its own.
- **decided** (C): a layer is internal or external (the camera delivers it), and the rest of the system sees no difference.
- **[P]** Built in the order motion, camera health, privacy mask, objects, tracker. Not: objects first.
- **[P]** A layer is a function with state: `step(frames, below, settings) -> output`. The output has `regions` (coordinates 0 to 1), `objects` (class, score, box, track), `events` and `gauges` (name, value, threshold, would it trigger). `below` holds the output of the lower layers. Not: layers that call each other.

**Streams**

- **decided** (N18): each layer says which streams it works on, as a part of its settings. Defaults: the smallest stream for analysis, every shown stream for a mask.
- **decided** (N4): analysis uses the sub stream where there is one.
- **decided** (N18, C): a stream is fetched once and decoded once, and the result is shared by every layer and every other user in the server.
- **[P]** Each layer states what it needs of a stream (motion: grey, 5 pictures a second; objects: colour, 640 wide). Per stream the decoder makes the largest need once and hands out smaller copies. A stream nobody needs is not decoded, and not even pulled from the camera (N27). Not: decoding per layer.
- **[P]** All streams of a sensor are decoded in the same worker, so sharing never crosses a process.
- **[P]** A mask is drawn once, in coordinates 0 to 1, and used for all its streams. When two streams show a different section (4:3 beside 16:9), the page says so and lets the mask be set per stream. Not: a mask that covers the wrong place unseen.
- **[P]** Without a sub stream only the key frames of the main stream are decoded, and the page says so. Not: decoding 4K all day.
- **[P]** A layer that uses the output of a lower layer on another stream gets it by coordinates and time, the nearest output not older than one second.

**Settings with a live effect**

- **decided** (N3): while a detector is set up, the live value stands beside the threshold, with "would trigger" or not, before saving.
- **[P]** The worker runs a second copy of that one layer with the unsaved settings on the same frames and sends its `gauges` 5 times a second. It ends with the dialog or after 10 minutes. Not: saving in order to try.

**Load**

- **decided** (N12): 200 to 300 cameras per recording server, measured against Milestone with plain motion detection. Motion does not decode every frame when key frames or a lower rate are enough. The cost per camera is a statistic, and a test with hundreds of simulated cameras exists before the feature is called done.
- **[P]** Budget for recording plus motion: 1 percent of a core and 20 MB (without the frames kept in memory, `recording.md` 10) per camera [U], printed by `cargo xtask load` with N simulated cameras from the first step of the pipeline on. Not: a number only at the end.
- **[P]** Under too much load the analysis lowers its rate and says so. Recording never pays for it.
- **[P]** Decoding runs in processes of its own, started again when they die. Not: where a crash ends the recording.
- **open**: the privacy mask and the recorded file.
- **[P]** Tracks are files beside the segments, with one summary row each in Postgres. Not: every box, 130 million rows a day.

**The decoder: FFmpeg in depth**

- **decided** (N28): FFmpeg is linked as libraries in a worker program of our own; the `ffmpeg` binary is never started per camera. Hardware decoding wherever the machine offers it, software as the fallback. A stream is decoded once and shared, analysis runs on the small stream, only the frames a layer needs, no copies, and all of it measured. Licence and patents are checked before the first sale.
- **[P]** `bh-decode` is the only crate that knows FFmpeg, and the only one with `unsafe` for it. Its bindings are made once and kept in the repository, and the libraries are loaded when the worker starts. So `cargo check` needs no FFmpeg on the computer. Not: bindings made at each build.
- **[P]** The libraries are our own small build: the decoders of our codecs, scaling, hardware support; no network, no file formats, no GPL parts. Both installers bring them, with source and licence. Not: those of the distribution, which often hold GPL parts and differ per version.
- **[P]** Hardware by platform: D3D11 on Windows for all makers, VAAPI on Linux for Intel and AMD, NVDEC for NVIDIA on both [U]. At its start the worker tries each with a short test picture. A stream that fails there, or is one more than the card takes, goes on in software, and the page says so with the reason (N1, N2).
- **[P]** Hardware is not always cheaper for a small stream, because the picture must come back to the processor. The trial of `order.md`, step 2, measures both, and the server chooses by those numbers. A setting per server overrides it.
- **[P]** Only the needed frames: key frames alone where one picture a second is enough (camera health; our profile has one each second), else first those that no other frame refers to are left out. The packet is dropped before it is decoded, never the picture afterwards.
- **[P]** No copies: motion reads the brightness plane where the decoder left it. On a card the picture is made small there, and only the small one comes back. Layers get a reference, and pictures come from a pool with an upper end.
- **[P]** A few workers per server with many streams each, not one per camera. One that dies takes only its streams along, for the second it needs to start again. A stream that kills the worker twice is set aside with an error that names it. A worker has no network and no access to the archive.
- **[P]** Measured per stream and shown: time per picture, hardware or software, pictures decoded and skipped.

**Audio**

- **decided** (C): audio layers share the pipeline; audio analytics is a kind of layer of its own. **[P]** It has the same `step`, with samples instead of frames. Designed before it is built.

## 2. Events

- **decided** (C): one event layer with one schema. Connectors bring no data model and no page of their own.
- **[P]** The schema is ours, mapped from and to ONVIF Profile M. Not: Profile M itself, a camera standard without machines, users and faults of the system.

```
{"id":"...","server":"...","seq":48213,"time":"2027-03-01T08:15:02.120Z",
 "type":"motion","phase":"start","key":"...","source":{"kind":"layer","id":"..."},
 "sensor":"...","level":"info","values":{"area":"0.12"},"cause":null}
```

- **[P]** `source.kind` is `device`, `part`, `layer`, `connector`, `system` or `user`. `phase` is `start`, `end` or `once`; start and end share `key`. `cause` is an `ApiError` (N1); the page makes the sentence in its language (N6). Time is UTC (N20).
- **[P]** The kinds of event are declared like actions (`ways.md`): name, sentence, values, level. Rules, search and MCP read that list. Not: event names scattered in the code.
- **[P]** A recording server writes events to an outbox file, sends them in batches (500, or each second) and deletes what is confirmed. (`server`, `seq`) is unique, so twice is harmless. Not: no outbox.
- **[P]** The outbox keeps 7 days or 1 GB. Then the oldest `info` events go, and one event says how many. Not: unlimited.
- **[P]** Clients get one stream of events, filtered by their rights, and go on from the last number after a break. Not: asking again and again.
- **[P]** `bh_event` has a partition per day, and old days are dropped whole. A search always has a span. Not: a search engine for 3 million rows a day.
- **decided** (N10): events are data of the product with a table of their own, not a third log.

## 3. Rules

- **decided** (N11): a site keeps its rules while the management server cannot be reached.
- **[P]** A rule has `when` (kinds of event, sources), `if` (schedule, state, values) and `then` (actions). Example: an object is detected in a zone, then send an MQTT message and mark the recording.
- **[P]** `then` names actions of the catalogue (`ways.md`), with the rights of the person who saved the rule. Not: a second list of what the system can do.
- **[P]** A source is a thing or a selection: this camera, this folder, this model at this site (N16). New cameras in the folder are covered at once.
- **[P]** A rule runs at the lowest server that has all its events and actions: recording server, child, parent. The page shows where. Not: all in the middle.
- **[P]** A chain of rules ends after 5 steps, with an event that names them.
- **[P]** When the person who saved a rule loses a right it needs, the rule stops and says so. Not: a right that lives on in a rule.

## 4. Connectors

- **decided** (C): MQTT in and out, OPC UA in and out, TCP and HTTP events in and out, ONVIF events and metadata in.
- **[P]** Built in the order ONVIF events, MQTT, HTTP, then TCP and OPC UA.
- **[P]** A connector runs on a chosen server, often at the site of the machine. Not: only in the middle.
- **[P]** A mapping turns messages into events; its page shows the last messages and what became of them (N3 in spirit). Sending is an action of a rule, with a time limit and a queue that has an upper end.
- **[P]** What comes from another system is text to show, never something to run, also for the agent.

End of the guide.
