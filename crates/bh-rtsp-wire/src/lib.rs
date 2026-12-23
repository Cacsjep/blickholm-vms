//! RTSP 1.0 as text and bytes, without a socket: [`message`] writes requests and packets and reads
//! what a camera sends, [`url`] reads and joins addresses. Plain functions, each with an upper
//! end. It uses the standard library only. The connections are those of `bh-rtsp`.

pub mod message;
pub mod url;
