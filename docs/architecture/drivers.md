# The camera driver layer

Marks: **decided** by the owner (N = the owner's notes, see `docs\architecture.md`; A = `AGENTS.md`), **built** (in the crate named, it is so today), **[P]** proposed. Facts: [D] read in the source named, [U] not checked. Sources (S1 to S10) are in section 8.

- **decided** (N24): a device is reached through a driver, and the heart never knows which. ONVIF first, generic RTSP, makers later (Axis first). One contract with a fixed list of errors.
- **decided** (N29): drivers are ours and ship with the product's updates. There is no way in for drivers by other people. What we want is a set of building blocks that makes a driver easy to write, kept simple.
- **decided** (N27): adding creates stream profiles of our own where the camera allows it and never touches existing ones. Else the highest resolution is the large stream and a lower one the small. A stream runs only while something needs it, and still starts at once (aim: well under 0.5 s in the local network).
- **decided** (N28): a key frame every second in our own profile, a warning above 4 s, a dynamic distance (Zipstream) as a choice per camera. A certificate is remembered silently; a person is asked when it changes. Nobody is prevented from adding a camera: what is unprotected is a warning and a mark.

## 1. What others do

### Milestone's MIP Driver Framework

| Point | Does well | Falls short | Ours [P] |
|---|---|---|---|
| Runs | In other processes; a bad driver does not stop recording [D S1] | At most 10 devices a process by default [D S2]: 30 for 300 cameras | In the service |
| Parts | Few required, the rest by capability [D S1] | Only built-in ways of discovery [D S2] | The same; each driver searches its own way |
| Settings | Typed: range, step, list, default [D S2] | A change reaches the driver as an event without an answer [D S2, S3] | An answer for each setting |
| Errors | A list for passwords and firmware [D S2] | One sentence for all else (below) | A fixed list with advice and retry |
| Tests | A tool, a sample with a simulated device [D S3, S4] | Not events and inputs [D S4] | Simulator with faults |

**Its errors.** Three exceptions exist (driver, authentication, connection lost), and a live stream knows three states [D S2]. A driver cannot show its own message when hardware is added; it is the same for all, only the log is left [D S5].

**ONVIF**: `onvif.md`. For Profile T, falling back to Media: no new product can be registered for Profile S after 31 March 2027 [D S8].

## 2. The building blocks

Everything two drivers would both need is written once, below them:

| Block | Crate, layer | What it does for a driver |
|---|---|---|
| Contract | `bh-driver`, 1, **built** | traits, types, warnings, the error list with its sentences, the translation of common failures (operating system, TLS, HTTP, RTSP, SOAP); sign-in for HTTP and RTSP (digest and basic). No I/O |
| Video | `bh-rtsp`, 2, **built** | our own RTSP client: ready, start, pause, whole frames, key frame by RTCP; over UDP, TCP and inside HTTP |
| RTSP as text | `bh-rtsp-wire`, 1, **built** | requests, answers, headers, frames inside the connection, addresses |
| Packets | `bh-rtp`, 1, **built** | packets to whole frames: H.264, H.265, AAC, G.711, Opus, ONVIF metadata; order and losses; SDP and RTCP. Not MJPEG and AV1 |
| SOAP | `bh-soap`, 1, **built** | ONVIF's messages and answers, XML |
| ONVIF | `bh-onvif`, 2, **built** | sign-in, the socket, the plan of our own profiles |
| Drivers | `bh-driver-onvif`, `bh-driver-rtsp`, 3, **built** | one crate each; `-axis` later |
| Trying it | `bh-sim-device`, 4, **built** for RTSP; `bh-driver-check`, **[P]** | the simulated device and the test every driver passes (section 6) |

Not built, and not needed so far: a client for devices in `bh-http`, and `bh-discover`. Asking and searching are in `bh-onvif` and `bh-driver-onvif`, the only ones that do it; a maker's driver that needs the same moves it down.

**What is left for a new driver**: is this my device (probe); what does it have (describe); a table from our names of settings to the maker's; its events; its way to ask for a key frame. The recording server does the rest for all drivers: keeping sessions ready, retries, steps, measuring start times. Goal **[P]**: under 1,500 lines for a maker's driver.

- **built**: two traits are required, `Driver` (about, discover, probe, connect) and `Device` (describe, health, prepare). The others are small and optional: settings, events, PTZ, outputs, clock, recordings, talk. A device hands out what it has: `fn ptz(&self) -> Option<&dyn Ptz>`. Async methods return a boxed standard `Future`, no macro (A 2.3).
- **built**: the model names a driver by a text id (`onvif`, `rtsp`), not an enum. The contract is a plain part of our code: it has no version, and the compiler finds every driver a change touches.
- Drivers run in the recording server. A stack overflow would end the service, so driver crates have no `unsafe`, no native code, and an end to every buffer.
- **decided** (N28): `bh-rtsp` is our own client, tested against broken and hostile input. It is the one exception to "no own parsers of hostile input" in `docs\agents\dependencies.md`, for RTSP, SDP and RTP only.
- **built**: MD5, which old digest sign-in needs and `ring` does not have, is a small module of `bh-driver`, for that alone; no crate. SHA-256 is offered by `ring` and taken first. XML: `roxmltree`, in `bh-soap` only.

## 3. The contract

**built** (`bh-driver`), except where a line says otherwise. Every call has a time limit, ends when it is dropped, and reports its steps (section 5). The recording server signs in to at most 32 devices at once.

| Operation | In | Out |
|---|---|---|
| **about** | nothing | id, name, makers, what it can do |
| **discover** | network or address range, time limit | devices one by one: address, name, model, serial or MAC, the service addresses and other texts it names, how found |
| **probe** | address, port, login if there is one | no, or yes with a certainty: `exact` (the maker's own interface answered), `likely`, `possible`; and why |
| **connect** | address, login, what is known from last time (certificate, way) | a signed-in device, in which way, with its warnings (section 4) |
| **describe** | nothing | maker, model, firmware, serial, MAC; sensors; streams with codec, size, rate, GOP, and of ours the role (large, small); microphones, speakers, inputs, outputs, metadata; missing functions and why. Each part with a key that stays, its `sensor`, and for sound `codec`, `sample_rate`, `channels` |
| **read settings** | which part | key, value, range or list, unit, whether a change restarts something |
| **change settings** | list of key and value | per setting: done, done with another value (asked, got), or error |
| **create profiles** | wanted large and small stream | per stream: created, or the existing one to use and why |
| **prepare** | stream, transports in their order, sink | a *ready* session: signed in, DESCRIBE and SETUP done, kept alive, nothing sent |
| **start**, **pause** | ready session | `Running`: transport, `changed` (why it is not the first one asked for), the decoder set-up; or ready again. Ends with a reason |
| **key frame** | session | asked and in which way (`Onvif`, `Rtcp`, `RenewStream`), or `stream.key_frame_unsupported` |
| **start facts** | stream | way of starting (`play`, `setup`, `cold`), last and usual start time (median of 20) |
| **events** | which kinds, sink | part, kind (motion, input, tampering, other), start or end, `present` for the first ones |
| **PTZ** | move, stop, go to, presets, home | done, position if known |
| **output**, **talk** | on, off, pulse; sound packets | done |
| **health** | nothing | uptime, sessions, temperature, card, as far as the device says |
| **clock** | read at the moment a function needs it, or set after a person agreed | device time, difference to the server |
| **recordings** | stream, from, to | spans that exist, then their packets with recorded times |

Used by the recording server today: connect, describe, create profiles and settings (below), prepare, start, pause, key frame, and discover (`POST /api/devices/search`, action `device.search`). A device's notices are stored and shown. **Not called yet**: probe, events, PTZ, outputs, clock.

- **Wishes for a stream** (codec, size, rate, bit rate, key frame distance), **built**: applied once, to **our** profiles only, through the settings. The answer is reported: done, another value taken, or refused with what the camera offers. The key frame distance follows the rate the camera really runs. The driver says of each stream whether it is ours, and then its role, large or small; it is kept in the stream's offer. The name's ending counts only for a stream reported before drivers said it.
- Sound and metadata are prepared like a stream, by their keys (`microphone:`, `metadata:`). **Still missing in the contract**: a talk session with begin and end; for events a moment beside start and end (the driver sends both at once); storing presets and the home position; the first user of a device.
- **[P]** **Discovery.** Results of several drivers with the same serial, MAC or address become one row; a maker's driver before ONVIF, ONVIF before RTSP, and the user can change it. A typed login is tried once per address, so no account gets locked.
- **Transport** (**decided**: N31; **built**): UDP is the default; TCP and HTTP (RTSP inside two HTTP connections, on the port of the web page) are chosen in the stream's setting. When over UDP nothing arrives within 1.5 s or the camera refuses it, `bh-rtsp` goes to TCP by itself and says why. **Secure** finds the way itself (`bh_rtsp::connect_encrypted`): RTSPS on 322, or RTSP tunnelled in HTTPS on the web port, never an open way. SRTP is not built. An open transport a person chose is honoured, also when a certificate is known.
- **Frames.** The driver puts packets together into one whole frame, once, in the form `bh-media` fixes. With it: codec, key frame or not, changed codec settings, packets lost before it, times.
- **decided** (N29): **times.** The driver hands over the stream's own time (RTP) and the arrival, nothing else; the server makes one time of them.
- **decided** (N28): **sign-in** strongest first: digest, then the ONVIF token, then basic. **built**. The next way is taken only when the device does not offer the one before, never because a password was refused; a wrong password is sent once. When a known device later offers only a weaker way, that is `auth.weaker`. HTTPS comes before HTTP; what stays open is marked `open.control`, `open.video`.
- **Encrypted, by trust on first use**, **built** (`bh_tls::connect_device`): the SHA-256 fingerprint of the certificate is remembered at first contact. Chain and name are not checked, the signature of the handshake is. The price: at first contact somebody in the path can strip the encryption. Later another certificate is `tls.changed`, and a device known as encrypted that answers in clear is `tls.lost`; both end the try, without falling back. The action `device.trust` forgets the certificate after a person confirms.
- **A slow receiver** never holds up a driver. The sink takes or refuses at once; after a refusal the driver goes on with the next key frame and counts the loss.
- **[P]** **Many devices** (N15): settings with the same meaning (`stream.rate`, `stream.gop`) have the same key in all drivers.

### Ready, not sending

**built** in `bh-rtsp`, `bh-driver-onvif` and `bh-pipeline`.

- **Start** sends PLAY and asks for a key frame. ONVIF: `SetSynchronizationPoint` [D S7], 100 ms after PLAY, then RTCP (PLI), the only one in plain RTSP. **[P]** Axis `SET_PARAMETER` with `Renew-Stream: yes` [D S10]. If none works, the start waits for the next key frame.
- **Cost while idle.** One connection and one session in the camera for each ready stream, one small request per half session timeout, at least every 30 s. For 300 cameras with two streams about 20 requests a second, under 0.2 Mbit/s [U].
- **PAUSE is optional for live in ONVIF** [D S9]. A camera without it gets TEARDOWN and at once a new SETUP, so it is ready again (`setup`). One that drops ready sessions three times in 10 min is no longer kept ready: a start connects, signs in, does SETUP and PLAY (`cold`).
- **[P]** **Few sessions.** At the limit the driver gives up a ready session (large before small), never a running one, and remembers the limit.

## 4. Errors: the major point

### The rule

**built** (`bh-driver`, `fault`): the list below is one enum, code, sentence and "again" in one row each.

- `DriverError` holds a `Fault`, the step, and the raw detail for the log. No variant is "failed", and no constructor takes only a text. `Fault::Unexpected` cannot be made without what was asked and what came back.
- **What the device does not say, we do not claim.** A 401 means wrong user or wrong password; the sentence names both. A guess says "probably".
- A maker's own failure that fits no code gets a new one in this list. A released code never changes its meaning and is never removed.

### The list

Every code starts with `driver.`. Values: the names in braces, and always `address`, `step`, the device's name. Secrets are never values. Text from the device is cut and shown as text. A value the device does not give reads "not known".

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
| `tls.lost` | The device was reached encrypted before and now answers in clear. | |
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
| `internal` (panic or broken promise) | The driver {driver} failed ({where}). This is not the device's fault. Send us the log ({log}). | quick, then slow |
| `unexpected` (nothing above fits) | "{asked}" failed in a way we do not know: {answer}. Send us the log ({log}). | slow |

**Warnings**, **built**. They stop nothing. The device carries them in its state until the reason is gone. **[P]** Lists can be filtered by them.

| Code | Sentence |
|---|---|
| `open.password` (basic over HTTP) | The password of {user} goes to the device unprotected: anybody in the network can read it. Switch on HTTPS or digest there. |
| `open.control` (HTTP) | Settings and commands are not encrypted, because {reason}. Switch on HTTPS there. |
| `open.video` | The video is not encrypted, because {reason}. |
| `stream.key_frames_far` (over 4 s) | Key frames of {stream} are {seconds} s apart, so jumps and starts take longer. Set 1 s, or turn off the dynamic distance. |

Time limits, **built**: connecting 5 s, every other step 10 s, the first frame twice the GOP and at least 10 s.

**Clock.** Digest sign-in sends no time. The older ONVIF token does; for it the driver reads the device's clock first and follows it (`onvif.md` 2).

## 5. Seeing it work

The page shows each step as waiting, running, done with what was found, or failed with its error.

| Step | Done reads, for example |
|---|---|
| `find` | 192.0.2.20 answers |
| `secure` | Encrypted, certificate remembered; or: not encrypted, and why |
| `identify` | ONVIF, likely (Profile T) |
| `sign_in` | Signed in as vms with digest |
| `read_device` | Firmware 11.2, 1 sensor, 2 inputs |
| `read_streams` | Large 3840 x 2160 H.265, small 640 x 360 H.264 |
| `set_up` | Two profiles created; or: the camera's own are used, and why |
| `in_use` | The stream runs for somebody |
| `first_frame` | A picture of each stream after 0.8 s |

- [P] **No profile of our own**: `set_up` ends with a notice, not a failure: the camera's reason, the two streams used instead, "Try again". A single stream serves as both.
- [P] **Log.** Each question at level debug (device, step, what was asked, status, duration), each change of state at info. A failure logs code, values and the raw answer up to 4 KB, without logins and through `scrub`; a repeated one only when it changes, then hourly with its count.

## 6. Testing

- **built**: invented cameras for the tests, RTSP in `bh-fake-camera` (layer 2), ONVIF in the tests of `bh-onvif` and `bh-driver-onvif`, with broken and hostile answers.
- **Simulated device**, crate `bh-sim-device`, **built** for RTSP: a program with a digest login that sends an H.264 film, with motion every few seconds if asked. The end-to-end test of the page uses it. **[P]** It learns ONVIF, H.265 and to show a wanted fault; `cargo xtask load` uses it too.
- **[P]** **Conformance test**, crate `bh-driver-check`, for every driver: each fault gives its code; time limits hold; no secret in an error or log line; frames are whole and their times rise; a huge, cut or wrong answer gives a code, never a panic. A driver lists the codes it cannot produce.
- **Real devices** (A 5.3), **built**: tests that run only by hand (`--ignored`), in `bh-rtsp` and `bh-driver-onvif`. Address and login come from the environment at run time: `BH_TEST_CAMERA`, `BH_TEST_CAMERA_USER`, `BH_TEST_CAMERA_PASSWORD`; `BH_TEST_CAMERA_PATH` and `BH_TEST_CAMERA_TRANSPORT` (`udp`, `tcp`, `http`) for RTSP; `BH_TEST_CAMERA_WRITE=1` allows the one test that makes our two profiles in the camera. Nothing about a real device is ever written into a file: no address, serial, picture, answer or log. An odd answer becomes a test with invented values.

  `cargo test -p bh-rtsp --locked --test camera -- --ignored --nocapture --test-threads=1`
- **Still needs a real device**: lock after wrong logins, certificates, limits of encoders and sessions, card, PTZ, days of running, other makers. What was measured: `docs\architecture.md` 4.

## 7. Order of building

Done: the contract, both drivers with streams, own profiles, HTTPS and encrypted video, key frame on request, settings, events, inputs, outputs, clock, PTZ, search. Open, in this order **[P]**:

1. Search in the wizard; the recording server uses events.
2. ONVIF and faults in the simulated device, the conformance test; then 300 of them, half of them failing.
3. Talk; the memory card.
4. Axis driver. Its measure: only what is special to Axis is new code; what is missing in the blocks goes there.

**decided** (N28): RTSP just before ONVIF, whose video runs over it; ONVIF stays the first real driver.

## 8. Sources

- S1, S2, S4: `doc.developer.milestonesys.com/mipsdk/`: `gettingstarted/intro_driverframework.html`, `DriverFrameworkhelp/`, `gettingstarted/3rdPartyDriverTestToolGuide.html`
- S3: `DemoDriver` in `github.com/milestonesys/mipsdk-samples-plugin`
- S5: `forum.milestonesys.com/t/mip-driver-error-handling/14087`
- S6, S7: ONVIF Core (8.3.6) and Media2 (5.3.5, 5.7.1), 26.06. S8: `onvif.org/profiles`
- S9: ONVIF Streaming 26.06 (5.1.1, 5.1.3, 5.2.2)
- S10: `developer.axis.com/vapix/network-video/video-streaming/`

End of the guide.
