# ONVIF in full

Marks: **decided** by the owner (N = the owner's notes, see `docs\architecture.md`), **built** (it is so today), **[P]** proposed, [D] read in the source named, [U] not checked, "Not:" a rejected alternative. Names of calls and fields are ONVIF's own [D O1 to O9]. Codes are those of `drivers.md` 4, without `driver.`.

- **decided**: ONVIF in full (N30); HTTPS before HTTP, digest before basic, a key frame each second (N28); existing profiles are never touched (N27).
- **built**: for Profile T with Media2, falling back to Profile S with Media (here "Media1"). What a device can do is read from its services.

**Where it stands.** `bh-onvif` (layer 2) speaks ONVIF, `bh-driver-onvif` (layer 3) makes the driver of it.

| Built | Gap |
|---|---|
| HTTPS and HTTP; sign-in with digest, token, basic; clock; services | asking for HTTPS on another port |
| `describe` with MAC, sound, metadata, inputs, outputs, PTZ | users, uptime and heat (`health` only checks the login) |
| Streams over UDP, TCP and encrypted; sound and metadata as streams of their own; key frame on request | SRTP |
| Our own profiles, read back; settings of encoder and picture | motion region, text and mask, focus |
| Events by PullPoint: motion, tampering, input, others | a moment beside start and end |
| Outputs, PTZ with presets | storing presets and home |
| Clock: read, and set when no NTP is on | the NTP server |
| Search in the network and in an address range | |
| | **talk**, **memory card** |

What the recording server calls of it today: `drivers.md` 3.

## 1. Functions and calls

**Profile**: a letter means the profile demands it of a device, `(T)` only when the device has the function. **Service** "Media" is Media2, else Media1. **Contract**: the call of `drivers.md` 3 it serves. "Missing": `describe` leaves the part out and lists it with `function.missing`. The tables name every call we want; those of a gap above are not in the code.

### Device, clock, health

| Function | Calls | Service | Profile | Contract | When the device lacks it |
|---|---|---|---|---|---|
| Is it ONVIF, its clock | `GetSystemDateAndTime`, without login | Device | S, T | probe, clock (read) | no SOAP answer: `protocol.other` |
| Its services | `GetServices` with `IncludeCapability`; else `GetCapabilities` | Device | T; S has the second | connect | both fail: `answer.not_understood` |
| Ways to sign in | `GetServiceCapabilities` (`HttpDigest`, `UsernameToken`) | Device | T | connect | the 401 or 400 says it (section 2) |
| Model, firmware, serial | `GetDeviceInformation` | Device | S, T | describe, firmware | fields stay "not known" |
| MAC | `GetNetworkInterfaces`: `Info`, `HwAddress` | Device | S, T | describe | "not known" |
| Is HTTPS on, which port | `GetNetworkProtocols`, gap | Device | S, T | connect | warning without this reason |
| Set the clock | `SetSystemDateAndTime`; gap: `GetNTP`, `SetNTP` | Device | S, T; (T) | clock (set) | missing |
| Users | `GetUsers`, `CreateUsers`, `SetUser` | Device | S, T | none yet | gap; over HTTPS only, the password is in the text |
| Uptime, heat, card fault | gap: events `tns1:Monitoring/OperatingTime/LastReboot`, `tns1:Monitoring/EnvironmentalConditions/Temperature`, `tns1:Device/HardwareFailure/StorageFailure` | Events | none | health | "not known" |

- **built**: with NTP on, setting the clock is refused (`setting.conflict`); time zone and daylight setting are left alone.
- [P] Not: firmware updates, factory reset, network settings and certificates through ONVIF; the camera's own page does them.

### Media, picture, control

| Function | Calls | Service | Profile | Contract | When the device lacks it |
|---|---|---|---|---|---|
| Sensors | from the profiles; not asked: `GetVideoSources` | Media | S, T | describe | |
| Streams | `GetProfiles` (Media2: `Type` = `All`) | Media | S, T | describe | none: `stream.profile_missing` |
| Own profiles | section 3 | Media | S, T | create profiles | `stream.profile_not_created` |
| Encoder settings | `GetVideoEncoderConfigurationOptions`, `SetVideoEncoderConfiguration` | Media | S, T | read, change settings | `setting.refused`, `setting.out_of_range` |
| Address of a stream | `GetStreamUri` | Media | S, T | prepare | `stream.transport_refused`, next way |
| Key frame | `SetSynchronizationPoint` with the profile | Media | T | start, key frame | next way of `drivers.md` 3, then `stream.key_frame_unsupported` |
| Sound in | `GetAudioSourceConfigurations`, `GetAudioEncoderConfigurations`, options, set | Media | (S), (T) | describe, prepare | missing |
| Sound out | `GetAudioOutputConfigurations`, `GetAudioDecoderConfigurations`, options; RTSP backchannel | Media2, Streaming | (T) | talk | missing; RTSP 551 the same |
| Metadata | `GetMetadataConfigurations`, options, set | Media | S, T, M | describe, prepare | missing |
| Picture | `GetImagingSettings`, `GetOptions`, `SetImagingSettings`; focus: `GetMoveOptions`, `Move`, `Stop` | Imaging | T; focus (T) | read, change settings | those settings are not listed |
| Text, mask in the picture | gap: `Get`, `Create`, `Set`, `Delete` with `OSD`, `Mask`, options | Media2 | T; mask: none | none yet | mask: ours when shown (N29) |
| Motion region, sensitivity | gap: `GetSupportedRules`, `GetRules`, `GetRuleOptions`, `ModifyRules` | Analytics | (T) | change settings | our own motion layer |
| PTZ | `ContinuousMove`, `AbsoluteMove`, `Stop`, `GetStatus`, `GetPresets`, `GotoPreset`, `GotoHomePosition` | PTZ | (T) | PTZ | missing; refused: `action.refused` |
| Outputs | `GetRelayOutputs`, `SetRelayOutputState` | Device IO, else Device | (S), (T) | output | missing |
| Inputs | `GetDigitalInputs` | Device IO | (T) | describe, events | from the topics of the events |
| Events | section 4 | Events | S, T | events | `events.full`, `events.lost` |
| Card | `FindRecordings`, `GetRecordingSearchResults`, `FindEvents`, `GetEventSearchResults`, `EndSearch`; `GetReplayUri` | Search, Replay | G | recordings | missing; nothing recorded: `recordings.no_card` |

- **PTZ**, **built**: every call names a profile that has the PTZ configuration. The generic spaces are the contract's ranges [D O4]. `drive` sends a `Timeout`, and whoever drives asks again, so a camera stops when we vanish; on `ter:TimeoutNotSupported` without it. The position comes from `GetStatus`.
- **Picture**, **built**: we send only what changed plus the parts of the same group as read, then read again: another value is "done with another value".
- [P] **Card.** `RecordingInformation` gives the first and last time; the gaps come from `FindEvents` on `tns1:RecordingHistory/Track/State`. Playing is RTSP with `Require: onvif-replay`, `Range: clock=...`, `Rate-Control: no`; the recorded time is in the RTP header extension 0xABAC [D O3]. These are the device's times: its clock is read, and the server shifts them.
- Not: `GetSnapshotUri`. Pictures come from frames we have (N29).

### Answers that are faults

**built** (`fault`). A SOAP fault in the body counts before the HTTP status. The innermost known subcode decides:

| Subcode | Code |
|---|---|
| `ter:NotAuthorized`, 401 | before the first success `auth.wrong_password`; after it `auth.right_missing` |
| `ter:ActionNotSupported`, `ter:UnknownAction` | `function.missing` |
| `ter:NoProfile` | `stream.profile_missing` |
| `ter:MaxNVTProfiles`, `ter:ConfigurationConflict`, `ter:NoConfig` while making a profile | `stream.profile_not_created` |
| `ter:ConfigModify`, `ter:SettingsInvalid`, `ter:InvalidArgVal` for a setting | `setting.refused` |
| `ter:InvalidStreamSetup`, `ter:TLSNotConfigured` | `stream.transport_refused`, next way |
| `ter:OperationProhibited`, `ter:Action` | setting: `setting.refused`; PTZ, output, sound: `action.refused`; else `device.fault` |
| `ter:OutofMemory` | `device.busy` |
| `ter:CriticalError` | `device.fault` |
| all others | `unexpected`, with the subcode |

**Rights** [D O1, Default Access Policy]: reading needs the level `User`; making profiles, asking for a key frame, moving and switching need `Operator` (class ACTUATE); clock and users need `Administrator`. [P] That level is the `right` in `auth.right_missing`, and the page asks for an `Operator` at least.

## 2. Signing in

**built** (`bh-soap`: `time`; `bh-onvif`: `judge`, `sign`, `token`; `bh-driver-onvif`: `connect`):

1. **Clock**: `GetSystemDateAndTime`, without a login.
2. **What is offered**: `GetDeviceInformation` without a login. A 401 names digest or basic; a fault `ter:NotAuthorized` is a device that knows only the token [D O1]. So the way is known before a password is sent. When only basic is offered, `GetServiceCapabilities` says whether it takes the token.
3. **Sign in** the strongest way offered: HTTP digest (SHA-256 before MD5), then the token, then basic. Never two in one question. Weaker than last time: `auth.weaker`.
4. Warnings: `open.control` over HTTP, `open.video` when the video is open, `open.password` with basic over HTTP.

- **HTTPS**, **built**: without a given port 443 is tried first, else HTTP with the notice; port 80 means HTTP. The certificate is remembered or compared (`drivers.md` 3). [P] `GetNetworkProtocols` says whether it is on at another port.
- **The token** (WS-UsernameToken): digest = Base64(SHA-1(nonce + created + password)), over the raw bytes of the nonce [D O10]; a new nonce for each question; `Created` follows the device's clock, so a wrong clock does no harm. After a refusal the clock is read again: when it moved by more than 5 s, one more try. Profile S demands this token, Profile T digest [D O7, O8].
- Digest keeps its nonce and counts up; `stale=true` is a new nonce, not a refusal.
- **Addresses from the device are not trusted.** We take path, query and port; the host is always the one a person typed. So no camera can send our login to another machine, and address translation does no harm.

**The socket**, **built** (`bh-onvif`, `http`; HTTP as text: `bh-soap`, `http`): `bh-onvif` has its own small HTTP/1.1 client over TCP or TLS, one POST per connection, 32 KB of head, 2 MB of answer. Not: `bh-http` with a trait between them; it is made for our own servers.

## 3. Media

**Media2 first**, **built**. `GetServices` lists it: Media2 for everything. Else, or when its `GetProfiles` fails, Media1 for the whole device. Not: a mix. Media1 knows no H.265.

### Our own profiles (**built**: `own`, `encoder`)

| Step | Media2 | Media1 |
|---|---|---|
| 1. Read all | `GetProfiles` with `All` | `GetProfiles` |
| 2. Ours from before, by name `Blickholm <n> large`, `small` | use again; codec and key frame distance are brought up to what is wanted | the same |
| 3. Make | `CreateProfile` with the `VideoSource` configuration | `CreateProfile`, `AddVideoSourceConfiguration` |
| 4. A free encoder | `GetVideoEncoderConfigurations` with our profile; free = in no other profile, read again now | `GetCompatibleVideoEncoderConfigurations`; the same rule |
| 5. What it can | `GetVideoEncoderConfigurationOptions` | the same name |
| 6. Set, then add | `SetVideoEncoderConfiguration`, `AddConfiguration` | `SetVideoEncoderConfiguration`, `AddVideoEncoderConfiguration` |
| 7. Read back | the configuration by its token | the same |

- No call makes an encoder configuration; the device has them, and profiles share them [D O2]. So a free one is the condition, at most 8 are asked. How many run at once is not asked: cameras promise less than they do. A setting of a stream of ours that shares its encoder with a profile of the camera is refused (`setting.refused`).
- When a step fails, `DeleteProfile` removes what this call made and only that; the answer is `stream.profile_not_created` with the device's reason and the existing streams.
- **Values.** Without a wish: H.264 for both, because every browser plays it, else H.265; the largest size, and the one nearest to 640 wide with the same shape; 25 pictures a second. The recording server makes them once, when a device is added, and later applies the wishes for a stream to them, never to the camera's own (`drivers.md` 3).
- **Key frame each second** (N28): `GovLength` is the rate read back in step 7; `DynamicGov` = false where it exists.

### The address and the way

| Our transport | Media2 `Protocol` | Media1 `StreamSetup` | Note |
|---|---|---|---|
| `Https` | `RtspOverHttp`, asked over HTTPS | `RTP-Unicast`, `HTTP` | demanded of every device with TLS [D O3]; two connections for a stream |
| `Tls` | `RtspsUnicast` | none | only when the encoder lists `NONE` under `SecureStreamingProtocolAlgorithms`; else the device sends SRTP |
| `Tcp` | `RTSP` | `RTP-Unicast`, `RTSP` | only recommended to devices |
| `Udp` | `RtspUnicast` | `RTP-Unicast`, `UDP` | demanded |

- **decided** (N31): `Udp` is the default; the others are the stream's setting. `secure` tries `Tls` on 322 and `Https` on the web port by itself and takes no open way (**built**). Not: SRTP, multicast, WebSocket.
- The RTSP login is asked for at the RTSP level, also in the tunnel [D O1].

### Sound

- **In**, **built** as a stream of its own, `microphone:`; recorded when a rule wants it, not yet played. `bh-media` has no G.726: AAC or G.711 is needed, else `stream.codec_unsupported` for the sound only.
- [P] **Out** (talk), gap: a session of its own, open only while somebody speaks. The profile holds `AudioOutput` and `AudioDecoder`; `DESCRIBE`, `SETUP` and `PLAY` carry `Require: www.onvif.org/ver20/backchannel`; the track towards the device is marked `a=sendonly`; packets go after the answer to `PLAY` [D O3]. Every device with a backchannel takes G.711 u-law [D O8]. Half duplex needs `SendPrimacy` in the output configuration [D O2].

### Metadata

One RTP track, type `vnd.onvif.metadata`, carries XML documents with the root `tt:MetadataStream`; the marker bit ends one [D O3]. In it: `VideoAnalytics` (a `Frame` with `UtcTime` and `Object`s: `ObjectId`, `Appearance` with box, class, plate), `PTZ` (`PTZStatus`), `Event`.

- **built** as a stream of its own, `metadata:`, one a sensor; recorded, but nothing reads the documents yet. With our two profiles the driver makes a third, `Blickholm <n> metadata`: the video source and a free metadata configuration with analytics and events. [P] Boxes are scaled by `Transformation`, then mapped to our schema (`layers.md`).
- **Time**: `UtcTime` is the camera's clock, and the RTP time has no meaning here [D O3]. [P] The sender reports of the video track use the same clock, so an object finds its picture through them.

## 4. Events and outputs

**built** (`bh-onvif`: `events`, `topics`, `subscription`; `bh-driver-onvif`: `events`, `relays`). Nothing stores or uses events yet.

- **PullPoint** is the only way: the device answers, it never calls us. Not: `Subscribe` with `Notify`, an open port on our side.

| Moment | What we do |
|---|---|
| Begin | `GetEventProperties` (which topics exist), then `CreatePullPointSubscription`, `InitialTerminationTime` PT60S, `Filter` with the topics we use in the dialect `ConcreteSet`; refused filter: again without |
| Present state | the device reports each property first with `PropertyOperation` = `Initialized`: `present` = true |
| Running | `PullMessages` with `Timeout` PT20S, `MessageLimit` 100, the next at once; our limit is 30 s. A fault with `MaxTimeout`: that value |
| Staying alive | each `PullMessages` prolongs it. `Renew` only when `TerminationTime` does not move and less than 30 s are left; newer devices need not know it [D O1, Renew] |
| End | `Unsubscribe` |
| Loss | a new subscription; after 3 short failures `events.lost`. Its `Initialized` states make up for a missed end |
| No place | the create call fails and `MaxPullPoints` is reached or not known: `events.full` |

- The questions go to `SubscriptionReference`, with its `ReferenceParameters` in the header.
- A topic is compared by namespace and path, not by prefix.

| Kind | Topics, first that exists | Source | Value |
|---|---|---|---|
| Motion | `tns1:VideoSource/MotionAlarm` (T demands it); `tns1:RuleEngine/MotionRegionDetector/Motion`; `tns1:RuleEngine/CellMotionDetector/Motion` | `Source`; `VideoSource`; `VideoSourceConfigurationToken` | `State`; `State`; `IsMotion` |
| Tampering | `tns1:VideoSource/` `GlobalSceneChange`, `ImageTooDark`, `ImageTooBright`, `ImageTooBlurry`, each with `/ImagingService` or `/AnalyticsService`; `tns1:VideoSource/SignalLoss` | `Source` or `VideoSource` | `State` |
| Input | `tns1:Device/Trigger/DigitalInput` | `InputToken` | `LogicalState` true, false |
| Output changed | `tns1:Device/Trigger/Relay` | `RelayToken` | `LogicalState` `active`, `inactive` |
| Others | all else the device lists, by choice | all items | the first boolean; without one a moment |

- One motion topic for a sensor, never two, so no motion counts twice. All kinds of tampering are one for us. Our clock gives the time (N29).
- The Axis P3265-V of the first trial offers **no** motion topic [M, `docs\architecture.md` 4]. What a device offers and what is missing is reported.
- An input reports the circuit (closed = true) or the active state, depending on the device [D O5].

**Outputs**: `GetRelayOutputs` gives `Mode`, `DelayTime`, `IdleState`. Bistable: on, off, and a pulse as on, wait, off, the off tried 5 times. Monostable: a pulse is one `active` and lasts `DelayTime`; "on" is `action.refused` with the reason. We never change `Mode`. No call reads the state; it comes as an event.

## 5. Finding devices

**built** (`bh-soap`: `discovery`; `bh-onvif`: `search`; `bh-driver-onvif`: `range`).

- **WS-Discovery**: a `Probe` over UDP to 239.255.255.250, port 3702, for `dn:NetworkVideoTransmitter` (Profile S) and `tds:Device` (Core), sent more than once. IPv4 only.
- One row for each sender's address and HTTP port, then the search ends at 500. Name and model come from the scopes `onvif://www.onvif.org/name/` and `/hardware/`. The address is always the sender's, path and port from `XAddrs`, so nobody points us elsewhere.
- It goes out from the given address of the server; with `0.0.0.0` from each of its IPv4 addresses (not loopback, not link-local, at most 16) at once, and the answers are merged. On Windows, that a socket bound to an address sends to the group through that network is [U].
- `discover.blocked` only when sending fails in every network; silence is "nothing found". In an address range (at most 4,096) each one is asked `GetSystemDateAndTime`, 128 at once.

## 6. XML

**decided** (N30): a small, well-used parser crate is fine. **built**: `roxmltree`, in `bh-soap` only, default features off. Our answers are small and complete, and over a tree each reader is a few plain lines. It refuses DTD. A document that is not well formed is `answer.not_understood`. Not: `quick-xml`, faster with seven times the code; the way out if metadata proves too slow [U].

**Before the parser**, a guard of our own (`guard`), one pass over the bytes: depth 64; one tag 64 KB and 256 attributes, because the check for doubles is quadratic; 1,024 attributes in all open tags; no DTD, no UTF-16. What passes a limit is refused. We accept no compression.

**Requests** are templates of our own (`write`, `soap`): a function per call takes typed values. One function writes every value, escapes `& < > " '` and drops what XML 1.0 forbids.

## 7. Testing

- **built**: tests against invented answers and an invented camera in both crates, broken and hostile ones included.
- [P] As a simulated device (`drivers.md` 6). Kinds: Profile T, Profile S with the token only, no free encoder, two sensors.
- **Faults**: clock 14 min off, no clock; 401, basic only, `stale`; a right missing; `MaxNVTProfiles`; a value changed on the quiet; a foreign host in `XAddr`; a subscription that dies, is full or refuses the filter; a fault with status 200; an undeclared prefix; an answer cut, endless, 10,000 deep, with a DTD, with 100,000 attributes, one byte a second.

## 8. What comes next

| Step [P] | Needs |
|---|---|
| Events used by the recording server | `drivers.md` 7 |
| A moment beside start and end; presets; users | contract |
| Talk | contract; `bh-rtsp` sends a track |
| Card, to fill gaps | failover step of `order.md` |
| Motion region, mask, text, focus | contract |

**Against the real camera**: `drivers.md` 6. One test changes something, and only when asked for: it makes our two profiles and leaves them. Never by itself: a second wrong password, outputs, PTZ, clock, users.

## 9. Sources

ONVIF 26.12, `github.com/onvif/specs` (`doc\`, `wsdl\`):

- O1 Core: Authentication over HTTP and HTTPS; Username token profile; Generic faults; Default Access Policy; Real-time Pull-Point Notification Interface; Renew; Property Events; Topic Filter
- O2 Media2: CreateProfile; GetVideoEncoderInstances; GetStreamUri; Audio channel modes; Metadata Configuration. Media: GetStreamUri
- O3 Streaming: RTP for Metadata stream; Secure RTSPS; Back channel connection; Playback; SRTP
- O4 PTZ: Predefined PTZ Spaces. O5 Device IO: Relay Outputs; Events. O6 Imaging: Events. Analytics: Motion detection. Recording Search
- O7 Profile S 1.3. O8 Profile T 1.0. O9 Profile G 1.1, Profile M 1.1
- O10 OASIS UsernameToken Profile 1.1; WS-Discovery, April 2005 (2.4)

End of the guide.
