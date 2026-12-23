//! The objects of FFmpeg, each with one owner that gives it back, behind functions that are safe
//! to call. Each holds the loaded libraries.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_int};
use std::ptr::{self, NonNull, null, null_mut};
use std::slice;
use std::sync::Arc;

use bh_media::{Codec, MAX_FRAME_BYTES, MediaError};

use crate::decoder::Grey;
use crate::error::DecodeError;
use crate::ffi::{
    AGAIN, AvCodecContext, AvCodecParameters, AvFrame, AvPacket, END, LOW_DELAY, Loaded,
    PACKET_KEY, PADDING, SCALE_AREA, SwsContext,
};
use crate::layout::{Depth, MAX_SIDE, Plane};
use crate::units;

/// The code of FFmpeg's functions is negative for an error.
fn done(loaded: &Loaded, code: c_int) -> Result<(), String> {
    if code < 0 {
        return Err(loaded.functions.reason(code));
    }
    Ok(())
}

pub(crate) struct Context {
    raw: NonNull<AvCodecContext>,
    loaded: Arc<Loaded>,
}

// SAFETY: a context belongs to no thread; FFmpeg only asks that one uses it at a time, which
// `&mut self` gives. It has no thread of its own, see `set_up`.
unsafe impl Send for Context {}

impl Context {
    /// `extradata` are the parameter sets behind start codes, or nothing.
    pub(crate) fn open(
        loaded: &Arc<Loaded>,
        codec: Codec,
        extradata: &[u8],
    ) -> Result<Self, DecodeError> {
        // By name, so it is FFmpeg's own decoder in software and not the wrapper of another one.
        let name = match codec {
            Codec::H264 => c"h264",
            Codec::H265 => c"hevc",
            other => return Err(DecodeError::UnsupportedCodec(other)),
        };
        let f = &loaded.functions;
        // SAFETY: the name ends with a zero; the answer is null or a constant of the library.
        let decoder = unsafe { (f.avcodec_find_decoder_by_name)(name.as_ptr()) };
        if decoder.is_null() {
            return Err(DecodeError::NoDecoder(codec));
        }
        // SAFETY: `decoder` is not null; what comes back is ours.
        let raw = unsafe { (f.avcodec_alloc_context3)(decoder) };
        let context = Self {
            raw: NonNull::new(raw).ok_or(DecodeError::NoMemory)?,
            loaded: Arc::clone(loaded),
        };
        let setup = |reason| DecodeError::Setup { codec, reason };
        if !extradata.is_empty() {
            context.describe(extradata)?.map_err(setup)?;
        }
        context.set_up().map_err(setup)?;
        // SAFETY: the context was made for this decoder and is not open; no options are given.
        let code = unsafe { (f.avcodec_open2)(context.raw.as_ptr(), decoder, null_mut()) };
        done(loaded, code).map_err(setup)?;
        Ok(context)
    }

    /// Gives the context its parameter sets. It goes through `AVCodecParameters`, because where
    /// the context itself keeps them is not the same in every version.
    fn describe(&self, extradata: &[u8]) -> Result<Result<(), String>, DecodeError> {
        let f = &self.loaded.functions;
        // SAFETY: takes nothing; what comes back is ours.
        let mut parameters = unsafe { (f.avcodec_parameters_alloc)() };
        if parameters.is_null() {
            return Err(DecodeError::NoMemory);
        }
        // SAFETY: `parameters` is not null and only we have it.
        let filled = unsafe { self.fill(parameters, extradata) };
        // SAFETY: it came from FFmpeg, with all it holds, and is given back once.
        unsafe { (f.avcodec_parameters_free)(&mut parameters) };
        filled
    }

    /// # Safety
    /// `parameters` is a valid object of FFmpeg that nobody else uses.
    unsafe fn fill(
        &self,
        parameters: *mut AvCodecParameters,
        extradata: &[u8],
    ) -> Result<Result<(), String>, DecodeError> {
        let f = &self.loaded.functions;
        let context = self.raw.as_ptr();
        // SAFETY: both are valid. This sets codec and kind as the context has them.
        let code = unsafe { (f.avcodec_parameters_from_context)(parameters, context) };
        if let Err(reason) = done(&self.loaded, code) {
            return Ok(Err(reason));
        }
        let size = c_int::try_from(extradata.len()).map_err(|_| MediaError::BadParameterSets)?;
        // SAFETY: only asks for memory, with zeros in it. It has to be FFmpeg's, which frees it.
        let copy = unsafe { (f.av_mallocz)(extradata.len() + PADDING) }.cast::<u8>();
        if copy.is_null() {
            return Err(DecodeError::NoMemory);
        }
        // SAFETY: `copy` is new and longer than `extradata`. A context that was just made has no
        // extradata, so `parameters` has none that would be lost.
        let code = unsafe {
            ptr::copy_nonoverlapping(extradata.as_ptr(), copy, extradata.len());
            (*parameters).extradata = copy;
            (*parameters).extradata_size = size;
            (f.avcodec_parameters_to_context)(context, parameters)
        };
        Ok(done(&self.loaded, code))
    }

    fn set_up(&self) -> Result<(), String> {
        let most_pixels = i64::from(MAX_SIDE) * i64::from(MAX_SIDE);
        for (name, value) in [
            // A worker has many streams; a picture is decoded on the thread that asks.
            (c"threads", 1),
            // [U] The decoders of H.264 and H.265 hardly look at it: what holds pictures back is
            // the number of reordered pictures the stream announces.
            (c"flags", LOW_DELAY),
            // Refused before memory is taken for it.
            (c"max_pixels", most_pixels),
        ] {
            self.set(name, value)?;
        }
        Ok(())
    }

    fn set(&self, name: &CStr, value: i64) -> Result<(), String> {
        // SAFETY: a context begins with its class, as this function needs it; the name ends with
        // a zero.
        let code = unsafe {
            (self.loaded.functions.av_opt_set_int)(
                self.raw.as_ptr().cast(),
                name.as_ptr(),
                value,
                0,
            )
        };
        done(&self.loaded, code)
    }

    /// Forgets the frames so far, not the parameter sets.
    pub(crate) fn flush(&mut self) {
        // SAFETY: the context is open.
        unsafe { (self.loaded.functions.avcodec_flush_buffers)(self.raw.as_ptr()) }
    }

    /// `false`: not taken, because pictures have to be received first.
    pub(crate) fn send(&mut self, packet: &Packet) -> Result<bool, DecodeError> {
        // SAFETY: the context is open and the packet valid; FFmpeg only takes a reference to it.
        let code = unsafe {
            (self.loaded.functions.avcodec_send_packet)(self.raw.as_ptr(), packet.raw.as_ptr())
        };
        self.answer(code)
    }

    /// `false`: there is no picture. What was in `picture` is gone either way.
    pub(crate) fn receive(&mut self, picture: &mut Picture) -> Result<bool, DecodeError> {
        // SAFETY: the context is open, and the frame is valid and ours; FFmpeg empties it first.
        let code = unsafe {
            (self.loaded.functions.avcodec_receive_frame)(self.raw.as_ptr(), picture.raw.as_ptr())
        };
        self.answer(code)
    }

    fn answer(&self, code: c_int) -> Result<bool, DecodeError> {
        if code == AGAIN || code == END {
            return Ok(false);
        }
        done(&self.loaded, code).map_err(|reason| DecodeError::Broken { reason })?;
        Ok(true)
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        let mut raw = self.raw.as_ptr();
        // SAFETY: it came from FFmpeg and is given back once.
        unsafe { (self.loaded.functions.avcodec_free_context)(&mut raw) }
    }
}

pub(crate) struct Packet {
    raw: NonNull<AvPacket>,
    loaded: Arc<Loaded>,
}

// SAFETY: plain memory that belongs to no thread.
unsafe impl Send for Packet {}

impl Packet {
    pub(crate) fn new(loaded: &Arc<Loaded>) -> Result<Self, DecodeError> {
        // SAFETY: takes nothing; what comes back is ours.
        let raw = unsafe { (loaded.functions.av_packet_alloc)() };
        Ok(Self {
            raw: NonNull::new(raw).ok_or(DecodeError::NoMemory)?,
            loaded: Arc::clone(loaded),
        })
    }

    /// Copies a frame into memory with the room behind it that FFmpeg asks for, and puts start
    /// codes in the place of the lengths. This is the one copy: the decoder shares this memory.
    pub(crate) fn fill(&mut self, frame: &[u8], is_key: bool) -> Result<(), DecodeError> {
        self.clear();
        if frame.is_empty() {
            return Err(MediaError::Empty.into());
        }
        let too_large = MediaError::TooLarge { bytes: frame.len() };
        let size = match c_int::try_from(frame.len()) {
            Ok(size) if frame.len() <= MAX_FRAME_BYTES => size,
            _ => return Err(too_large.into()),
        };
        let raw = self.raw.as_ptr();
        // SAFETY: the packet is valid and was just emptied.
        if unsafe { (self.loaded.functions.av_new_packet)(raw, size) } < 0 {
            return Err(DecodeError::NoMemory);
        }
        // SAFETY: `av_new_packet` succeeded, so `data` has `size` bytes that only this packet
        // uses. They are written before a slice of them is made.
        let copy = unsafe {
            let data = (*raw).data;
            if data.is_null() || (*raw).size != size {
                return Err(DecodeError::NoMemory);
            }
            ptr::copy_nonoverlapping(frame.as_ptr(), data, frame.len());
            if is_key {
                (*raw).flags |= PACKET_KEY;
            }
            slice::from_raw_parts_mut(data, frame.len())
        };
        units::mark(copy)?;
        Ok(())
    }

    pub(crate) fn clear(&mut self) {
        // SAFETY: the packet is valid; an empty one may be emptied again.
        unsafe { (self.loaded.functions.av_packet_unref)(self.raw.as_ptr()) }
    }
}

impl Drop for Packet {
    fn drop(&mut self) {
        let mut raw = self.raw.as_ptr();
        // SAFETY: it came from FFmpeg and is given back once, with what it holds.
        unsafe { (self.loaded.functions.av_packet_free)(&mut raw) }
    }
}

pub(crate) struct Picture {
    raw: NonNull<AvFrame>,
    loaded: Arc<Loaded>,
}

// SAFETY: plain memory that belongs to no thread; its reference counts are atomic.
unsafe impl Send for Picture {}

impl Picture {
    pub(crate) fn new(loaded: &Arc<Loaded>) -> Result<Self, DecodeError> {
        // SAFETY: takes nothing; what comes back is ours.
        let raw = unsafe { (loaded.functions.av_frame_alloc)() };
        Ok(Self {
            raw: NonNull::new(raw).ok_or(DecodeError::NoMemory)?,
            loaded: Arc::clone(loaded),
        })
    }

    /// The plane with the brightness, where the decoder left it.
    pub(crate) fn brightness(&self) -> Result<(Plane, Depth, &[u8]), DecodeError> {
        // SAFETY: the frame is valid, FFmpeg set every field of it, and nobody changes it while
        // `self` is borrowed.
        let frame = unsafe { self.raw.as_ref() };
        let name = self.loaded.functions.format_name(frame.format);
        let name = name.unwrap_or_else(|| frame.format.to_string());
        let Some(depth) = Depth::of(&name) else {
            return Err(DecodeError::PixelFormat { name });
        };
        let [data, ..] = frame.data;
        let [stride, ..] = frame.linesize;
        let plane = Plane::new(frame.width, frame.height, stride, depth)?;
        if data.is_null() {
            return Err(DecodeError::Layout);
        }
        // SAFETY: a decoded frame of these formats has `height` lines, `stride` apart, each with
        // `width` pixels, and `Plane` ends with the last of them. The memory belongs to the frame
        // and is not written to: a decoder never changes a picture it has given out.
        let bytes = unsafe { slice::from_raw_parts(data, plane.bytes) };
        Ok((plane, depth, bytes))
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        let mut raw = self.raw.as_ptr();
        // SAFETY: it came from FFmpeg and is given back once, with what it holds.
        unsafe { (self.loaded.functions.av_frame_free)(&mut raw) }
    }
}

/// What a scaler is made for; the sides are width and height, from 1 to `MAX_SIDE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shape {
    pub from: (u32, u32),
    pub depth: Depth,
    pub to: (u32, u32),
}

/// Lines and the first byte lie on such a border, so the fast ways of the processor can be used.
/// They may write up to the next border too, which is why whole ones are set aside.
const BORDER: usize = 64;

/// Makes the brightness of a picture smaller, into memory of its own.
pub(crate) struct Scaler {
    raw: NonNull<SwsContext>,
    shape: Shape,
    out: Vec<u8>,
    plane: Plane,
    loaded: Arc<Loaded>,
}

// SAFETY: a scaler belongs to no thread and has none; one uses it at a time through `&mut self`.
unsafe impl Send for Scaler {}

impl Scaler {
    pub(crate) fn new(loaded: &Arc<Loaded>, shape: Shape) -> Result<Self, DecodeError> {
        let side = |side: u32| c_int::try_from(side).map_err(|_| DecodeError::Scale);
        let (width, height) = (side(shape.to.0)?, side(shape.to.1)?);
        let (from_width, from_height) = (side(shape.from.0)?, side(shape.from.1)?);
        let stride = usize::try_from(width)
            .map_err(|_| DecodeError::Scale)?
            .next_multiple_of(BORDER);
        let line = c_int::try_from(stride).map_err(|_| DecodeError::Scale)?;
        let plane = Plane::new(width, height, line, Depth::Eight)?;
        let f = &loaded.functions;
        // SAFETY: the names end with a zero. An unknown one gives a negative number, which the
        // next call refuses.
        let (from, to) = unsafe {
            (
                (f.av_get_pix_fmt)(shape.depth.grey_format().as_ptr()),
                (f.av_get_pix_fmt)(Depth::Eight.grey_format().as_ptr()),
            )
        };
        if from < 0 || to < 0 {
            return Err(DecodeError::Scale);
        }
        // SAFETY: numbers, and pointers that may be null; what comes back is ours.
        let raw = unsafe {
            (f.sws_getContext)(
                from_width,
                from_height,
                from,
                width,
                height,
                to,
                SCALE_AREA,
                null_mut(),
                null_mut(),
                null(),
            )
        };
        Ok(Self {
            raw: NonNull::new(raw).ok_or(DecodeError::Scale)?,
            shape,
            // Whole lines, one border to begin at and one behind the last line.
            out: vec![0; plane.bytes + 3 * BORDER],
            plane,
            loaded: Arc::clone(loaded),
        })
    }

    pub(crate) fn shape(&self) -> Shape {
        self.shape
    }

    /// `data` is the plane this was made for, with lines `stride` bytes apart.
    pub(crate) fn scale(&mut self, data: &[u8], stride: usize) -> Result<Grey<'_>, DecodeError> {
        let number = |value: usize| c_int::try_from(value).map_err(|_| DecodeError::Scale);
        let (width, height) = self.shape.from;
        let height = c_int::try_from(height).map_err(|_| DecodeError::Scale)?;
        let width = c_int::try_from(width).map_err(|_| DecodeError::Scale)?;
        let from_stride = number(stride)?;
        if Plane::new(width, height, from_stride, self.shape.depth)?.bytes > data.len() {
            return Err(DecodeError::Layout);
        }
        let start = self.out.as_ptr().align_offset(BORDER);
        let out = self.out.get_mut(start..).ok_or(DecodeError::Scale)?;
        if out.len() < self.plane.bytes + 2 * BORDER {
            return Err(DecodeError::Scale);
        }
        let sources = [data.as_ptr(), null(), null(), null()];
        let source_strides = [from_stride, 0, 0, 0];
        let targets = [out.as_mut_ptr(), null_mut(), null_mut(), null_mut()];
        let target_strides = [number(self.plane.stride)?, 0, 0, 0];
        // SAFETY: the scaler was made for a source of this size and format, and `data` holds all
        // of it, as was just checked. The target has room for every line up to its border and one
        // border more. Grey has one plane, so the other pointers are not used.
        let lines = unsafe {
            (self.loaded.functions.sws_scale)(
                self.raw.as_ptr(),
                sources.as_ptr(),
                source_strides.as_ptr(),
                0,
                height,
                targets.as_ptr(),
                target_strides.as_ptr(),
            )
        };
        if u32::try_from(lines) != Ok(self.plane.height) {
            return Err(DecodeError::Scale);
        }
        Ok(Grey {
            data: out.get(..self.plane.bytes).ok_or(DecodeError::Scale)?,
            width: self.plane.width,
            height: self.plane.height,
            stride: self.plane.stride,
        })
    }
}

impl Drop for Scaler {
    fn drop(&mut self) {
        // SAFETY: it came from FFmpeg and is given back once.
        unsafe { (self.loaded.functions.sws_freeContext)(self.raw.as_ptr()) }
    }
}
