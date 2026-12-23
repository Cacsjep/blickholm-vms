//! Finding FFmpeg, loading it and checking that it is a version we know.

use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf, absolute};
use std::sync::Arc;

use bh_media::Codec;

use crate::decoder::Decoder;
use crate::error::{DecodeError, LoadError};
use crate::ffi::{Functions, Loaded, Modules};
use crate::release::{RELEASES, Release, dotted, file_name, is_avcodec, major};
use crate::system::Module;

/// How many files an error names.
const MAX_NAMED: usize = 5;

/// The loaded libraries. A clone is the same ones; they are let go with the last clone and the
/// last [`Decoder`].
#[derive(Clone)]
pub struct Library(Arc<Loaded>);

impl fmt::Debug for Library {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Library").field(&self.version()).finish()
    }
}

/// Loads FFmpeg 7 or 6, the newer one first. With `dir` only that folder is searched. Without, it
/// is the folder `ffmpeg` beside the running program on Windows, and where the system keeps its
/// libraries elsewhere.
pub fn load(dir: Option<&Path>) -> Result<Library, LoadError> {
    let loaded = match folder(dir)? {
        Some(folder) => from_folder(&folder),
        None => from_system(),
    }?;
    loaded.functions.silence();
    Ok(Library(Arc::new(loaded)))
}

impl Library {
    /// For a person: FFmpeg's own name of the release and the version of libavcodec.
    pub fn version(&self) -> String {
        let [avcodec, ..] = self.0.functions.versions();
        format!(
            "{} (libavcodec {})",
            self.0.functions.release(),
            dotted(avcodec)
        )
    }

    /// A decoder for one stream. `config` are the parameter sets as
    /// `StreamConfig::parameter_sets` gives them; it may be empty when the frames carry them.
    /// `widest` is the most pixels a picture given out has beside each other.
    pub fn decoder(
        &self,
        codec: Codec,
        config: &[Vec<u8>],
        widest: u32,
    ) -> Result<Decoder, DecodeError> {
        Decoder::new(&self.0, codec, config, widest)
    }
}

/// `None`: the usual search of the system. A path is made whole, because Windows takes no other.
fn folder(dir: Option<&Path>) -> Result<Option<PathBuf>, LoadError> {
    let no_folder = |error: std::io::Error| LoadError::NoFolder {
        reason: error.to_string(),
    };
    if let Some(dir) = dir {
        return absolute(dir).map(Some).map_err(no_folder);
    }
    if !cfg!(windows) {
        return Ok(None);
    }
    let program = env::current_exe().map_err(no_folder)?;
    Ok(Some(program.with_file_name("ffmpeg")))
}

fn from_folder(folder: &Path) -> Result<Loaded, LoadError> {
    let missing = |wanted: String| LoadError::NotFound {
        wanted,
        place: folder.display().to_string(),
        found: seen(folder),
    };
    let has = |file: &str| folder.join(file).is_file();
    let release = RELEASES
        .iter()
        .find(|release| has(&file_name("avcodec", release.avcodec)))
        .ok_or_else(|| missing(wanted()))?;
    for file in [
        file_name("avutil", release.avutil),
        file_name("swscale", release.swscale),
    ] {
        if !has(&file) {
            return Err(missing(file));
        }
    }
    open(release, |file| folder.join(file))
}

fn from_system() -> Result<Loaded, LoadError> {
    let mut answers = Vec::new();
    for release in &RELEASES {
        match Module::open(Path::new(&file_name("avcodec", release.avcodec))) {
            Ok(_) => return open(release, PathBuf::from),
            Err(answer) => answers.push(answer),
        }
    }
    Err(LoadError::NotFound {
        wanted: wanted(),
        place: "the library folders of the system".to_owned(),
        found: format!("none that loads ({})", answers.join("; ")),
    })
}

fn wanted() -> String {
    RELEASES
        .map(|release| file_name("avcodec", release.avcodec))
        .join(" or ")
}

/// What of FFmpeg lies in the folder, in words that follow "found".
fn seen(folder: &Path) -> String {
    let files = match fs::read_dir(folder) {
        Ok(files) => files,
        Err(error) => return format!("no folder that can be read ({error})"),
    };
    let mut names: Vec<String> = files
        .filter_map(|file| file.ok()?.file_name().into_string().ok())
        .filter(|name| is_avcodec(name))
        .take(MAX_NAMED)
        .collect();
    if names.is_empty() {
        return "no libavcodec of any version".to_owned();
    }
    names.sort();
    names.join(", ")
}

/// Loads the parts of one release. First what the others need, so that they get it from the same
/// place: a library that is loaded is not looked for again.
fn open(release: &Release, path: impl Fn(String) -> PathBuf) -> Result<Loaded, LoadError> {
    let shown = |part, major| path(file_name(part, major)).display().to_string();
    let module = |part, major| {
        Module::open(&path(file_name(part, major))).map_err(|reason| LoadError::NotLoadable {
            file: shown(part, major),
            reason,
        })
    };
    let avutil = module("avutil", release.avutil)?;
    // A small build of libavcodec does not need it. One that does says so itself.
    let swresample = module("swresample", release.swresample).ok();
    let modules = Modules {
        avcodec: module("avcodec", release.avcodec)?,
        swscale: module("swscale", release.swscale)?,
        _swresample: swresample,
        avutil,
    };
    let parts = [
        ("avcodec", release.avcodec),
        ("avutil", release.avutil),
        ("swscale", release.swscale),
    ];
    let functions = Functions::find(&modules).map_err(|missing| LoadError::MissingFunction {
        file: parts
            .iter()
            .find(|(part, _)| *part == missing.part)
            .map_or_else(
                || missing.part.to_owned(),
                |(part, major)| shown(*part, *major),
            ),
        name: missing.name.to_owned(),
    })?;
    for ((part, wanted), found) in parts.into_iter().zip(functions.versions()) {
        if major(found) != wanted {
            return Err(LoadError::WrongVersion {
                file: shown(part, wanted),
                wanted,
                found: dotted(found),
            });
        }
    }
    Ok(Loaded {
        functions,
        _modules: modules,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_is_not_there_is_named() {
        let folder = env::temp_dir().join("bh-decode-no-such-folder");
        let Err(LoadError::NotFound {
            wanted,
            place,
            found,
        }) = load(Some(&folder))
        else {
            panic!("this must not be found");
        };
        assert!(wanted.contains("61") && wanted.contains("60"), "{wanted}");
        assert_eq!(place, folder.display().to_string());
        assert!(found.starts_with("no folder"), "{found}");
    }

    #[test]
    fn a_folder_without_ffmpeg_says_so() {
        // The folder of this crate's source: it is always there and holds no library.
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        assert_eq!(seen(&folder), "no libavcodec of any version");
    }
}
