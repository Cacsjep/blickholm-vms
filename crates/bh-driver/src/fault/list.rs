//! The list of `docs\architecture\drivers.md` 4, row by row.

use std::time::Duration;

use bh_media::{PictureSize, UtcMicros};
use bh_model::fingerprint::Fingerprint;

use super::Again;
use super::value::{Shown, Values};
use crate::contract::connect::SignIn;
use crate::contract::describe::Function;
use crate::contract::session::{KeyFrameWay, Transport};

faults! {
    /// No route, no answer to ARP or ping.
    NetUnreachable => "driver.net.unreachable", Quick,
        "Nothing answers at {address}. Check power, cable, address, and the way from {server}.";
    NetNameUnknown { name: String } => "driver.net.name_unknown", Slow,
        "{server} does not find the name {name}. Type the IPv4 address, or check the DNS server.";
    NetPortClosed { port: u16 } => "driver.net.port_closed", Quick,
        "{address} is there but refuses port {port}. Its service is off or uses another port.";
    /// In the middle of a step.
    NetLost { reason: Option<String> } => "driver.net.lost", Quick,
        "The device closed the connection: {reason}.";

    TimeoutConnect { port: u16, seconds: u32 } => "driver.timeout.connect", Quick,
        "{address} did not answer on port {port} within {seconds} s. It is off, or a firewall is in the way.";
    TimeoutTls { asked: String, seconds: u32 } => "driver.timeout.tls", Quick,
        "The device did not answer \"{asked}\" within {seconds} s. It may be overloaded or starting.";
    TimeoutSignIn { asked: String, seconds: u32 } => "driver.timeout.sign_in", Quick,
        "The device did not answer \"{asked}\" within {seconds} s. It may be overloaded or starting.";
    TimeoutRead { asked: String, seconds: u32 } => "driver.timeout.read", Quick,
        "The device did not answer \"{asked}\" within {seconds} s. It may be overloaded or starting.";
    TimeoutStreamStart { asked: String, seconds: u32 } => "driver.timeout.stream_start", Quick,
        "The device did not answer \"{asked}\" within {seconds} s. It may be overloaded or starting.";
    TimeoutFirstFrame { stream: String, transport: Transport, seconds: u32 } => "driver.timeout.first_frame", Quick,
        "{stream} was started over {transport}, but no picture came in {seconds} s.";

    TlsRequired => "driver.tls.required", No,
        "The device accepts only encrypted connections. Choose HTTPS and its port.";
    /// And nothing answers over HTTP either.
    TlsTooOld { offered: Vec<String> } => "driver.tls.too_old", No,
        "The device only offers old encryption ({offered}), which we cannot speak. Update it, or switch on HTTP there.";
    /// Nothing was sent to the device.
    TlsChanged { expected: Fingerprint, shown: Fingerprint } => "driver.tls.changed", Slow,
        "The device shows the certificate {shown}, but {expected} is remembered. Confirm the new one if the device was reset or exchanged; else this may be another one.";
    /// It was encrypted the last time. Nothing was sent over an open connection, and nothing is.
    /// As for `TlsChanged` a person has to look, so it is not tried often.
    TlsLost { reason: Option<String> } => "driver.tls.lost", Slow,
        "The device was reached over an encrypted connection before, and now is not: {reason}. The login was not sent. Switch encryption on again there, or confirm it if somebody switched it off.";
    /// Any other handshake failure.
    TlsRefused { reason: Option<String> } => "driver.tls.refused", Slow,
        "The encrypted connection failed: {reason}. Check the certificate in the device.";

    ProtocolOther { wanted: String, found: String } => "driver.protocol.other", No,
        "{address} does not speak {wanted}. It answered: {found}. Check port and driver.";
    ProtocolOff { wanted: String } => "driver.protocol.off", Slow,
        "{wanted} is switched off in the device. Switch it on there.";

    /// The serial or the MAC differs.
    DeviceOther { found: String, expected: String } => "driver.device.other", Slow,
        "Another device answers at {address}: {found} instead of {expected}. Correct the address or replace the device.";
    DeviceNotSetUp => "driver.device.not_set_up", No,
        "The device has no password yet. Set its first user.";
    /// Or still starting.
    DeviceBusy { reason: Option<String> } => "driver.device.busy", Quick,
        "The device is busy: {reason}.";
    DeviceSessionsFull { limit: Option<u32> } => "driver.device.sessions_full", Slow,
        "The device takes no more connections (limit: {limit}). Close other viewers or systems.";
    DeviceFault { reason: Option<String> } => "driver.device.fault", Slow,
        "The device reports a fault: {reason}. Restart it, or ask its maker.";
    DeviceLicence { function: Function } => "driver.device.licence", No,
        "{function} needs a licence in the device. Add it there.";

    AuthMissing => "driver.auth.missing", No,
        "The device asks for a login. Enter user and password.";
    AuthWrongPassword { user: String } => "driver.auth.wrong_password", Careful,
        "The device refused the user {user} or the password. Check both; ONVIF may need a user of its own.";
    AuthLocked { user: String, minutes: Option<u32> } => "driver.auth.locked", AfterLock,
        "The device locked {user} after too many wrong sign-ins, for {minutes} min. Then try the right password.";
    /// Only for the ONVIF token, refused while the clock is more than 5 s off.
    AuthClock { difference: Duration, device_time: UtcMicros } => "driver.auth.clock", Slow,
        "The device refused the sign-in, probably because its clock is off by {difference} (it says {device_time}). Set its clock.";
    AuthMethod { offered: Vec<String> } => "driver.auth.method", No,
        "The device only offers {offered} to sign in, which we do not know. Switch on digest there.";
    AuthWeaker { before: SignIn, now: SignIn } => "driver.auth.weaker", Slow,
        "The device was signed in to with {before} and now only offers {now}. Confirm it if somebody changed the device.";
    /// Signed in, but not allowed.
    AuthRightMissing { user: Option<String>, asked: String, right: Option<String> } => "driver.auth.right_missing", No,
        "{user} may not do \"{asked}\". Give it the right {right} in the device, or take another user.";

    FirmwareTooOld { function: Function, needed: String, installed: Option<String> } => "driver.firmware.too_old", No,
        "{function} needs firmware {needed}; installed is {installed}. Update the device.";
    FunctionMissing { function: Function } => "driver.function.missing", No,
        "This model has no {function}.";

    StreamProfileMissing { profile: String, offered: Vec<String> } => "driver.stream.profile_missing", Slow,
        "The device no longer has the stream profile {profile}. It offers: {offered}. Choose one.";
    /// The camera refuses, or no encoder is free.
    StreamProfileNotCreated { reason: Option<String>, large: String, small: String } => "driver.stream.profile_not_created", No,
        "No stream of our own could be made: {reason}. In use: {large} as large and {small} as small stream.";
    /// `start` in milliseconds.
    StreamReadyLost { stream: String, seconds: u32, reason: Option<String>, start: Option<u32> } => "driver.stream.ready_lost", AtOnceThenCold,
        "The camera ended the ready connection of {stream} after {seconds} s: {reason}. The next start takes about {start} ms.";
    /// `start` in milliseconds.
    StreamReadyLimit { limit: u32, stream: String, start: Option<u32> } => "driver.stream.ready_limit", WhenSessionFree,
        "The camera allows only {limit} sessions, so {stream} is not kept ready. It starts in about {start} ms.";
    /// `gop` in seconds.
    StreamKeyFrameUnsupported { ways: Vec<KeyFrameWay>, gop: Option<u32> } => "driver.stream.key_frame_unsupported", No,
        "The camera sends no key frame on request (tried: {ways}). A start waits up to {gop} s.";
    /// RTSP 404.
    StreamAddressWrong { path: String } => "driver.stream.address_wrong", No,
        "The device has no stream at {path}. See the maker's manual.";
    StreamCodecUnsupported { stream: String, codec: String, supported: Vec<String> } => "driver.stream.codec_unsupported", Slow,
        "{stream} is sent as {codec}, which is not supported. Set one of these in the device: {supported}.";
    StreamSizeUnsupported { asked: PictureSize, offered: Vec<PictureSize> } => "driver.stream.size_unsupported", No,
        "{asked} is not possible for this stream. Possible: {offered}.";
    StreamEncodersFull { running: Option<u32>, limit: Option<u32> } => "driver.stream.encoders_full", Slow,
        "The device makes no more streams: {running} of {limit} are in use. Use fewer or smaller ones.";
    /// RTSP 461.
    StreamTransportRefused { asked: Transport, offered: Vec<Transport> } => "driver.stream.transport_refused", NextTransport,
        "The device does not send over {asked}. Choose {offered}.";
    StreamUdpBlocked { ports: Vec<u16> } => "driver.stream.udp_blocked", NextTransport,
        "UDP packets (ports {ports}) do not arrive, probably because of a firewall. TCP is tried next.";
    StreamStopped { stream: String, seconds: u32, last: Option<UtcMicros> } => "driver.stream.stopped", Quick,
        "{stream} has sent nothing for {seconds} s. Last picture: {last}.";
    StreamEnded { stream: String, reason: Option<String> } => "driver.stream.ended", Quick,
        "The device ended {stream}: {reason}.";
    StreamNoKeyFrame { stream: String, seconds: u32 } => "driver.stream.no_key_frame", KeyFrameThenQuick,
        "{stream} arrives, but without a key frame for {seconds} s. Set a shorter GOP in the device.";
    /// Over 1 % for 10 s.
    StreamDamaged { percent: u8, stream: String } => "driver.stream.damaged", StaysConnected,
        "{percent} % of the packets of {stream} are lost. Check cable and switch, or use TCP.";

    SettingRefused { setting: String, value: String, reason: Option<String> } => "driver.setting.refused", No,
        "The device refused {setting} = {value}. It says: {reason}.";
    SettingOutOfRange { setting: String, value: String, allowed: String } => "driver.setting.out_of_range", No,
        "{setting} cannot be {value}. Allowed: {allowed}.";
    SettingConflict { setting: String, other: String } => "driver.setting.conflict", No,
        "{setting} does not go together with {other}. Change that one first.";
    /// PTZ, output, sound.
    ActionRefused { action: String, reason: Option<String> } => "driver.action.refused", No,
        "The device did not carry out \"{action}\": {reason}.";

    EventsFull { limit: Option<u32> } => "driver.events.full", Slow,
        "The device takes no more event receivers (limit: {limit}). Restart it to clear old ones.";
    EventsLost { since: Option<UtcMicros> } => "driver.events.lost", Quick,
        "The device ended the events; those since {since} may be missing.";
    RecordingsNoCard { state: Option<String> } => "driver.recordings.no_card", Slow,
        "The device has no usable memory card: {state}.";
    DiscoverBlocked { network: String, reason: Option<String> } => "driver.discover.blocked", No,
        "{server} cannot search in {network}: {reason}. Type the address.";

    /// It breaks the protocol, or is too large.
    AnswerNotUnderstood { asked: String, answer: String } => "driver.answer.not_understood", Slow,
        "The driver does not understand the answer to \"{asked}\": {answer}. Send us the log ({log}).";
    Missing => "driver.missing", No,
        "{server} has no driver {driver}. Update that server.";
    /// A panic or a broken promise of the driver.
    Internal { r#where: String } => "driver.internal", QuickThenSlow,
        "The driver {driver} failed ({where}). This is not the device's fault. Send us the log ({log}).";
    /// Only when nothing above fits. Each use is a gap in this list and a warning in the log.
    Unexpected { asked: String, answer: String } => "driver.unexpected", Slow,
        "\"{asked}\" failed in a way we do not know: {answer}. Send us the log ({log}).";
}
