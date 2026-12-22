# ONVIF in full

Marks: **decided** by the owner (N = the owner's notes, see `docs\architecture.md`), **[P]** proposed, [D] read in the source named, [U] not checked, "Not:" a rejected alternative. Names of calls and fields are ONVIF's own [D O1 to O9]. Codes are those of `drivers.md` 4, without `driver.`.

- **decided**: ONVIF in full (N30); HTTPS before HTTP, digest before basic, a key frame each second (N28); existing profiles are never touched (N27).
- [P] We build for Profile T with Media2 and fall back to Profile S with Media (here "Media1"). What a device can do is read from its services.

## 1. Functions and calls

**Profile**: a letter means the profile demands it of a device, `(T)` only when the device has the function. **Service** "Media" is Media2, else Media1. **Contract**: the call of `drivers.md` 3 it serves. "Missing": `describe` leaves the part out and lists it with `function.missing`.

### Device, clock, health

| Function | Calls | Service | Profile | Contract | When the device lacks it |
|---|---|---|---|---|---|
| Is it ONVIF, its clock | `GetSystemDateAndTime`, without login | Device | S, T | probe, clock (read) | no SOAP answer: `protocol.other` |
| Its services | `GetServices` with `IncludeCapability`; else `GetCapabilities` | Device | T; S has the second | connect | both fail: `answer.not_understood` |
| Ways to sign in | `GetServiceCapabilities` (`HttpDigest`, `UsernameToken`) | Device | T | connect | the 401 or 400 says it (section 2) |
| Model, firmware, serial | `GetDeviceInformation` | Device | S, T | describe, firmware | fields stay "not known" |
| MAC | `GetNetworkInterfaces`: `Info`, `HwAddress` | Device | S, T | describe | "not known" |
| Is HTTPS on, which port | `GetNetworkProtocols` | Device | S, T | connect | warning without this reason |
| Set the clock | `SetSystemDateAndTime`; `GetNTP`, `SetNTP` | Device | S, T; (T) | clock (set) | missing |
| Users | `GetUsers`, `CreateUsers`, `SetUser` | Device | S, T | none yet (section 7) | later; over HTTPS only, the password is in the text |
| Uptime, heat, card fault | events `tns1:Monitoring/OperatingTime/LastReboot`, `tns1:Monitoring/EnvironmentalConditions/Temperature`, `tns1:Device/HardwareFailure/StorageFailure` | Events | none | health | "not known" |

- [P] Setting the clock sends time zone and daylight setting back as read; with NTP, the page offers the NTP server.
- [P] Not: firmware updates, factory reset, network settings and certificates through ONVIF; the camera's own page does them.

### Media, picture, control

| Function | Calls | Service | Profile | Contract | When the device lacks it |
|---|---|---|---|---|---|
| Sensors | `GetVideoSources`, `GetVideoSourceConfigurations` | Device IO, Media | S, T | describe | from the profiles |
| Streams | `GetProfiles` (Media2: `Type` = `All`) | Media | S, T | describe | none: `stream.profile_missing` |
| Own profiles | section 3 | Media | S, T | create profiles | `stream.profile_not_created` |
| Encoder settings | `GetVideoEncoderConfigurationOptions`, `SetVideoEncoderConfiguration` | Media | S, T | read, change settings | `setting.refused`, `setting.out_of_range` |
| Address of a stream | `GetStreamUri` | Media | S, T | prepare | `stream.transport_refused`, next way |
| Key frame | `SetSynchronizationPoint` with the profile | Media | T | start, key frame | next way of `drivers.md` 3, then `stream.key_frame_unsupported` |
| Sound in | `GetAudioSourceConfigurations`, `GetAudioEncoderConfigurations`, options, set | Media | (S), (T) | describe, prepare | missing |
| Sound out | `GetAudioOutputConfigurations`, `GetAudioDecoderConfigurations`, options; RTSP backchannel | Media2, Streaming | (T) | talk | missing; RTSP 551 the same |
| Metadata | `GetMetadataConfigurations`, options, set | Media | S, T, M | none yet (section 7) | missing |
| Picture | `GetImagingSettings`, `GetOptions`, `SetImagingSettings`; focus: `GetMoveOptions`, `Move`, `Stop` | Imaging | T; focus (T) | read, change settings | those settings are not listed |
| Text, mask in the picture | `Get`, `Create`, `Set`, `Delete` with `OSD`, `Mask` (`GetOSDs`, `GetMasks`), options | Media2 | T; mask: none | none yet | mask: ours when shown (N29) |
| Motion region, sensitivity | `GetSupportedRules`, `GetRules`, `GetRuleOptions`, `ModifyRules` | Analytics | (T) | change settings | our own motion layer |
| PTZ | `GetNodes`, `GetCompatibleConfigurations`, `ContinuousMove`, `AbsoluteMove`, `Stop`, `GetStatus`, `GetPresets`, `GotoPreset`, `GotoHomePosition` | PTZ | (T) | PTZ | missing; refused: `action.refused` |
| Outputs | `GetRelayOutputs`, `SetRelayOutputState` | Device IO, else Device | (S), (T) | output | missing |
| Inputs | `GetDigitalInputs` | Device IO | (T) | describe, events | from the topics of the events |
| Events | section 4 | Events | S, T | events | `events.full`, `events.lost` |
| Card | `FindRecordings`, `GetRecordingSearchResults`, `FindEvents`, `GetEventSearchResults`, `EndSearch`; `GetReplayUri` | Search, Replay | G | recordings | missing; nothing recorded: `recordings.no_card` |

- [P] **PTZ.** Our large profile gets the PTZ configuration, because every PTZ call names a profile. The generic spaces are the contract's ranges [D O4]. `drive` sends a `Timeout` of 5 s and the recording server repeats it every 2 s, so a camera stops when we vanish; on `ter:TimeoutNotSupported` without it. The position comes from `GetStatus`.
- [P] **Picture.** We send only what changed plus the parts of the same group as read, then read again: another value is "done with another value". That a device keeps what was left out is [U].
- [P] **Card.** `RecordingInformation` gives the first and last time; the gaps come from `FindEvents` on `tns1:RecordingHistory/Track/State` (`IsDataPresent`). Playing is RTSP with `Require: onvif-replay`, `Range: clock=...`, `Rate-Control: no`; the recorded time is in the RTP header extension 0xABAC [D O3]. These are the device's times: its clock is read, and the server shifts them. Which recording belongs to which stream is [U].
- [P] Not: `GetSnapshotUri`. Pictures come from frames we have (N29).

### Answers that are faults

[P] A SOAP fault in the body counts before the HTTP status. The innermost known subcode decides:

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

**[P]** The steps, each done once:

1. **HTTPS** on 443, then HTTP on 80; a typed port gets both, HTTPS first. The certificate is remembered or compared (`tls.changed`).
2. **Clock**: `GetSystemDateAndTime`. Anybody may read it. A device that wants a login even here is asked again after step 4.
3. **What is offered**: one question that needs a login, sent without one. A 401 with `WWW-Authenticate` names digest or basic. HTTP 400 with the fault `ter:NotAuthorized` is a device that knows only the token [D O1, Authentication over HTTP and HTTPS]. So the way is known before a password is sent.
4. **Sign in** the strongest way offered: HTTP digest (SHA-256 before MD5), then the token, then basic. Never two in one question: ONVIF advises against it.
5. Over HTTP, `GetNetworkProtocols` is read: when HTTPS is on at another port, start again there. When it is off, warning `open.control` with that reason; basic over HTTP also `open.password`.

- **The token** (WS-UsernameToken): `Username`, `Password` of type `PasswordDigest`, `Nonce`, `Created`. Digest = Base64(SHA-1(nonce + created + password)), over the raw bytes of the nonce [D O10]. `ring` has SHA-1. A new nonce of 16 random bytes for each question; `Created` is our clock plus the difference. Profile S demands this token, Profile T digest [D O7, O8]. Whether Axis needs a separate ONVIF user is [U].
- [P] **Clock.** Because `Created` follows the device's clock, a wrong clock does no harm. After a refusal the clock is read again: when it moved by more than 5 s since step 2, one more try. `auth.clock` is left for a device whose clock could not be read or has no `UTCDateTime`; everything else is `auth.wrong_password`. Not: "refused and clock off"; it would hide a wrong password.
- [P] Digest keeps its nonce and counts up; a 401 with `stale=true` is a new nonce, not a refusal.
- [P] **Addresses from the device are not trusted.** From `XAddr`, a subscription, `GetStreamUri` or `GetReplayUri` we take path, query and port; the host is always the one a person typed, and HTTPS is never left for HTTP. So no camera can send our login to another machine, and address translation does no harm.

## 3. Media

**[P] Media2 first.** `GetServices` lists `http://www.onvif.org/ver20/media/wsdl`: Media2 for everything. Else, or when its `GetProfiles` fails, Media1 for the whole device. Not: a mix; that tokens are the same in both is [U]. Media1 knows no H.265.

### Our own profiles

| Step | Media2 | Media1 |
|---|---|---|
| 1. Read all | `GetProfiles` with `All` | `GetProfiles` |
| 2. Ours from before, by name `Blickholm <n> large`, `small` | use again | the same |
| 3. Encoders the sensor can run at once | `GetVideoEncoderInstances` | `GetGuaranteedNumberOfVideoEncoderInstances` |
| 4. Make | `CreateProfile` with the `VideoSource` configuration | `CreateProfile`, `AddVideoSourceConfiguration` |
| 5. A free encoder | `GetVideoEncoderConfigurations` with our profile; free = in no profile of step 1 | `GetCompatibleVideoEncoderConfigurations`; the same rule |
| 6. What it can | `GetVideoEncoderConfigurationOptions` | the same name |
| 7. Set, then add | `SetVideoEncoderConfiguration`, `AddConfiguration` | `SetVideoEncoderConfiguration`, `AddVideoEncoderConfiguration` |
| 8. Read back | the configuration by its token | the same |

- No call makes an encoder configuration; the device has them, and profiles share them [D O2]. [P] So a free one is the condition. `UseCount` is deprecated in Media2, so we count ourselves. A device may add one with a new profile [U], so step 5 comes after step 4.
- [P] When a step fails, `DeleteProfile` removes what this call made and only that; the answer is `stream.profile_not_created` with the device's reason and the existing streams.
- [P] **Values.** Codec by the caller's wish; without one, large H.265 where offered, small H.264. Sizes from `ResolutionsAvailable`: the largest, and the one nearest to 640 wide with the same shape. Rate from `FrameRatesSupported`.
- **Key frame each second** (N28): `GovLength` counts frames, so it is the rate read back in step 8, within `GovLengthRange`; `DynamicGov` = false where it exists. The warning `stream.key_frames_far` is `GovLength` (or `MaxGovLength` with `DynamicGov`) divided by the rate, over 4 s. Whether Axis shows Zipstream as `DynamicGov` is [U].

### The address and the way

| Our transport | Media2 `Protocol` | Media1 `StreamSetup` | Note |
|---|---|---|---|
| `Https` | `RtspOverHttp`, asked over HTTPS | `RTP-Unicast`, `HTTP` | demanded of every device with TLS [D O3]; two connections for a stream |
| `Tls` | `RtspsUnicast` | none | only when the encoder lists `NONE` under `SecureStreamingProtocolAlgorithms`; else the device sends SRTP |
| `Tcp` | `RTSP` | `RTP-Unicast`, `RTSP` | only recommended to devices |
| `Udp` | `RtspUnicast` | `RTP-Unicast`, `UDP` | demanded |

- [P] The order for ONVIF is that of the table. When the first two fail: `Tcp` and the warning `open.video`. Not: SRTP, multicast, WebSocket.
- The RTSP login is asked for at the RTSP level, also in the tunnel [D O1]. The address stays valid [D O2]; it is asked for again only after a 404.

### Sound

- [P] **In**: our large profile gets `AudioSource` and `AudioEncoder`. Names in Media2: `PCMU`, `G726`, `MP4A-LATM`, `mpeg4-generic`; the two for AAC are packed differently. `bh-media` has no G.726: when a free encoder offers AAC or G.711 we set it, else `stream.codec_unsupported` for the sound only, the picture goes on.
- [P] **Out** (backchannel): a session of its own, open only while somebody speaks. The profile holds `AudioOutput` and `AudioDecoder`; `DESCRIBE`, `SETUP` and `PLAY` carry `Require: www.onvif.org/ver20/backchannel`; the track towards the device is marked `a=sendonly`; packets go after the answer to `PLAY` [D O3]. Every device with a backchannel takes G.711 u-law [D O8]. That track alone, without video, is [U]. Half duplex needs `SendPrimacy` in the output configuration [D O2].

### Metadata

One RTP track, type `vnd.onvif.metadata`, carries XML documents with the root `tt:MetadataStream`; the marker bit ends one [D O3]. In it: `VideoAnalytics` (a `Frame` with `UtcTime` and `Object`s: `ObjectId`, `Appearance` with box, class, plate), `PTZ` (`PTZStatus`), `Event`.

- [P] A profile of its own (video source, analytics, metadata, no encoder), pulled only while a layer uses it. `Analytics` = true, `PTZStatus` where offered, no `Events`: those come once, through section 4. No `CompressionType`: neither gzip nor EXI. A free metadata configuration is needed, as for encoders. Boxes are scaled by `Transformation`, then mapped to our schema (`layers.md`).
- **Time**: `UtcTime` is the camera's clock, and the RTP time has no meaning here [D O3]. [P] The sender reports of the video track use the same clock, so an object finds its picture through them.

## 4. Events and outputs

- [P] **PullPoint** is the only way: the device answers, it never calls us. Not: `Subscribe` with `Notify`, an open port on our side.

| Moment | What we do |
|---|---|
| Begin | `GetEventProperties` (which topics exist), then `CreatePullPointSubscription`, `InitialTerminationTime` PT60S, `Filter` with the topics we use in the dialect `ConcreteSet`; refused filter: again without |
| Present state | the device reports each property first with `PropertyOperation` = `Initialized`: `present` = true |
| Running | `PullMessages` with `Timeout` PT20S, `MessageLimit` 100, the next at once; our limit is 30 s. A fault with `MaxTimeout`: that value |
| Staying alive | each `PullMessages` prolongs it. `Renew` only when `TerminationTime` does not move and less than 30 s are left; newer devices need not know it [D O1, Renew] |
| End | `Unsubscribe`, 2 s |
| Loss | `events.lost` with the time of the last answer; a new subscription. Its `Initialized` states make up for a missed end |
| No place | the create call fails and `MaxPullPoints` is reached or not known: `events.full` |

- [P] The questions go to `SubscriptionReference`, with its `ReferenceParameters` in the header, over a connection of their own, so a key frame never waits behind them.
- [P] A topic is compared by namespace and path, not by prefix.

| Kind | Topics, first that exists | Source | Value |
|---|---|---|---|
| Motion | `tns1:VideoSource/MotionAlarm` (T demands it); `tns1:RuleEngine/MotionRegionDetector/Motion`; `tns1:RuleEngine/CellMotionDetector/Motion` | `Source`; `VideoSource`; `VideoSourceConfigurationToken` | `State`; `State`; `IsMotion` |
| Tampering | `tns1:VideoSource/` `GlobalSceneChange`, `ImageTooDark`, `ImageTooBright`, `ImageTooBlurry`, each with `/ImagingService` or `/AnalyticsService`; `tns1:VideoSource/SignalLoss` | `Source` or `VideoSource` | `State` |
| Input | `tns1:Device/Trigger/DigitalInput` | `InputToken` | `LogicalState` true, false |
| Output changed | `tns1:Device/Trigger/Relay` | `RelayToken` | `LogicalState` `active`, `inactive` |
| Others | all else the device lists, by choice | all items | the first boolean; without one a moment |

- [P] One motion topic for a sensor, never two, so no motion counts twice. Motion lasts while one rule of it is true. All kinds of tampering are one for us. Our clock gives the time (N29).
- Whether Axis reports motion without an application set up in the camera is [U]. Without a topic the page says so.
- An input reports the circuit (closed = true) or the active state, depending on the device [D O5]; our model has its normal state for that.

**Outputs** [P]: `GetRelayOutputs` gives `Mode`, `DelayTime`, `IdleState`. Bistable: on, off, and a pulse as on, wait, off, the off repeated until it is done. Monostable: a pulse is one `active` and lasts `DelayTime`; "on" is `action.refused` with the reason. We never change `Mode`. No call reads the state; it comes as an event.

## 5. Finding devices

- [P] **WS-Discovery**: a `Probe` over UDP to 239.255.255.250, port 3702, from each IPv4 address of the server, with TTL 1; two probes, for `dn:NetworkVideoTransmitter` (Profile S) and `tds:Device` (Core), each sent twice within half a second; answers are collected for 3 s at the port we sent from. IPv4 only; IPv6 in `XAddrs` is ignored.
- [P] One row for each endpoint address. Name and model come from the scopes `onvif://www.onvif.org/name/` and `/hardware/`. The address is always the sender's, path and port from `XAddrs`, so nobody points us elsewhere.
- [P] Limits: 64 KB a datagram, 4,096 devices, 32 answers from one sender; more are dropped.
- `discover.blocked` only when sending fails; silence is "nothing found". In an address range each one is asked `GetSystemDateAndTime` on 443 and 80, 64 at once.

## 6. XML

**decided** (N30): a small, well-used parser crate is fine. Candidates, 22 December 2026 [D O11]:

| | `roxmltree` 0.21.3 | `quick-xml` 0.43.0 | `xmlparser` 0.13.6 |
|---|---|---|---|
| Kind | read-only tree | pull, writes too | tokens only |
| Licence | MIT or Apache-2.0 | MIT | MIT or Apache-2.0 |
| Brings | `memchr` (in our lock file) | `memchr` | nothing |
| Lines in `src` | 5,400 | 37,300 | 2,100 |
| Namespaces | resolved, also for text (`lookup_namespace_uri`) | own reader for it | none |
| Hostile input | refuses DTD by default, `nodes_limit`, `unsafe` forbidden; deep nesting overflowed the stack until 0.21.2 | two reported ways to exhaust it, mended in 0.41.0 | the user's task |
| Last release | 11 December 2026 | 20 December 2026: under our 7 days | 2023 |

**[P] `roxmltree`, at least 0.21.3, default features off.** Our answers are small and complete, and over a tree each reader is a few plain lines, not a state machine for each of 60 answers. Topics need the namespace of a prefix inside text. It adds one crate. Its price: a document that is not well formed (an undeclared prefix) is refused as `answer.not_understood`. Not: `quick-xml`, faster with seven times the code; the way out if metadata proves too slow [U]. Not: `xmlparser` and a tree of our own; a SOAP or code-generating crate, with far more types than we use.

**Before the parser**, a guard of our own, one pass over the bytes:

| Limit [P] | Value | Beyond it |
|---|---|---|
| Answer | 2 MB; metadata document 1 MB | reading stops |
| Depth | 64 | refused |
| One tag with its attributes | 64 KB, 256 attributes | refused: the check for doubles is quadratic |
| Nodes (`nodes_limit`) | 100,000 | refused |
| Items we keep | 256 profiles, 256 of each configuration, 1,024 topics, 4 KB a text | the rest is dropped |
| Time | `CONNECT_LIMIT`, `STEP_LIMIT` of `bh-driver` | `timeout.*` |

Refused is `answer.not_understood`; a metadata document is only dropped and counted. DTD and entities stay off. We accept no compression. Broken UTF-8 is read with replacement signs; UTF-16 is refused.

**Requests** [P] are templates of our own: a function per call takes typed values and writes the text. One function writes every value, escapes `& < > " '` and drops what XML 1.0 forbids. A test reads hostile values back from each template.

## 7. Crates and modules

**`bh-onvif`** (layer 2): plain functions, value to request and bytes to value or `Fault`. No socket; time and nonce are handed in. The only place with XML.

- `soap`, `write`, `guard`, `read`, `fault` (subcode to code), `token`, `address` (the rule for foreign addresses).
- One file a service: `device`, `media2`, `media1`, `io`, `ptz`, `imaging`, `analytics`, `recordings`; `encoder` chooses the values.
- `events` (subscription), `topics` (topic to kind), `metadata`, `discovery`.

**`bh-driver-onvif`** (layer 3): `connect`, `describe`, `profiles` (the plan as a plain function), `create`, `stream`, `settings`, `events`, `outputs`, `ptz`, `clock`, `health`, `discover`, later `talk`, `metadata`, `recordings`. Each file stays under 500 lines.

**Neighbours** [P]: `bh-http` asks (a kept connection, digest, limits). `bh-discover` only sends and receives datagrams: it is in layer 2 like `bh-onvif` and cannot use it, so the driver joins the two. `bh-rtsp` needs, beyond the plain client: the HTTPS tunnel, a track that is not video, sending a track, `Require`, and the replay header. Base64 for basic, token and tunnel lies beside the digest in `bh-driver`.

**What the contract lacks** [P], each a small change before its step: a call for metadata (`Metadata`: watch a part, scenes to a sink); for talk, a session with the codecs of the speaker, a begin and an end; for events, a moment beside start and end; storing presets and the home position; the device's first user.

### The simulated device

It reads requests by the action name in `Content-Type` and simple text search, never with `bh-onvif`, so the test does not repeat a mistake of our reading. Its answers are files with invented values.

- **Answers**: the calls of section 1 for `describe`, profiles, key frame, clock; a PullPoint with motion, input, relay and a wait; relay and PTZ; `ProbeMatches`. Kinds: Profile T, Profile S with the token only, no free encoder, two sensors.
- **Faults**: clock 14 min off, no clock; 401, basic only, `stale`; a right missing; `MaxNVTProfiles`; a value changed on the quiet; a foreign host in `XAddr`; a subscription that dies, is full or refuses the filter; a fault with status 200; an undeclared prefix; an answer cut, endless, 10,000 deep, with a DTD, with 100,000 attributes, one byte a second.

## 8. Order of building

Each step ends with `bh-driver-check`.

| Step | Result | Needs |
|---|---|---|
| 1 | **One Axis camera gives a picture and a motion event**: sign in, `GetServices`, `GetProfiles`, `GetStreamUri` with an existing profile, PullPoint with motion. Reads only | `roxmltree` in a change of its own; `bh-rtsp` over TCP |
| 2 | Every failure has its code; the token; all of `describe`; discovery; the wizard's steps | 1 |
| 3 | Own profiles, key frame on request, read back; Media1 | 2 |
| 4 | Encrypted video through the HTTPS tunnel | `bh-rtsp` |
| 5 | Tampering, inputs, outputs, clock | contract: a moment |
| 6 | Settings of encoder and picture, on many cameras; motion region | 3 |
| 7 | Sound in, PTZ | 3 |
| 8 | Metadata; sound out | contract; `bh-rtsp` |
| 9 | Card, to fill gaps | failover step of `order.md` |
| 10 | Mask, text, users, focus | contract |

**Against the real camera** (`drivers.md` 6): only with `BH_TEST_CAMERA`, `BH_TEST_CAMERA_USER`, `BH_TEST_CAMERA_PASSWORD`. Nothing it answers goes into a file.

- Reading tests: sign-in and its way, `describe`, a first frame and its time, a subscription over 10 min, one key frame on request.
- Changing tests run only when asked for by name: make our two profiles, compare all others before and after, remove ours.
- Never by itself: a second wrong password, outputs, PTZ, clock, users.
- To learn there: every [U] above.

## 9. Sources

ONVIF 26.12, `github.com/onvif/specs` (`doc\`, `wsdl\`):

- O1 Core: Authentication over HTTP and HTTPS; Username token profile; Generic faults; Default Access Policy; Real-time Pull-Point Notification Interface; Renew; Property Events; Topic Filter
- O2 Media2: CreateProfile; GetVideoEncoderInstances; GetStreamUri; Audio channel modes; Metadata Configuration. Media: GetStreamUri
- O3 Streaming: RTP for Metadata stream; Secure RTSPS; Back channel connection; Playback; SRTP
- O4 PTZ: Predefined PTZ Spaces. O5 Device IO: Relay Outputs; Events. O6 Imaging: Events. Analytics: Motion detection. Recording Search
- O7 Profile S 1.3. O8 Profile T 1.0. O9 Profile G 1.1, Profile M 1.1
- O10 OASIS UsernameToken Profile 1.1; WS-Discovery, April 2005 (2.4)
- O11 crates.io, the crates' sources, osv.dev (RUSTSEC-2026-0194, -0195)

End of the guide.
