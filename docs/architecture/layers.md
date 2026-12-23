# Layers, events, rules, connectors

Marks: **decided** (by the owner, with the note: N1 to N29 are the owner's notes, see `docs\architecture.md`; C is the concept, `docs\agents\v1.md`), **[P]** proposed. "Not:" names the rejected alternative. [U] is not measured.

How packets come in and are written is in `docs\architecture\recording.md`. This file begins where a packet is decoded.

## 1. Vision layers

**decided** (N29): the word is "vision layer", everywhere.

- **decided** (C): vision layers are part of the core, not plug-ins. A layer is anything that happens to the picture: it changes regions or makes metadata.
- **decided** (N5): layers lie in an order and use what those below produced: privacy mask, motion, object detection, tracker. The object detector brings no motion detector of its own.
- **decided** (C): a layer is internal or external (the camera delivers it), and the rest of the system sees no difference.
- **[P]** Built in the order motion, camera health, privacy mask, objects, tracker. Not: objects first.
- **[P]** A layer is a function with state: `step(frames, below, settings) -> output`. The output has `regions` (coordinates 0 to 1), `objects` (class, score, box, track), `events` and `gauges` (name, value, threshold, would it trigger). `below` holds the output of the lower layers. Not: layers that call each other.

**Built**: motion, in one worker with one thread (`bh-worker`, started by the recording server through `bh-worker-link`; the detector is `bh-motion`). It decodes in software while something waits for motion, and compares 5 pictures a second. The FFmpeg libraries come from the folder in `BH_FFMPEG_DIR`, else from `ffmpeg` beside the program; both installers bring the worker and that folder with our own build (`tools\ffmpeg`). Only on Linux, and only without that folder, those of the system are taken. Without them: `recording.md` 3. Unlike proposed below, a main stream without a sub stream is decoded whole, and only the code, not the system, keeps the worker from network and archive.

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
- **[P]** A vision layer with its standard settings runs on every camera where something waits for it: a rule, a higher layer, a person who sets it up. Nobody has to switch motion detection on for 300 cameras, and nothing is decoded where no rule asks. A person can switch a layer off for a camera; then the rule's view says which cameras it cannot see.
- **[P]** Tracks are files beside the segments, with one summary row each in Postgres. Not: every box, 130 million rows a day.

**The decoder: FFmpeg in depth**

- **decided** (N28): FFmpeg is linked as libraries in a worker program of our own; the `ffmpeg` binary is never started per camera. Hardware decoding wherever the machine offers it, software as the fallback. A stream is decoded once and shared, analysis runs on the small stream, only the frames a layer needs, no copies, and all of it measured. Licence and patents are checked before the first sale.
- **[P]** `bh-decode` is the only crate that knows FFmpeg, and the only one with `unsafe` for it. Its bindings are made once and kept in the repository, and the libraries are loaded when the worker starts. So `cargo check` needs no FFmpeg on the computer. Not: bindings made at each build.
- **[P]** The libraries are our own small build: the decoders of our codecs, scaling, writing JPEG, hardware support; no network, no file formats, no GPL parts. Both installers bring them, with source and licence. Not: those of the distribution, which often hold GPL parts and differ per version.
- **[P]** Hardware by platform: D3D11 on Windows for all makers, VAAPI on Linux for Intel and AMD, NVDEC for NVIDIA on both [U]. At its start the worker tries each with a short test picture. A stream that fails there, or is one more than the card takes, goes on in software, and the page says so with the reason (N1, N2).
- **[P]** Hardware is not always cheaper for a small stream, because the picture must come back to the processor. The trial of `order.md`, step 2, measures both, and the server chooses by those numbers. A setting per server overrides it.
- **[P]** Only the needed frames: key frames alone where one picture a second is enough (camera health; our profile has one each second), else first those that no other frame refers to are left out. The packet is dropped before it is decoded, never the picture afterwards.
- **[P]** No copies: motion reads the brightness plane where the decoder left it. On a card the picture is made small there, and only the small one comes back. Layers get a reference, and pictures come from a pool with an upper end.
- **[P]** A few workers per server with many streams each, not one per camera. One that dies takes only its streams along, for the second it needs to start again. A stream that kills the worker twice is set aside with an error that names it. A worker has no network and no access to the archive.
- **[P]** Measured per stream and shown: time per picture, hardware or software, pictures decoded and skipped.

**Single pictures**

- **decided** (N29): the server may decode single pictures, and nothing is decoded twice. A picture comes from the frames a vision layer decodes anyway; only where nothing decodes, one key frame is decoded on request.
- **[P]** For "now": the worker gives the newest frame it has of the wanted camera, at most one second old. When a larger one is asked for than the layers use, or nothing decodes: the last key frame of the stream that runs, else the stream is started for one. For a moment in the past: the key frame at or before it. The picture always carries its own time.
- **[P]** The last picture made of a camera is kept for one second, so ten askers cost one. At most 5 pictures a second per server beyond those the layers decode; more wait or are refused with that reason.

**The privacy mask**

- **decided** (N29): the camera masks where it can. Where it cannot, the mask is applied when the video is shown and analysed. There is a right "see without mask", and without it no unmasked stream leaves the server.
- **[P]** Masked by the camera: everybody sees and records the same, nothing else is needed. The page recommends it and sets it through the driver.
- **[P]** Not masked by the camera: the file holds everything. The mask lies on the decoded frame before any other layer sees it. Who has the right gets the stream. Who has not gets **masked pictures** instead: the frames the worker decodes anyway, masked, as JPEG over the same media connection, live up to 5 a second in the small size. For the archive the key frames are decoded and masked on request, one a second. The page says "masked pictures, because this camera cannot mask by itself". Export needs the right.
- **[P]** Not: a mask drawn by the page over the full stream, which anybody can take off; not encoding the video again for each camera (N12). The price is plain: people without the right see such a camera at a low rate. The number of cameras watched that way has a limit per server.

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

- **decided** (N29): **rules decide what happens with a camera.** Recording is something a rule starts; there is no other switch for it. The system comes with the rule "when motion is detected on any camera, record that camera", which a person can change.
- **decided** (N11): a site keeps its rules while the management server cannot be reached.

**What a rule is** **[P]**

| Part | First version | Later |
|---|---|---|
| for | any camera, or chosen ones, a folder, a site, a server, a model (N16); and "but not" with the same choice | other things: inputs, servers, connectors |
| **while** (a state that lasts) | always; motion | an input is on, an object is in a zone, a camera is lost |
| **when** (a moment) | none | an event of any kind, with a condition on its values |
| if | none | a schedule, the state of an input, day or night |
| then | **record**, with the fields of `model.md` 3 | actions of the catalogue (`ways.md`): switch an output, go to a preset, send a message, mark, export |

- **[P]** Recording hangs on **while**, never on a start and a stop event. The server compares what should be recorded now with what is, once a second and at each change. A lost end event, a restart or a changed rule then heals by itself. Not: "start recording" and "stop recording", where a missed stop records for weeks.
- **[P]** Rules only add. When two rules record the same stream, it is written once and kept as long as the longer one says. There is no rule that forbids; "but not" is the exception. Not: an order of rules nobody can follow.
- **Built**: the evaluation is one plain function in `bh-model` (`rule::wanted`): rules and motion in; wanted recordings out, each with the rules that want it. No I/O, no language to write conditions in, tested in milliseconds.
- **[P]** That answer is what the page shows: "records now, because of 'Motion everywhere'", or why not. The page of a rule shows how many cameras it reaches, and which it cannot serve and why.
- **[P]** Changing or removing a rule first shows which cameras would no longer be recorded (`try`, `ways.md`).

**Where it runs** **[P]**

- Recording is always decided at the recording server that has the camera. It holds the rules, folders, models and schedules that reach its cameras in its configuration file, so it goes on when it is cut off, also after a restart. A failover server holds the same and decides the same.
- Any other rule runs at the lowest server that has all its events and actions: recording server, child, parent. The page shows where. Not: all in the middle.
- A new camera, or a camera put into a folder, is covered at the next configuration, within a second or two.

**The rest** **[P]**

- The rights a rule needs are checked when a person saves it. It does not stop when that person leaves or loses a right: recording must not end with an employee. The page lists the rules whose author no longer has the right, for an administrator to look at.
- A chain of rules ends after 5 steps, with an event that names them.
- The shipped rule is an ordinary one. It can be changed, switched off and deleted; an update never brings it back.

## 4. Connectors

- **decided** (C): MQTT in and out, OPC UA in and out, TCP and HTTP events in and out, ONVIF events and metadata in.
- **[P]** Built in the order ONVIF events, MQTT, HTTP, then TCP and OPC UA.
- **[P]** A connector runs on a chosen server, often at the site of the machine. Not: only in the middle.
- **[P]** A mapping turns messages into events; its page shows the last messages and what became of them (N3 in spirit). Sending is an action of a rule, with a time limit and a queue that has an upper end.
- **[P]** What comes from another system is text to show, never something to run, also for the agent.

End of the guide.
