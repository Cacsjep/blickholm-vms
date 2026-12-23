//! What FFmpeg looks like from outside: the functions we call and the first fields of the three
//! structs we read. Written by hand from the headers of the tags n6.0, n6.1, n7.0 and n7.1
//! (libavcodec 60 and 61); what is used here is the same in all four. A field beyond these
//! prefixes moves between versions and is set through `av_opt_set_int` instead.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::mem::{offset_of, transmute};
use std::ptr::NonNull;

use crate::system::Module;

/// `AVERROR(EAGAIN)`; EAGAIN is 11 on Windows and on Linux.
pub(crate) const AGAIN: c_int = -11;
/// `AVERROR_EOF`: the tag "EOF " as a negative number.
pub(crate) const END: c_int = -0x2046_4f45;
/// `AV_INPUT_BUFFER_PADDING_SIZE`
pub(crate) const PADDING: usize = 64;
/// `AV_PKT_FLAG_KEY`
pub(crate) const PACKET_KEY: c_int = 1;
/// `AV_CODEC_FLAG_LOW_DELAY`
pub(crate) const LOW_DELAY: i64 = 1 << 19;
/// `SWS_AREA`: each new pixel is the mean of those it covers, which also takes noise away.
pub(crate) const SCALE_AREA: c_int = 0x20;
const LOG_QUIET: c_int = -8;

/// Objects only FFmpeg looks into.
#[repr(C)]
pub(crate) struct AvCodec {
    _private: [u8; 0],
}
#[repr(C)]
pub(crate) struct AvCodecContext {
    _private: [u8; 0],
}
#[repr(C)]
pub(crate) struct SwsContext {
    _private: [u8; 0],
}

/// The beginning of `AVFrame` (libavutil/frame.h). FFmpeg makes it, so its real size is no matter.
#[repr(C)]
pub(crate) struct AvFrame {
    pub data: [*mut u8; 8],
    pub linesize: [c_int; 8],
    _extended_data: *mut *mut u8,
    pub width: c_int,
    pub height: c_int,
    _nb_samples: c_int,
    pub format: c_int,
}

/// The beginning of `AVPacket` (libavcodec/packet.h).
#[repr(C)]
pub(crate) struct AvPacket {
    _buf: *mut c_void,
    _pts: i64,
    _dts: i64,
    pub data: *mut u8,
    pub size: c_int,
    _stream_index: c_int,
    pub flags: c_int,
}

/// The beginning of `AVCodecParameters` (libavcodec/codec_par.h). From here on 7.0 differs.
#[repr(C)]
pub(crate) struct AvCodecParameters {
    _codec_type: c_int,
    _codec_id: c_int,
    _codec_tag: u32,
    pub extradata: *mut u8,
    pub extradata_size: c_int,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(offset_of!(AvFrame, linesize) == 64);
    assert!(offset_of!(AvFrame, width) == 104);
    assert!(offset_of!(AvFrame, height) == 108);
    assert!(offset_of!(AvFrame, format) == 116);
    assert!(offset_of!(AvPacket, data) == 24);
    assert!(offset_of!(AvPacket, size) == 32);
    assert!(offset_of!(AvPacket, flags) == 40);
    assert!(offset_of!(AvCodecParameters, extradata) == 16);
    assert!(offset_of!(AvCodecParameters, extradata_size) == 24);
};

/// The loaded libraries. They are let go in this order: who needs another one goes first.
pub(crate) struct Modules {
    pub avcodec: Module,
    pub swscale: Module,
    /// Held because libavcodec may need it.
    pub _swresample: Option<Module>,
    pub avutil: Module,
}

/// A function a library should have and has not.
pub(crate) struct Missing {
    pub part: &'static str,
    pub name: &'static str,
}

macro_rules! functions {
    ($($part:ident { $($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)* })*) => {
        #[allow(non_snake_case)]
        pub(crate) struct Functions {
            $($(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*)*
        }

        impl Functions {
            pub(crate) fn find(modules: &Modules) -> Result<Self, Missing> {
                Ok(Self {
                    $($($name: {
                        let address = modules.$part.symbol(stringify!($name)).ok_or(Missing {
                            part: stringify!($part),
                            name: stringify!($name),
                        })?;
                        // SAFETY: the library exports this name as a function of this form, see
                        // the head of the file; the version is checked before any other call.
                        unsafe {
                            transmute::<
                                NonNull<c_void>,
                                unsafe extern "C" fn($($arg),*) $(-> $ret)?,
                            >(address)
                        }
                    },)*)*
                })
            }
        }
    };
}

functions! {
    avutil {
        avutil_version: fn() -> c_uint;
        av_version_info: fn() -> *const c_char;
        av_log_set_level: fn(c_int);
        av_mallocz: fn(usize) -> *mut c_void;
        av_strerror: fn(c_int, *mut c_char, usize) -> c_int;
        av_opt_set_int: fn(*mut c_void, *const c_char, i64, c_int) -> c_int;
        av_get_pix_fmt: fn(*const c_char) -> c_int;
        av_get_pix_fmt_name: fn(c_int) -> *const c_char;
        av_frame_alloc: fn() -> *mut AvFrame;
        av_frame_free: fn(*mut *mut AvFrame);
    }
    avcodec {
        avcodec_version: fn() -> c_uint;
        avcodec_find_decoder_by_name: fn(*const c_char) -> *const AvCodec;
        avcodec_alloc_context3: fn(*const AvCodec) -> *mut AvCodecContext;
        avcodec_free_context: fn(*mut *mut AvCodecContext);
        avcodec_parameters_alloc: fn() -> *mut AvCodecParameters;
        avcodec_parameters_free: fn(*mut *mut AvCodecParameters);
        avcodec_parameters_from_context: fn(*mut AvCodecParameters, *const AvCodecContext) -> c_int;
        avcodec_parameters_to_context: fn(*mut AvCodecContext, *const AvCodecParameters) -> c_int;
        avcodec_open2: fn(*mut AvCodecContext, *const AvCodec, *mut *mut c_void) -> c_int;
        avcodec_send_packet: fn(*mut AvCodecContext, *const AvPacket) -> c_int;
        avcodec_receive_frame: fn(*mut AvCodecContext, *mut AvFrame) -> c_int;
        avcodec_flush_buffers: fn(*mut AvCodecContext);
        av_packet_alloc: fn() -> *mut AvPacket;
        av_packet_free: fn(*mut *mut AvPacket);
        av_packet_unref: fn(*mut AvPacket);
        av_new_packet: fn(*mut AvPacket, c_int) -> c_int;
    }
    swscale {
        swscale_version: fn() -> c_uint;
        sws_getContext: fn(
            c_int, c_int, c_int, c_int, c_int, c_int, c_int, *mut c_void, *mut c_void, *const f64
        ) -> *mut SwsContext;
        sws_scale: fn(
            *mut SwsContext, *const *const u8, *const c_int, c_int, c_int, *const *mut u8,
            *const c_int
        ) -> c_int;
        sws_freeContext: fn(*mut SwsContext);
    }
}

/// The functions and the libraries they are in. Whoever calls one holds this, so the libraries
/// stay as long as anybody needs them.
pub(crate) struct Loaded {
    pub functions: Functions,
    pub _modules: Modules,
}

impl Functions {
    /// The versions of libavcodec, libavutil and libswscale.
    pub(crate) fn versions(&self) -> [u32; 3] {
        // SAFETY: these take nothing, change nothing and are the same in every version.
        unsafe {
            [
                (self.avcodec_version)(),
                (self.avutil_version)(),
                (self.swscale_version)(),
            ]
        }
    }

    /// What FFmpeg calls its release, such as `7.1`.
    pub(crate) fn release(&self) -> String {
        // SAFETY: the answer is a constant text of the library, or null.
        unsafe { text((self.av_version_info)()) }.unwrap_or_default()
    }

    /// FFmpeg writes to stderr, and a broken stream gives it much to say. We have the error codes.
    pub(crate) fn silence(&self) {
        // SAFETY: sets one number inside the library, which it reads and writes atomically.
        unsafe { (self.av_log_set_level)(LOG_QUIET) }
    }

    /// FFmpeg's words for one of its error codes.
    pub(crate) fn reason(&self, code: c_int) -> String {
        let mut words = [0_u8; 128];
        // SAFETY: the buffer is as long as said, and FFmpeg ends the text with a zero in it.
        unsafe { (self.av_strerror)(code, words.as_mut_ptr().cast(), words.len()) };
        match CStr::from_bytes_until_nul(&words) {
            Ok(text) if !text.is_empty() => text.to_string_lossy().into_owned(),
            _ => format!("FFmpeg error {code}"),
        }
    }

    pub(crate) fn format_name(&self, format: c_int) -> Option<String> {
        // SAFETY: any number may be asked for; the answer is a constant text or null.
        unsafe { text((self.av_get_pix_fmt_name)(format)) }
    }
}

/// # Safety
/// `text` is null or ends with a zero, and stays through the call.
unsafe fn text(text: *const c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: as the caller promises.
    let text = unsafe { CStr::from_ptr(text) };
    Some(text.to_string_lossy().into_owned())
}
