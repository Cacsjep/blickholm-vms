//! The worker of a recording server: decodes the streams it is given and looks for motion in
//! their pictures. A process of its own, so that a fault in the decoder ends this one and not the
//! recording. It may use `bh-decode`, `bh-motion`, `bh-media`, `bh-model` and `bh-worker-link`.
//!
//! It reads frames from its standard input and writes what it sees to its standard output, both in
//! the form of `bh-worker-link`. It opens no connection, and no file but the libraries of FFmpeg.
//! It has one thread: a server that needs more starts more of them.

mod decoder;
mod streams;

use std::io::{self, Read, Write};

use bh_worker_link::{Heard, Told};

use crate::streams::{Open, Streams};

/// Works until the recording server closes the input.
pub fn run(input: &mut dyn Read, output: &mut dyn Write) -> io::Result<()> {
    match decoder::library() {
        Ok(library) => serve(input, output, &|config| decoder::open(&library, config)),
        Err(why) => say(output, &Told::Hello(Err(why))),
    }
}

fn serve(input: &mut dyn Read, output: &mut dyn Write, open: &Open<'_>) -> io::Result<()> {
    say(output, &Told::Hello(Ok(())))?;
    let mut streams = Streams::new();
    let mut space = Vec::new();
    while let Some((number, heard)) = Heard::read(input, &mut space)? {
        if let Heard::Close = heard {
            streams.remove(&number);
            continue;
        }
        let stream = streams.entry(number).or_default();
        match heard {
            Heard::Settings(settings) => stream.settings = settings,
            Heard::Forget => stream.forget(),
            Heard::Close => {}
            // The decoder is made here already, and this can end the program, too.
            Heard::Config(config) => {
                say(output, &Told::Busy(number))?;
                stream.set_up(open(&config));
                finish(output, number, None)?;
            }
            Heard::Frame {
                at,
                is_key,
                compare,
                payload,
            } => {
                say(output, &Told::Busy(number))?;
                let told = match stream.feed(payload, is_key, compare) {
                    Ok(seen) => seen.map(|seen| Told::Seen(number, at, seen)),
                    Err(why) => Some(Told::Refused(number, why)),
                };
                finish(output, number, told)?;
            }
        }
    }
    Ok(())
}

fn say(output: &mut dyn Write, told: &Told) -> io::Result<()> {
    told.write(output)?;
    output.flush()
}

fn finish(output: &mut dyn Write, number: u32, told: Option<Told>) -> io::Result<()> {
    if let Some(told) = told {
        told.write(output)?;
    }
    say(output, &Told::Done(number))
}

#[cfg(test)]
mod tests;
