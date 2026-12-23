//! Finding FFmpeg, loading it and checking that it is a version we know.

use std::env;
use std::fmt;
use std::fs;
use std::io;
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
/// is the folder `ffmpeg` beside the running program, where the installers put it. Only when that
/// folder is absent, and not on Windows, the libraries of the system are taken. A folder that is
/// there but incomplete or wrong is an error.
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
    let no_folder = |error: io::Error| LoadError::NoFolder {
        reason: error.to_string(),
    };
    if let Some(dir) = dir {
        return absolute(dir).map(Some).map_err(no_folder);
    }
    let ours = beside(&env::current_exe().map_err(no_folder)?);
    let there = is_there(&ours);
    Ok(ours_or_system(ours, there, cfg!(windows)))
}

fn beside(program: &Path) -> PathBuf {
    program.with_file_name("ffmpeg")
}

/// Only a clear no counts as absent: a folder we may not read, or a link to nowhere, has to show
/// as an error and not as the libraries of the system.
fn is_there(folder: &Path) -> bool {
    match fs::symlink_metadata(folder) {
        Ok(_) => true,
        Err(error) => error.kind() != io::ErrorKind::NotFound,
    }
}

/// Windows has no place of its own for such libraries, so there it is always our folder.
fn ours_or_system(ours: PathBuf, there: bool, windows: bool) -> Option<PathBuf> {
    (there || windows).then_some(ours)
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

/// Loads the parts of one release, each after those it needs. On Linux libavcodec asks for the
/// others by name only, and the system gives it those that are loaded already, so our folder needs
/// no search path. [U] So glibc works as far as we know (musl may not); not tried yet.
fn open(release: &Release, path: impl Fn(String) -> PathBuf) -> Result<Loaded, LoadError> {
    let shown = |part, major| path(file_name(part, major)).display().to_string();
    let module = |part, major| {
        Module::open(&path(file_name(part, major))).map_err(|reason| LoadError::NotLoadable {
            file: shown(part, major),
            reason,
        })
    };
    let avutil = module("avutil", release.avutil)?;
    // A small build of libavcodec does not need it, so it may be missing, but not be broken. For
    // the libraries of the system this is a bare name and no file: libavcodec brought it along.
    let swresample = if path(file_name("swresample", release.swresample)).is_file() {
        Some(module("swresample", release.swresample)?)
    } else {
        None
    };
    let swscale = module("swscale", release.swscale)?;
    let modules = Modules {
        avcodec: module("avcodec", release.avcodec)?,
        swscale,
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
    fn our_folder_is_beside_the_program() {
        let program = Path::new("programs").join("bh-worker");
        assert_eq!(beside(&program), Path::new("programs").join("ffmpeg"));
    }

    #[test]
    fn the_system_is_asked_only_without_our_folder_and_not_on_windows() {
        let ours = || PathBuf::from("ffmpeg");
        assert_eq!(ours_or_system(ours(), true, false), Some(ours()));
        assert_eq!(ours_or_system(ours(), false, false), None);
        assert_eq!(ours_or_system(ours(), true, true), Some(ours()));
        assert_eq!(ours_or_system(ours(), false, true), Some(ours()));
    }

    #[test]
    fn a_folder_that_is_there_is_seen() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        assert!(is_there(&source));
        assert!(!is_there(&source.join("no-such-folder")));
    }

    #[test]
    fn our_folder_without_libraries_is_an_error() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        assert!(matches!(
            from_folder(&source),
            Err(LoadError::NotFound { .. })
        ));
    }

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
