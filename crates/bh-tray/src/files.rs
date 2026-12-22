//! The files of the page: where they lie, which of them may be read, and what they are.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use bh_model::error::ApiError;

use crate::protocol::{Answer, Refusal};

/// The largest file that is read, in bytes.
const MAX_FILE: u64 = 8 * 1024 * 1024;

/// The folder of the page: `web` beside the program. A debug build takes `BH_WEB_DIR` when it is
/// set, and also finds the folder of the repository from its build folder. A release does neither:
/// with administrator rights it must not load a page from a place that anybody can name or fill.
pub(crate) fn web_folder() -> PathBuf {
    let given = std::env::var_os("BH_WEB_DIR").filter(|value| !value.is_empty());
    if let Some(given) = given.filter(|_| cfg!(debug_assertions)) {
        return PathBuf::from(given);
    }
    let program = std::env::current_exe().unwrap_or_default();
    let beside = program.with_file_name("web");
    if cfg!(debug_assertions) && !beside.is_dir() {
        let up = Path::new("..").join("..").join("web");
        return program.with_file_name(up);
    }
    beside
}

/// Reads a file of the page. It blocks for as long as the disk needs.
pub(crate) fn read(folder: &Path, path: &str) -> Result<Answer, Refusal> {
    let not_found = || {
        Refusal::new(
            404,
            ApiError::new(
                "tray.file_not_found",
                format!("The page has no file {path:?}."),
            )
            .with("path", path),
        )
    };
    let (relative, content_type) = allowed(path).ok_or_else(not_found)?;
    let root = folder.canonicalize().map_err(|error| {
        let folder = folder.display().to_string();
        let sentence = format!(
            "The folder of the page, {folder}, could not be opened ({error}): install the \
             product again."
        );
        let answer = ApiError::new("tray.no_web_folder", sentence)
            .with("folder", folder)
            .with("reason", error.to_string());
        Refusal::new(500, answer)
    })?;
    // Links are followed here, and what they lead to must still lie in the folder.
    let file = root
        .join(relative)
        .canonicalize()
        .ok()
        .filter(|file| file.starts_with(&root) && file.is_file())
        .ok_or_else(not_found)?;
    let unreadable = |reason: String| {
        let sentence = format!("The file {path:?} of the page could not be read ({reason}).");
        let answer = ApiError::new("tray.file_unreadable", sentence)
            .with("path", path)
            .with("reason", reason);
        Refusal::new(500, answer)
    };
    let mut body = Vec::new();
    File::open(file)
        .and_then(|file| file.take(MAX_FILE + 1).read_to_end(&mut body))
        .map_err(|error| unreadable(error.to_string()))?;
    if u64::try_from(body.len()).is_ok_and(|size| size > MAX_FILE) {
        return Err(unreadable("it is larger than 8 MiB".to_owned()));
    }
    Ok(Answer {
        status: 200,
        content_type,
        body,
    })
}

/// The path below the folder and the content type, or nothing when it is not the path of a file of
/// the page. Only plain names pass: no `..`, drive, backslash, percent sign or hidden file.
fn allowed(path: &str) -> Option<(PathBuf, &'static str)> {
    let path = path.strip_prefix('/')?;
    let is_plain = |name: &str| {
        !name.is_empty()
            && !name.starts_with('.')
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    };
    if !path.split('/').all(is_plain) {
        return None;
    }
    let (_, ending) = path.rsplit_once('.')?;
    Some((path.split('/').collect(), content_type(ending)?))
}

/// The type of a file by its ending. A file of any other type is not served.
fn content_type(ending: &str) -> Option<&'static str> {
    Some(match ending {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn plain_paths_are_allowed_with_their_type() {
        let found = allowed("/tray/index.html");
        let expected = Path::new("tray").join("index.html");
        assert_eq!(found, Some((expected, "text/html; charset=utf-8")));
        for (path, expected) in [
            ("/kit/kit.js", "text/javascript; charset=utf-8"),
            ("/a.css", "text/css; charset=utf-8"),
            ("/lang/de.json", "application/json"),
            ("/a-b_c.svg", "image/svg+xml"),
            ("/a.min.png", "image/png"),
            ("/a.ico", "image/x-icon"),
            ("/a.woff2", "font/woff2"),
        ] {
            assert_eq!(allowed(path).map(|(_, kind)| kind), Some(expected));
        }
    }

    #[test]
    fn a_path_that_leads_out_or_is_no_file_of_the_page_is_refused() {
        for path in [
            "",
            "/",
            "index.html",
            "/tray/",
            "/../secret.json",
            "/tray/../../secret.json",
            "//server/share/a.js",
            "/C:/a.js",
            "/a.js:stream",
            "/tray\\a.js",
            "/%2e%2e/a.js",
            "/.git/a.js",
            "/.js",
            "/a.exe",
            "/a.html.",
            "/LICENSE",
        ] {
            assert_eq!(allowed(path), None, "{path}");
        }
    }

    #[test]
    fn only_files_in_the_folder_are_read() {
        let base = std::env::temp_dir().join(format!("bh-tray-files-{}", std::process::id()));
        let web = base.join("web");
        fs::create_dir_all(web.join("folder.js")).unwrap();
        fs::write(web.join("a.js"), "1").unwrap();
        fs::write(base.join("secret.js"), "2").unwrap();
        let large = File::create(web.join("large.js")).unwrap();
        large.set_len(MAX_FILE + 1).unwrap();
        drop(large);

        assert_eq!(read(&web, "/a.js").unwrap().body, b"1");
        let refused = |path: &str| read(&web, path).unwrap_err();
        for path in ["/missing.js", "/folder.js", "/../secret.js"] {
            assert_eq!(refused(path).error.code, "tray.file_not_found", "{path}");
        }
        assert_eq!(refused("/large.js").error.code, "tray.file_unreadable");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("secret.js"), web.join("link.js")).unwrap();
            assert_eq!(refused("/link.js").status, 404);
        }
        let gone = read(&base.join("none"), "/a.js").unwrap_err();
        assert_eq!(gone.error.code, "tray.no_web_folder");
        fs::remove_dir_all(&base).unwrap();
    }
}
