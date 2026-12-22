# The camera driver layer

Marks: **decided** by the owner (N = `docs\agents\owner-notes.md`, A = `AGENTS.md`), **[P]** proposed, **open** (section 10). Facts: [D] read in the source named, [U] not checked. Sources (S1 to S9) are in section 11. Nothing was run.

- **decided** (N24): a device is reached through a driver, and the heart never knows which. ONVIF first, generic RTSP second, makers later (Axis first). One versioned contract with a fixed list of errors.
- **decided** (N4, N12, N15): main and sub stream sought when adding; 200 to 300 cameras a server; one change on many devices, an answer for each.

## 1. What others do

### Milestone's MIP Driver Framework

How it is cut [D S1, S2]: `DriverDefinition` gives `DriverInfo` and makes a `Container` for each device. Its managers do the work: connection and configuration are required; streams, PTZ, outputs, speaker and playback are optional. Frames are pulled one at a time. A `.def` file names the DLL to load.

| Does well | Falls short |
|---|---|
| Drivers run in other processes; a bad one does not stop recording [D S1] | At most 10 devices a process by default [D S2]: 30 processes for 300 cameras |
| Few required parts, the rest by capability [D S1] | Only built-in ways of discovery [D S2] |
| Settings are typed: range, step, list, default [D S2] | A changed setting reaches the driver as an event without an answer, so a refusal has no way back [D S2, S3] |
| A test tool and a sample with a simulated device [D S3, S4] | The tool does not test events and inputs [D S4] |
| A driver version [D S2] | No field for the contract version [D S2]; how old drivers are checked is [U] |

**Its errors.** Three exceptions exist: `MIPDriverException`, `AuthenticationException`, `ConnectionLostException`. A live stream knows three states: `DataReceived`, `NoData`, `NoConnection` [D S2]. Asked in the developer forum whether a driver can show its own message when hardware is added, Milestone answered: no, the message is the same for all drivers, only the log is left [D S5]. It reads "Failed to detect or verify the hardware's driver, credentials, or address". Only changing a password and updating firmware have lists of reasons, such as `PasswordTooShortError` [D S2].

### OpenXClient

It has no device code (no ONVIF, no RTSP); it asks Milestone's servers. Worth taking (MIT, keep the notice):

- `src\h26x.rs`, `src\av1.rs`: codec, key frame, size and codec string from the stream itself. For `bh-media`.
- `src\api\devadmin.rs`: `scan_state` keeps "found", "answered but refused the login" and "nothing there" apart.
- `src\ptz.rs`: a camera that moves is stopped when the page falls silent for two seconds, and a stop is repeated until it gets through.
- Not to take: `src\recorders.rs` `unreachable`. It finds the reason by searching for words in a text.

### ONVIF

| Service | We use it for |
|---|---|
| Device | Services, model, firmware, serial, clock, users. The clock can be read without a login [D S6] |
| Media2 (Media for older devices) | Sources, profiles, encoders, stream address. `GetVideoEncoderInstances` says how many encoders run at once; it can be asked for a key frame [D S7] |
| Events | Motion, tampering, inputs, by asking repeatedly (pull point) |
| PTZ, Imaging, Device IO | Moving and presets; exposure and focus; inputs, outputs |
| Recording, Search, Replay | Recordings on the device, over RTSP |

Profiles [D S8]: **S** basic video, **T** H.264, H.265, imaging and events, **G** recordings on the device, **M** metadata of analytics. No new product can be registered for S after 31 March 2027; T replaces it. [P] We build for T with Media2 and fall back to Media.

## 2. What a driver is in our code

| Crate [P] | Layer | What |
|---|---|---|
| `bh-driver` | 1 | The contract: traits, types, errors, sentences. Uses `bh-model` and `bh-media`; no async runtime, no network |
| `bh-rtsp` | 2 | RTSP client, the one home of the RTSP crate; it fails with codes of `bh-driver` |
| `bh-http` | 2 | exists; gains a client for devices: digest sign-in, remembered certificate |
| `bh-driver-onvif`, `bh-driver-rtsp`, `bh-driver-axis` | 3 | One crate a driver |

- [P] Two traits are required: `Driver` (about, discover, probe, connect) and `Device` (describe, health, open stream). The others are small and optional: `Settings`, `Events`, `Ptz`, `Outputs`, `Clock`, `Recordings`, `Talk`. A device hands out what it has: `fn ptz(&self) -> Option<&dyn Ptz>`.
- [P] Async methods return a boxed standard `Future`, without a procedural macro (A 2.3).
- [P] A driver is found through one list in the program `bh-recording`: one line there, one in its `Cargo.toml`.
- [P] The model names a driver by a text id (`onvif`, `axis`), not an enum, so a new driver does not change `bh-model`. The page offers what the recording server reports.
- [P] A maker's driver may use another driver: a crate `bh-onvif` (layer 2) holds what both share.

### Drivers by other people

| | In our process | Own process, documented protocol |
|---|---|---|
| Crash | A panic ends one device's task and is caught. An abort, a memory leak or blocking code hits all | Hits only that driver |
| Load at 300 cameras | One task a stream, no copy between processes | One more copy a frame |
| Who can write one | Rust, built by us | Anybody, any language |
| Licence | Needs a contributor's agreement (N25) | Stays the maker's own [U: legal advice] |

**[P] Both, in stages.** Stage 1: our drivers in our process. Stage 2, when the first outsider asks: a driver `bh-driver-remote` starts the foreign program and passes the same contract on, as HTTP with JSON over the local channel, frames in the packet format of `bh-media` over a second local connection. One process a driver. Not: a library loaded into our process; it isolates nothing.

Cost: from the first day every type of the contract goes through `serde`, and a test sends the simulated driver through JSON and back. A stack overflow in a driver of ours still ends the recording server, so driver crates have no `unsafe` and no native code, and every buffer has an end.

## 3. The contract

[P] Every call has a time limit, can be cancelled, and reports its steps (section 5). It answers with a value or a `DriverError`. The recording server makes one change a device at a time, on at most 20 devices at once.

| Operation | In | Out |
|---|---|---|
| **about** | nothing | id, name, versions, makers, what it can do, codes of its own |
| **discover** | network or address range, time limit | devices one by one: address, name, model, serial or MAC, how found |
| **probe** | address, port, login if there is one | no, or yes with a certainty: `exact` (the maker's own interface answered), `likely`, `possible`; and why |
| **connect** | address, login, remembered certificate | a signed-in device, in which way, encrypted or not |
| **describe** | nothing | model, firmware, serial, MAC; sensors; streams with codec, size, rate, GOP; audio, inputs, outputs, metadata streams; PTZ; missing functions and why. Each part with a key that stays |
| **read settings** | which part | key, type, value, range or list, unit, whether a change restarts something |
| **change settings** | list of key and value | per setting: done, done with another value (asked, got), or error |
| **open stream** | stream, transport order, sink | a running stream: transport in use, codec, size; ends with a reason |
| **events** | which kinds, sink | part, kind, start or end, device time; the first ones give the present state |
| **PTZ** | move, stop, go to, presets, home | done, position if known |
| **output**, **talk** | on, off, pulse; sound packets | done |
| **health** | nothing | uptime, sessions, temperature, card, as far as the device says |
| **clock** | read, or set after a person agreed | device time, difference to the server, where it gets its time |
| **firmware** | nothing | version, functions that need a newer one. No updating in 1.0 |
| **recordings** | stream, from, to | spans that exist, then their packets with recorded times |

- [P] **Discovery and probe.** All drivers search side by side. Results with the same serial, MAC or address become one row that names each driver and its certainty; the most certain is chosen, a maker's before ONVIF, ONVIF before RTSP, and the user can change it. A typed login is tried once per address, so no account gets locked.
- [P] **Streams.** A running stream can be asked for a key frame. RTP over the RTSP connection (TCP) first; then UDP. ONVIF demands UDP of a device and only recommends TCP [D S9], so the order is a setting. Video over TLS: question 5.
- [P] **Frames.** The driver puts the network packets together into one whole frame, once, in the form `bh-media` fixes. From then on all share it by reference; nobody copies or decodes it. With each frame: codec, key frame or not, codec settings when they changed, how many packets were lost before it, and the times.
- [P] **Times.** The driver invents none. It hands over the stream's own time (RTP clock), the device's clock where it was sent (RTCP), and when the first packet arrived. The recording server makes one time of them.
- [P] **A slow receiver** never holds up a driver. The sink takes or refuses a frame at once; after a refusal the driver goes on with the next key frame and the loss is counted.
- [P] **Many devices** (N15). The contract knows one device; the recording server does the list. A failed one is repeated alone. Keys with the same meaning (`stream.rate`, `stream.codec`, `stream.bitrate`, `stream.gop`, `stream.size`) have the same name in all drivers.
- [P] **SD card.** `recordings` fills the gap the recording server names.

## 4. Errors: the major point

### The rule

- [P] `DriverError` holds a `Fault`, the step, and the raw detail for the log. `Fault` is an enum with one variant for each row below, with typed values. No variant is "failed", and no constructor takes only a text. Code and sentence are made from the variant, as `ModelError` does today, and leave as `ApiError`.
- [P] `Fault::Unexpected` cannot be made without what was asked and what came back. Each use is a warning in the log and counted. The conformance test (section 7) causes every fault a simulator can cause and fails when `unexpected` comes back.
- [P] Shared failures are translated once, by plain functions in `bh-driver` (operating system error, TLS alert, HTTP status, RTSP status, SOAP fault).
- [P] **What the device does not say, we do not claim.** A device answers 401 for a wrong user and for a wrong password; the sentence names both. A guess says "probably".
- [P] **A maker's own codes** start with the driver's id: `driver.axis.app_not_running`. The driver declares each in `about` with its English sentence, its value names, and the listed code it is **like**. The recording server retries by that one, and the page falls back to the English sentence (N6). A listed code never changes its meaning and is never removed.

### The list

[P] Every code starts with `driver.`. Values: the names in braces, and always `address`, `step`, the device's name. Secrets are never values. Text from the device is cut and shown as text. A value the device does not give reads "not known".

**Again**: `quick` = after 1, 2, 5, 10, then every 30 s, with a random part. `slow` = every 5 min. `no` = only after a change or when a person asks. `careful` = `no` while adding; for a device that worked before, after 1, 10, then every 30 min (a restarting camera may refuse a right login [U]; faster tries lock accounts).

| Code | When | Sentence, with its {values} | Again |
|---|---|---|---|
| `net.unreachable` | No route, or no answer at the address | Nothing answers at {address}. Check power, cable and address, and the way from {server} to its network. | quick |
| `net.name_unknown` | A name does not resolve | {server} does not find the name {name}. Type the IPv4 address, or check the DNS server. | slow |
| `net.port_closed` | Connection refused | {address} is there but refuses port {port}. The service is off or uses another port. | quick |
| `net.lost` | Connection ended in the middle | The device closed the connection while {step}: {reason}. | quick |
| `timeout.connect` | No answer to the connection | {address} did not answer on port {port} within {seconds} s. The device is off, or a firewall is in the way. | quick |
| `timeout.tls`, `timeout.sign_in`, `timeout.read`, `timeout.stream_start` | Connected, then no answer in that step | The device did not answer "{asked}" within {seconds} s. It may be overloaded or starting. | quick |
| `timeout.first_frame` | Stream runs, no picture | {stream} was started over {transport}, but no picture came in {seconds} s. | quick |
| `tls.not_offered` | Port speaks without TLS | Port {port} answers without encryption. Choose HTTP, or switch on HTTPS in the device. | no |
| `tls.required` | Device wants HTTPS only | The device accepts only encrypted connections. Choose HTTPS and its port. | no |
| `tls.too_old` | No common version or cipher | The device only offers old encryption ({offered}). Update it, or choose HTTP. | no |
| `tls.changed` | Not the remembered certificate | The certificate is not the one known since {since}. Confirm it if the device was reset. If not, this may be another device. | slow |
| `tls.refused` | Handshake ended for another reason | The encrypted connection failed: {reason}. Check the certificate in the device. | slow |
| `protocol.other` | Something else answers | {address} does not speak {wanted}. It answered: {found}. Check port and driver. | no |
| `protocol.off` | Interface exists, switched off | {wanted} is switched off in the device. Switch it on there. | slow |
| `device.other` | Serial or MAC differs | Another device answers at {address}: {found} instead of {expected}. Correct the address or replace the device. | slow |
| `device.not_set_up` | New device without any user | The device has no password yet. Set its first user. | no |
| `device.busy` | Says busy, or is starting | The device is busy: {reason}. | quick |
| `device.sessions_full` | Too many connections or viewers | The device takes no more connections (limit: {limit}). Close other viewers or systems. | slow |
| `device.fault` | Reports its own fault | The device reports a fault: {reason}. Restart it, or ask its maker. | slow |
| `device.licence` | Function needs a licence there | {function} needs a licence in the device. Add it there. | no |
| `auth.missing` | Login needed, none given | The device asks for a login. Enter user and password. | no |
| `auth.wrong_password` | Login refused | The device refused the user {user} or the password. Check both; ONVIF may need a user of its own. | careful |
| `auth.locked` | Locked after wrong tries | The device locked {user} after too many wrong sign-ins, for {minutes} min. Then try the right password. | after the lock, once |
| `auth.clock` | Login refused, clock is off | The device refused the sign-in, and its clock is off by {difference} (it says {device_time}). That is probably the reason. Set its clock. | slow |
| `auth.method` | No common, allowed way | The device only allows this way to sign in: {offered}. We do not take it, or not unencrypted. Switch on HTTPS or digest. | no |
| `auth.right_missing` | Signed in, but not allowed | {user} may not do "{asked}". It needs the right {right}. Give it in the device, or take another user. | no |
| `firmware.too_old` | Function needs a newer version | {function} needs firmware {needed}; installed is {installed}. Update the device. | no |
| `function.missing` | The model does not have it | This model has no {function}. | no |
| `stream.profile_missing` | Chosen profile is gone | The device no longer has the stream profile {profile}. It offers: {offered}. Choose one. | slow |
| `stream.address_wrong` | RTSP says not found | The device has no stream at {path}. See the maker's manual. | no |
| `stream.codec_unsupported` | We cannot take the codec | {stream} is sent as {codec}, which is not supported. Set one of these in the device: {supported}. | slow |
| `stream.size_unsupported` | Size or rate not possible | {asked} is not possible for this stream. Possible: {offered}. | no |
| `stream.encoders_full` | Refuses one more stream | The device cannot make another stream: {running} of {limit} are in use. Use fewer streams, or a smaller size. | slow |
| `stream.transport_refused` | Refuses the transport | The device does not send over {asked}. Choose {offered}. | next transport at once |
| `stream.udp_blocked` | UDP agreed, no packet came | The stream started, but its UDP packets (ports {ports}) do not arrive. Probably a firewall. TCP is tried next. | TCP at once |
| `stream.stopped` | No packets for a while | {stream} has sent nothing for {seconds} s. Last picture: {last}. | quick |
| `stream.ended` | Device ended the stream | The device ended {stream}: {reason}. | quick |
| `stream.no_key_frame` | Frames, but no key frame | {stream} arrives, but without a key frame for {seconds} s. Set a shorter GOP in the device. | asks for a key frame, then quick |
| `stream.damaged` | Many packets lost | {percent} % of the packets of {stream} are lost. Check cable and switch, or use TCP. | stays connected |
| `setting.refused` | Device refuses a value | The device refused {setting} = {value}. It says: {reason}. | no |
| `setting.out_of_range` | Outside what it offers | {setting} cannot be {value}. Allowed: {allowed}. | no |
| `setting.conflict` | Clashes with another setting | {setting} does not go together with {other}. Change that one first. | no |
| `action.refused` | PTZ, output or sound refused | The device did not carry out "{action}": {reason}. | no |
| `events.full` | No more event subscriptions | The device takes no more event receivers (limit: {limit}). Restart it to clear old ones. | slow |
| `events.lost` | Subscription ended | The device ended the events; those since {since} may be missing. | quick |
| `recordings.no_card` | No card or not ready | The device has no usable memory card: {state}. | slow |
| `discover.blocked` | Search cannot be sent | {server} cannot search in {network}: {reason}. Type the address. | no |
| `answer.not_understood` | Answer breaks the protocol or is over our size limit | The device answered "{asked}" in a way the driver does not understand: {answer}. Send us the log ({log}). | slow |
| `missing` | Server lacks the driver | {server} has no driver {driver}. Update that server. | no |
| `version` | Contract versions do not fit | The driver {driver} is made for contract {has}; this server needs {needs}. Update the driver. | no |
| `internal` | Panic or broken promise | The driver {driver} failed ({where}). This is not the device's fault. Send us the log ({log}). | quick, then slow |
| `unexpected` | Nothing above fits | "{asked}" failed in a way we do not know. The answer was: {answer}. Send us the log ({log}). | slow |

Time limits [P], [U] until tried with real devices: connect and TLS 5 s each, every other step and a silent stream 10 s, key frame twice the GOP and at least 10 s.

**Clock** [P]. Digest sign-in does not send a time. Only the older ONVIF token does, and there the driver reads the device's clock first and uses that time. So `auth.clock` is rare: the token is refused and the clock is more than 5 s off. A difference is always reported, because it spoils recordings from the card.

## 5. Seeing it work

[P] The page shows each step as waiting, running with seconds, done with what was found, or failed with its error.

| Step | Done reads, for example |
|---|---|
| `find` | 192.0.2.20 answers |
| `secure` | Encrypted, certificate remembered |
| `identify` | ONVIF, exact (Profile T) |
| `sign_in` | Signed in as vms with digest |
| `read_device` | Firmware 11.2, 1 sensor, 2 inputs, clock 3 s off |
| `read_streams` | Main 3840 x 2160 H.265, sub 640 x 360 H.264 |
| `set_up` | Sub stream created at 8 frames a second |
| `first_frame` | A picture of each stream after 0.8 s |

- [P] The device can be saved when `sign_in` is done. A missing sub stream is only a notice. A failed device can be saved too.
- [P] A reconnect shows the same steps, the next try ("again in 10 s") and a button "Try now".
- [P] **Log.** Each question at level debug (device, step, what was asked, status, duration), each change of state at info. A failure logs the code, all values and the raw answer up to 4 KB, without logins and through `scrub`. A repeated failure is logged when it changes, then once an hour with its count.

## 6. Versions

- [P] The contract has a version of its own, `major.minor`. A new optional operation, value or code raises minor. A changed meaning raises major. It is 1.0 when ONVIF, RTSP and one maker's driver run on it.
- [P] A separate driver says its version first: same major and not newer in minor is accepted, else `version`.
- [P] An unknown code is shown with its English sentence and retried `slow`.

## 7. Testing

- [P] **Simulated device**, crate `bh-sim-device`: a program that really speaks ONVIF and RTSP, plays short H.264 and H.265 files, and is told which fault to show ("clock 14 min off", "no key frame"). `cargo xtask load` uses it too.
- [P] **Conformance test**, crate `bh-driver-check`: every driver runs it against the simulator. It checks: each fault gives its code; every sentence has its values; time limits hold and cancelling ends all tasks; nothing secret is in an error or log line; frames are whole and their times rise; a huge, cut or wrong answer ends in a code, never in a panic. A driver lists the codes it cannot produce.
- [P] Answers of real devices, without addresses, serials and logins, become test files.
- **Needs a real device**: lock after wrong logins, busy and full devices, real certificates, true limits of encoders and sessions, clock behaviour, card playback, PTZ, days of running.

## 8. Milestone's framework and ours

| Point | Milestone | Ours [P] |
|---|---|---|
| Where a driver runs | Own processes, 10 devices each | Ours in the service; others in one process a driver |
| Frames | Pulled one by one | Pushed, shared uncopied |
| Changed setting | No answer | Answer for each setting |
| Errors | 3 exceptions, one sentence for all | A fixed list with step, advice, retry |
| Test | Tool with a real device | Simulator first |

## 9. Order of building

1. `bh-driver`: types, errors, sentences in English and German, translation functions. Test: every code has both texts.
2. `bh-sim-device` with RTSP only, and `bh-driver-check` with its first faults.
3. `bh-rtsp` and the RTSP driver: connect, describe, open stream. Test: conformance; a real stream address.
4. ONVIF read only: discover, probe, sign in, describe. The simulator learns ONVIF. Test: a real camera is listed correctly.
5. ONVIF streams through `bh-rtsp`; the steps of section 5 in the page. **First usable state: add a camera and see why it fails.**
6. Settings and sub stream, on many devices.
7. Events, inputs, outputs, clock.
8. Load: 300 simulated devices, half of them failing.
9. PTZ, metadata, sound; then recordings from the card.
10. Axis. The contract is corrected and becomes 1.0.
11. Drivers by other people, when somebody asks.

The small RTSP driver comes before ONVIF because ONVIF video runs over RTSP.

## 10. Questions for the owner

1. **Drivers by other people.** A: only built with us. B: separate processes later. C: separate processes from the start, for ours too. **Recommended: B.** C isolates best but delays the first camera.
2. **A camera's certificate.** Nearly all are self-signed. A: remember it silently when adding, ask only when it changes. B: a person confirms each. C: do not check. **Recommended: A.** B is a click nobody can judge.
3. **Weak sign-in.** Some older devices only take the ONVIF token or a plain password over HTTP. A: refuse. B: use the strongest way offered, mark the device "not encrypted", never send a plain password without TLS. C: allow all. **Recommended: B.**
4. **What adding may change in the camera.** A: nothing. B: only add profiles of our own (named "Blickholm") for the streams, never touch existing ones, set the clock only on a click. C: set up everything. **Recommended: B.**
5. **RTSP crate.** `retina` is made for cameras (MIT or Apache-2.0). It lacks ONVIF replay, a reorder buffer for UDP and an error type a program can read; it only gives the RTSP status [D S9]. AV1 and TLS are not named, so video would first run unencrypted, against `AGENTS.md` section 1. It brings about 17 packages of its own. A: use it, test the connection ourselves first, and offer its author a typed error. B: write our own client. **Recommended: A**, with a trial in step 3: if codes or TLS cannot be had, B.
6. **Devices to lend.** **Recommended:** first a current Axis camera with a memory card, then an inexpensive Hikvision or Dahua, then one with several sensors or PTZ.

## 11. Sources

- S1: `doc.developer.milestonesys.com/mipsdk/gettingstarted/intro_driverframework.html`
- S2: class reference, same host, `/mipsdk/DriverFrameworkhelp/`
- S3: `DemoDriver` in `github.com/milestonesys/mipsdk-samples-plugin`
- S4: `3rdPartyDriverTestToolGuide.html`, there
- S5: `forum.milestonesys.com/t/mip-driver-error-handling/14087`
- S6: ONVIF Core 26.06, access class of `GetSystemDateAndTime`
- S7: ONVIF Media2 26.06, 5.3.5 and 5.7.1
- S8: `onvif.org/profiles` and its questions on the end of Profile S
- S9: ONVIF Streaming 26.06, 5.1.1; `github.com/scottlamb/retina` (README, `src/error.rs`)

End of the guide.
