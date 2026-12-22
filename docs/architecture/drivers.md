# The camera driver layer

Marks: **decided** by the owner (N = the owner's notes, see `docs\architecture.md`; A = `AGENTS.md`), **[P]** proposed, **open** (section 9). Facts: [D] read in the source named, [U] not checked. Sources (S1 to S10) are in section 10. 

- **decided** (N24): a device is reached through a driver, and the heart never knows which. ONVIF first, generic RTSP, makers later (Axis first). One versioned contract with a fixed list of errors.
- **decided** (N27): adding creates stream profiles of our own where the camera allows it and never touches existing ones. Else the highest resolution is the large stream and a lower one the small. A stream runs only while something needs it, and still starts at once (aim: well under 0.5 s in the local network).
- **decided** (N28): a key frame every second in our own profile, a warning above 4 s, a dynamic distance (Zipstream) as a choice per camera. A certificate is remembered silently; a person is asked when it changes. Nobody is prevented from adding a camera: what is unprotected is a warning and a mark.

## 1. What others do

### Milestone's MIP Driver Framework

| Point | Does well | Falls short | Ours [P] |
|---|---|---|---|
| Runs | In other processes; a bad driver does not stop recording [D S1] | At most 10 devices a process by default [D S2]: 30 for 300 cameras | Ours in the service, others in one process a driver |
| Parts | Few required, the rest by capability [D S1] | Only built-in ways of discovery [D S2] | The same; each driver searches its own way |
| Settings | Typed: range, step, list, default [D S2] | A change reaches the driver as an event without an answer [D S2, S3] | An answer for each setting |
| Errors | A list for passwords and firmware [D S2] | One sentence for all else (below) | A fixed list with advice and retry |
| Tests | A tool, a sample with a simulated device [D S3, S4] | Not events and inputs [D S4] | Simulator with faults first |
| Version | Of the driver [D S2] | No field for the contract [D S2] | Checked at start |

**Its errors.** Three exceptions exist (driver, authentication, connection lost), and a live stream knows three states [D S2]. A driver cannot show its own message when hardware is added; it is the same for all, only the log is left [D S5].

### OpenXClient

No device code. Worth taking (MIT, keep the notice):

- For `bh-media`: `recording.md` 2.
- `src\api\devadmin.rs`: `scan_state` keeps "found", "answered but refused the login" and "nothing there" apart.
- `src\ptz.rs`: a moving camera is stopped when the page is silent for two seconds.

### ONVIF

Services we use: **Device** (the clock is readable without a login [D S6]), **Media2**, or Media on older devices (`GetVideoEncoderInstances` gives the limit of encoders [D S7]), **Events** (by asking repeatedly), **PTZ**, **Imaging**, **Device IO**, and **Recording, Search, Replay** for the card.

[P] We build for Profile T and fall back to Media: no new product can be registered for Profile S after 31 March 2027 [D S8].

## 2. What a driver is in our code

| Crate [P] | Layer | What |
|---|---|---|
| `bh-driver` | 1 | The contract: traits, types, errors, sentences. Uses `bh-model` and `bh-media`; no I/O |
| `bh-rtsp` | 2 | RTSP client, the one home of RTSP; it fails with codes of `bh-driver` |
| `bh-http` | 2 | exists; gains a client for devices: digest sign-in, remembered certificate |
| `bh-driver-onvif`, `bh-driver-rtsp`, `bh-driver-axis` | 3 | One crate a driver |

- **decided** (N28): `bh-rtsp` is our own client, tested against broken and hostile input. It is the one exception to "no own parsers of hostile input" in `docs\agents\dependencies.md`, for RTSP, SDP and RTP only; TLS and hashes stay with the crates we have. [P] Its price: safe Rust, an end to every buffer, parsers as plain functions over bytes, and a test that feeds them thousands of cut, swapped and oversized messages from a fixed seed.
- [P] Two traits are required: `Driver` (about, discover, probe, connect) and `Device` (describe, health, prepare). The others are small and optional: `Settings`, `Events`, `Ptz`, `Outputs`, `Clock`, `Recordings`, `Talk`. A device hands out what it has: `fn ptz(&self) -> Option<&dyn Ptz>`. Async methods return a boxed standard `Future`, no macro (A 2.3).
- [P] A driver is one line in a list of the program `bh-recording` and one in its `Cargo.toml`. The model names a driver by a text id (`onvif`, `axis`), not an enum, so a new driver does not change `bh-model`.
- [P] `bh-onvif` (layer 2) holds what the ONVIF driver and those of makers share.

### Drivers by other people

| | In our process | Own process, documented protocol |
|---|---|---|
| Crash | A panic ends one device's task; an abort, a leak or blocking code hits all | Hits only that driver |
| Load, build | One task a stream; one leaf crate | One more copy a frame; no build |
| Who writes it | Rust, built by us, with a contributor's agreement (N25) | Anybody, any language, own licence [U: legal advice] |

**[P] Both, in stages.** Stage 1: our drivers in our process. Stage 2, when an outsider asks: `bh-driver-remote` starts the foreign program and passes the same contract on: HTTP with JSON over the local channel, frames in the format of `bh-media` over a second local connection. One process a driver.

Cost: from the first day every type of the contract goes through `serde`, tested with the simulated driver. A stack overflow in our driver still ends the recording server, so driver crates have no `unsafe`, no native code, and an end to every buffer.

## 3. The contract

[P] Every call has a time limit, can be cancelled, and reports its steps (section 5). The recording server makes one change a device at a time, on at most 20 devices at once.

| Operation | In | Out |
|---|---|---|
| **about** | nothing | id, name, versions, makers, what it can do, codes of its own |
| **discover** | network or address range, time limit | devices one by one: address, name, model, serial or MAC, how found |
| **probe** | address, port, login if there is one | no, or yes with a certainty: `exact` (the maker's own interface answered), `likely`, `possible`; and why |
| **connect** | address, login, remembered certificate, way used last | a signed-in device, in which way, with its warnings (section 4) |
| **describe** | nothing | model, firmware, serial, MAC; sensors; streams with codec, size, rate, GOP; audio, inputs, outputs, metadata streams; PTZ; missing functions and why. Each part with a key that stays |
| **read settings** | which part | key, type, value, range or list, unit, whether a change restarts something |
| **change settings** | list of key and value | per setting: done, done with another value (asked, got), or error |
| **create profiles** | wanted large and small stream, key frame each second | per stream: created, or `stream.profile_not_created` and the existing one to use |
| **prepare** | stream, transport order, sink | a *ready* session: signed in, DESCRIBE and SETUP done, kept alive, nothing sent |
| **start**, **pause** | ready session | runs: transport, codec, size; or ready again. Ends with a reason |
| **key frame** | session | asked and in which way, or `stream.key_frame_unsupported` |
| **start facts** | stream | way of starting (`play`, `setup`, `cold`), last and usual start time |
| **events** | which kinds, sink | part, kind, start or end, device time; the first ones give the present state |
| **PTZ** | move, stop, go to, presets, home | done, position if known |
| **output**, **talk** | on, off, pulse; sound packets | done |
| **health** | nothing | uptime, sessions, temperature, card, as far as the device says |
| **clock** | read, or set after a person agreed | device time, difference to the server, where it gets its time |
| **firmware** | nothing | version, functions that need a newer one |
| **recordings** | stream, from, to | spans that exist, then their packets with recorded times |

- [P] **Discovery and probe.** All drivers search side by side. Results with the same serial, MAC or address become one row that names each driver and its certainty; the most certain is chosen, a maker's before ONVIF, ONVIF before RTSP, and the user can change it. A typed login is tried once per address, so no account gets locked.
- [P] **Transport.** RTP over the RTSP connection (TCP) first; then UDP. ONVIF demands UDP of a device and only recommends TCP [D S9], so the order is a setting. Encrypted video first (RTSP over TLS or through HTTPS), else plain with the warning `open.video`.
- [P] **Frames.** The driver puts the network packets together into one whole frame, once, in the form `bh-media` fixes. After that all share it by reference, uncopied and undecoded. With it: codec, key frame or not, changed codec settings, packets lost before it, times.
- [P] **Times.** The driver invents none. It hands over the RTP time, the device's clock where sent (RTCP) and the arrival; the recording server makes one time of them.
- **decided** (N28): **sign-in** tries HTTPS before HTTP and digest before basic. [P] In each, digest, then the ONVIF token, then basic. The next way is tried only when the device does not offer the one before, never because a password was refused: that would lock the account and show the password. When a known device later offers only a weaker way, a person confirms it first, as with a changed certificate (`auth.weaker`): somebody may stand in between.
- [P] **A slow receiver** never holds up a driver. The sink takes or refuses at once; after a refusal the driver goes on with the next key frame and counts the loss.
- [P] **Many devices** (N15). The recording server does the list; a failed device is repeated alone. Settings with the same meaning (`stream.rate`, `stream.gop`) have the same key in all drivers.

### Ready, not sending

- [P] **Start** sends PLAY and asks for a key frame at once. Ways to ask: ONVIF `SetSynchronizationPoint` [D S7]; an RTCP message (PLI), the only one in plain RTSP and only recommended by ONVIF [D S9]; Axis `SET_PARAMETER` with `Renew-Stream: yes` [D S10]. If none works, the start waits for the next key frame.
- [P] **Cost while idle.** One connection and one session in the camera for each ready stream, one small request per half session timeout (often 60 s [D S10]). For 300 cameras with two streams: 600 connections, about 20 requests a second, under 0.2 Mbit/s, estimated [U]. Whether the encoder rests meanwhile is [U].
- [P] **PAUSE is optional for live in ONVIF** [D S9]; Axis has it [D S10]. A camera without it gets TEARDOWN and at once a new SETUP, so it is ready again (`setup`). One that refuses or drops ready sessions three times in 10 min is no longer kept ready: the description is remembered, a start connects, signs in, does SETUP and PLAY (`cold`).
- [P] **Few sessions.** At the limit the driver gives up a ready session (large before small), never a running one, and remembers the limit.
- [P] **Start time is measured**, from "start" to the first decodable frame, for every start. The stream's state holds the way used, the last value and the median of 20.

## 4. Errors: the major point

### The rule

- [P] `DriverError` holds a `Fault`, the step, and the raw detail for the log. `Fault` is an enum with one variant for each row below, with typed values. No variant is "failed", and no constructor takes only a text. Code and sentence come from the variant, as in `ModelError`, and leave as `ApiError`.
- [P] `Fault::Unexpected` cannot be made without what was asked and what came back. Each use is a warning in the log. The conformance test fails when a fault of the simulator comes back as `unexpected`.
- [P] Shared failures (operating system, TLS, HTTP, RTSP, SOAP) are translated once, by plain functions in `bh-driver`.
- [P] **What the device does not say, we do not claim.** A 401 means wrong user or wrong password; the sentence names both. A guess says "probably".
- [P] **A maker's own codes** start with the driver's id: `driver.axis.app_not_running`. The driver declares each in `about` with its English sentence, its value names, and the listed code it is **like**. The recording server retries by that one, and the page falls back to the English sentence (N6). A listed code never changes its meaning and is never removed.

### The list

[P] Every code starts with `driver.`. Values: the names in braces, and always `address`, `step`, the device's name. Secrets are never values. Text from the device is cut and shown as text. A value the device does not give reads "not known".

**Again**: `quick` = after 1, 2, 5, 10, then every 30 s, with a random part. `slow` = every 5 min. `no` = only after a change or when a person asks. `careful` = `no` while adding; for a device that worked before, after 1, 10, then every 30 min (faster tries may lock it).

| Code (when, if the sentence does not say it) | Sentence, with its {values} | Again |
|---|---|---|
| `net.unreachable` (no route, no answer to ARP or ping) | Nothing answers at {address}. Check power, cable, address, and the way from {server}. | quick |
| `net.name_unknown` | {server} does not find the name {name}. Type the IPv4 address, or check the DNS server. | slow |
| `net.port_closed` | {address} is there but refuses port {port}. Its service is off or uses another port. | quick |
| `net.lost` (in the middle of a step) | The device closed the connection: {reason}. | quick |
| `timeout.connect` | {address} did not answer on port {port} within {seconds} s. It is off, or a firewall is in the way. | quick |
| `timeout.tls`, `timeout.sign_in`, `timeout.read`, `timeout.stream_start` (connected, then no answer in that step) | The device did not answer "{asked}" within {seconds} s. It may be overloaded or starting. | quick |
| `timeout.first_frame` | {stream} was started over {transport}, but no picture came in {seconds} s. | quick |
| `tls.required` | The device accepts only encrypted connections. Choose HTTPS and its port. | no |
| `tls.too_old` (and no HTTP either) | The device only offers old encryption ({offered}), which we cannot speak. Update it, or switch on HTTP there. | no |
| `tls.changed` | The certificate is not the one known since {since}. Confirm it if the device was reset; else this may be another one. | slow |
| `tls.refused` (any other handshake failure) | The encrypted connection failed: {reason}. Check the certificate in the device. | slow |
| `protocol.other` | {address} does not speak {wanted}. It answered: {found}. Check port and driver. | no |
| `protocol.off` | {wanted} is switched off in the device. Switch it on there. | slow |
| `device.other` (serial or MAC differs) | Another device answers at {address}: {found} instead of {expected}. Correct the address or replace the device. | slow |
| `device.not_set_up` | The device has no password yet. Set its first user. | no |
| `device.busy` (or still starting) | The device is busy: {reason}. | quick |
| `device.sessions_full` | The device takes no more connections (limit: {limit}). Close other viewers or systems. | slow |
| `device.fault` | The device reports a fault: {reason}. Restart it, or ask its maker. | slow |
| `device.licence` | {function} needs a licence in the device. Add it there. | no |
| `auth.missing` | The device asks for a login. Enter user and password. | no |
| `auth.wrong_password` | The device refused the user {user} or the password. Check both; ONVIF may need a user of its own. | careful |
| `auth.locked` | The device locked {user} after too many wrong sign-ins, for {minutes} min. Then try the right password. | after the lock, once |
| `auth.clock` | The device refused the sign-in, probably because its clock is off by {difference} (it says {device_time}). Set its clock. | slow |
| `auth.method` | The device only offers {offered} to sign in, which we do not know. Switch on digest there. | no |
| `auth.weaker` | The device was signed in to with {before} and now only offers {now}. Confirm it if somebody changed the device. | slow |
| `auth.right_missing` (signed in, but not allowed) | {user} may not do "{asked}". Give it the right {right} in the device, or take another user. | no |
| `firmware.too_old` | {function} needs firmware {needed}; installed is {installed}. Update the device. | no |
| `function.missing` | This model has no {function}. | no |
| `stream.profile_missing` | The device no longer has the stream profile {profile}. It offers: {offered}. Choose one. | slow |
| `stream.profile_not_created` (camera refuses, or no encoder is free) | No stream of our own could be made: {reason}. In use: {large} as large and {small} as small stream. | no |
| `stream.ready_lost` | The camera ended the ready connection of {stream} after {seconds} s: {reason}. The next start takes about {start} ms. | at once; third time in 10 min: `cold` |
| `stream.ready_limit` | The camera allows only {limit} sessions, so {stream} is not kept ready. It starts in about {start} ms. | when a session is free |
| `stream.key_frame_unsupported` | The camera sends no key frame on request (tried: {ways}). A start waits up to {gop} s. | no |
| `stream.address_wrong` (RTSP 404) | The device has no stream at {path}. See the maker's manual. | no |
| `stream.codec_unsupported` | {stream} is sent as {codec}, which is not supported. Set one of these in the device: {supported}. | slow |
| `stream.size_unsupported` | {asked} is not possible for this stream. Possible: {offered}. | no |
| `stream.encoders_full` | The device makes no more streams: {running} of {limit} are in use. Use fewer or smaller ones. | slow |
| `stream.transport_refused` (RTSP 461) | The device does not send over {asked}. Choose {offered}. | next transport at once |
| `stream.udp_blocked` | UDP packets (ports {ports}) do not arrive, probably because of a firewall. TCP is tried next. | TCP at once |
| `stream.stopped` | {stream} has sent nothing for {seconds} s. Last picture: {last}. | quick |
| `stream.ended` | The device ended {stream}: {reason}. | quick |
| `stream.no_key_frame` | {stream} arrives, but without a key frame for {seconds} s. Set a shorter GOP in the device. | asks for a key frame, then quick |
| `stream.damaged` (over 1 % for 10 s) | {percent} % of the packets of {stream} are lost. Check cable and switch, or use TCP. | stays connected |
| `setting.refused` | The device refused {setting} = {value}. It says: {reason}. | no |
| `setting.out_of_range` | {setting} cannot be {value}. Allowed: {allowed}. | no |
| `setting.conflict` | {setting} does not go together with {other}. Change that one first. | no |
| `action.refused` (PTZ, output, sound) | The device did not carry out "{action}": {reason}. | no |
| `events.full` | The device takes no more event receivers (limit: {limit}). Restart it to clear old ones. | slow |
| `events.lost` | The device ended the events; those since {since} may be missing. | quick |
| `recordings.no_card` | The device has no usable memory card: {state}. | slow |
| `discover.blocked` | {server} cannot search in {network}: {reason}. Type the address. | no |
| `answer.not_understood` (breaks the protocol, or too large) | The driver does not understand the answer to "{asked}": {answer}. Send us the log ({log}). | slow |
| `missing` | {server} has no driver {driver}. Update that server. | no |
| `version` | The driver {driver} is made for contract {has}; this server needs {needs}. Update the driver. | no |
| `internal` (panic or broken promise) | The driver {driver} failed ({where}). This is not the device's fault. Send us the log ({log}). | quick, then slow |
| `unexpected` (nothing above fits) | "{asked}" failed in a way we do not know: {answer}. Send us the log ({log}). | slow |

**Warnings** [P]. They stop nothing. The device carries them in its state until the reason is gone. The page shows them when adding, then as a mark in lists and in the view of the camera, and can filter by them.

| Code | Sentence |
|---|---|
| `open.password` (basic over HTTP) | The password of {user} goes to the device unprotected: anybody in the network can read it. Switch on HTTPS or digest there. |
| `open.control` (HTTP) | Settings and commands are not encrypted, because {reason}. Switch on HTTPS there. |
| `open.video` | The video is not encrypted, because {reason}. |
| `stream.key_frames_far` (over 4 s) | Key frames of {stream} are {seconds} s apart, so jumps and starts take longer. Set 1 s, or turn off the dynamic distance. |

Time limits [P], [U] until tried with real devices: connect and TLS 5 s each, every other step and a silent stream 10 s, key frame twice the GOP and at least 10 s.

**Clock** [P]. Digest sign-in sends no time. The older ONVIF token does; for it the driver reads the device's clock first and uses that. So `auth.clock` is rare: token refused and clock more than 5 s off. A difference is always reported, because it spoils recordings from the card.

## 5. Seeing it work

[P] The page shows each step as waiting, running, done with what was found, or failed with its error.

| Step | Done reads, for example |
|---|---|
| `find` | 192.0.2.20 answers |
| `secure` | Encrypted, certificate remembered; or: not encrypted, and why |
| `identify` | ONVIF, likely (Profile T) |
| `sign_in` | Signed in as vms with digest |
| `read_device` | Firmware 11.2, 1 sensor, 2 inputs, clock 3 s off |
| `read_streams` | Large 3840 x 2160 H.265, small 640 x 360 H.264 |
| `set_up` | Two profiles created; or: the camera's own are used, and why |
| `first_frame` | A picture of each stream after 0.8 s |

- [P] The device can be saved when `sign_in` is done, a failed one too.
- [P] **No profile of our own**: `set_up` ends with a notice, not a failure: the camera's reason, the two streams used instead, "Try again". A single stream serves as both. In ONVIF a profile can share its encoder settings with others; if none is free, that counts as "not created", because a change would touch existing profiles.
- [P] A reconnect shows the same steps, the time of the next try and "Try now".
- [P] **Log.** Each question at level debug (device, step, what was asked, status, duration), each change of state at info. A failure logs code, values and the raw answer up to 4 KB, without logins and through `scrub`; a repeated one only when it changes, then hourly with its count.

## 6. Versions

- [P] The contract has a version of its own, `major.minor`. A new optional operation, value or code raises minor. A changed meaning raises major.
- [P] A separate driver says its version first: same major and not newer in minor, else `version`. An unknown code is shown with its English sentence and retried `slow`.

## 7. Testing

- [P] **Simulated device**, crate `bh-sim-device`: it really speaks ONVIF and RTSP, plays short H.264 and H.265 files, and is told which fault to show ("clock 14 min off", "no key frame"). `cargo xtask load` uses it too.
- [P] **Conformance test**, crate `bh-driver-check`, for every driver, against the simulator: each fault gives its code; sentences have their values; time limits hold; cancelling ends all tasks; no secret in an error or log line; frames are whole and their times rise; a huge, cut or wrong answer gives a code, never a panic. A driver lists the codes it cannot produce.
- **Real devices** (A 5.3): the address and login come from the environment at run time (`BH_TEST_CAMERA`, `BH_TEST_CAMERA_USER`, `BH_TEST_CAMERA_PASSWORD`); without them the test says it was skipped. Nothing about a real device is ever written into a file: no address, serial, picture, answer or log. An odd answer becomes a simulator fault written by hand with invented values.
- **Needs a real device**: lock after wrong logins, real certificates, true limits of encoders and sessions, PAUSE, start times, clock, card, PTZ, days of running. First: the owner's Axis camera.

## 8. Order of building

1. `bh-driver`: types, errors, sentences in English and German, translation functions. Test: both texts for every code.
2. `bh-sim-device` with RTSP only, and `bh-driver-check` with its first faults.
3. `bh-rtsp` and the RTSP driver: ready, start, pause, start time. Test: conformance; the Axis camera.
4. ONVIF read only, also in the simulator: discover, probe, sign in, describe. Test: the Axis camera.
5. ONVIF streams, own profiles, key frame on request; the steps of section 5 in the page. **First usable state: add a camera and see why it fails.**
6. Settings, on many devices.
7. Events, inputs, outputs, clock.
8. Load: 300 simulated devices, half of them failing.
9. PTZ, metadata, sound; then the card.
10. Axis driver; the contract becomes 1.0.

**decided** (N28): RTSP just before ONVIF, whose video runs over it; ONVIF stays the first real driver.

## 9. Questions for the owner

1. **Drivers by other people.** A: only built with us. B: separate processes later. C: separate processes from the start, for ours too. **Recommended: B.** C delays the first camera.
2. **Next devices**, after the Axis. **Recommended:** an inexpensive Hikvision or Dahua, then one with several sensors or PTZ.

## 10. Sources

- S1, S2, S4: `doc.developer.milestonesys.com/mipsdk/`: `gettingstarted/intro_driverframework.html`, `DriverFrameworkhelp/`, `gettingstarted/3rdPartyDriverTestToolGuide.html`
- S3: `DemoDriver` in `github.com/milestonesys/mipsdk-samples-plugin`
- S5: `forum.milestonesys.com/t/mip-driver-error-handling/14087`
- S6, S7: ONVIF Core (8.3.6) and Media2 (5.3.5, 5.7.1), 26.06. S8: `onvif.org/profiles`
- S9: ONVIF Streaming 26.06 (5.1.1, 5.1.3, 5.2.2)
- S10: `developer.axis.com/vapix/network-video/video-streaming/`

End of the guide.
