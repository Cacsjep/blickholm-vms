//! The files of the page, read from a folder. The path comes from a stranger, so only plain
//! names are looked for, and what is found has to lie in the folder.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::path::segments;
use crate::response::Response;

const MAX_FILE: u64 = 8 * 1024 * 1024;
const INDEX: &str = "index.html";

/// A folder whose files are answered under a prefix.
#[derive(Debug, Clone)]
pub(crate) struct Folder {
    prefix: Vec<String>,
    folder: PathBuf,
}

/// A file somebody asked for; it need not be there.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Wanted {
    folder: PathBuf,
    names: Vec<String>,
}

impl Folder {
    /// `None` when the prefix is not a path of plain names. A slash at its end does not count.
    pub(crate) fn new(url_prefix: &str, folder: PathBuf) -> Option<Self> {
        let mut prefix = segments(url_prefix)?;
        if prefix.last().is_some_and(String::is_empty) {
            prefix.pop();
        }
        let plain = prefix.iter().all(|name| is_plain(name));
        plain.then_some(Self { prefix, folder })
    }

    /// How a listing shows it, such as `/page/*`.
    pub(crate) fn shown(&self) -> String {
        let prefix: String = self.prefix.iter().map(|name| format!("/{name}")).collect();
        format!("{prefix}/*")
    }

    pub(crate) fn prefix_len(&self) -> usize {
        self.prefix.len()
    }

    /// The file a path means, or `None` when the path lies elsewhere or is not plain.
    pub(crate) fn wanted(&self, path: &[String]) -> Option<Wanted> {
        let names = path.strip_prefix(self.prefix.as_slice())?;
        let mut names = names.to_vec();
        // A slash at the end means the folder.
        if names.last().is_some_and(String::is_empty) {
            names.pop();
            names.push(INDEX.to_owned());
        }
        names.iter().all(|name| is_plain(name)).then(|| Wanted {
            folder: self.folder.clone(),
            names,
        })
    }
}

/// Windows ignores a dot at the end of a name, and one at the start hides a file.
fn is_plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The answer with the file; `None` when there is no such file, and a reason in the log when it
/// is there and cannot be sent.
pub(crate) async fn read(wanted: Wanted) -> Option<Response> {
    // Reading blocks, so it happens on a thread made for that.
    let found = tokio::task::spawn_blocking(move || {
        let shown = wanted.names.join("/");
        (load(&wanted), shown)
    });
    match found.await {
        Ok((Ok(found), _)) => found.map(|(kind, bytes)| Response::page_file(kind, bytes)),
        Ok((Err(error), shown)) => {
            bh_log::warn!("The file {shown} of the page could not be sent: {error}");
            None
        }
        Err(ended) => {
            bh_log::error!("Reading a file of the page failed: {ended}");
            None
        }
    }
}

fn load(wanted: &Wanted) -> io::Result<Option<(&'static str, Vec<u8>)>> {
    let mut path = wanted.folder.clone();
    path.extend(&wanted.names);
    if path.is_dir() {
        path.push(INDEX);
    }
    let Some(kind) = content_type(&path) else {
        return Ok(None);
    };
    let path = match path.canonicalize() {
        Ok(path) => path,
        Err(error) if is_missing(&error) && wanted.folder.is_dir() => return Ok(None),
        Err(error) if is_missing(&error) => {
            let folder = wanted.folder.display();
            return Err(io::Error::other(format!("the folder {folder} is missing")));
        }
        Err(error) => return Err(error),
    };
    // A link in the folder can lead out of it.
    if !path.starts_with(wanted.folder.canonicalize()?) || !path.is_file() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    File::open(&path)?
        .take(MAX_FILE.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_FILE {
        return Err(io::Error::other("it is larger than 8 MiB"));
    }
    Ok(Some((kind, bytes)))
}

fn is_missing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

/// `None` for a kind of file the page has not: it is not sent.
fn content_type(path: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()? {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "webmanifest" => "application/manifest+json",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// `web` with a page in it and a file beside it, removed at the end.
    struct Page(PathBuf);

    impl Page {
        fn new() -> Self {
            let base = std::env::temp_dir().join(crate::tests::unique());
            fs::create_dir_all(base.join("web").join("js")).unwrap();
            fs::write(base.join("secret.json"), "{}").unwrap();
            let web = base.join("web");
            fs::write(web.join("index.html"), "<p>").unwrap();
            fs::write(web.join("js").join("a-b_c.min.js"), "1").unwrap();
            fs::write(web.join("notes.txt"), "x").unwrap();
            Self(base)
        }

        async fn get(&self, prefix: &str, path: &str) -> Option<Response> {
            let folder = Folder::new(prefix, self.0.join("web")).unwrap();
            read(folder.wanted(&segments(path)?)?).await
        }
    }

    impl Drop for Page {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn files_and_the_index_of_a_folder_are_sent() {
        let page = Page::new();
        for (prefix, path, body) in [
            ("/", "/", "<p>"),
            ("/", "/index.html", "<p>"),
            ("/", "/js/a-b_c.min.js", "1"),
            ("/ui", "/ui", "<p>"),
            ("/ui/", "/ui/", "<p>"),
            ("/ui", "/ui/js/a-b_c.min.js", "1"),
        ] {
            let answer = page.get(prefix, path).await;
            let answer = answer.unwrap_or_else(|| panic!("{prefix} {path} was not found"));
            assert_eq!((answer.status(), answer.body()), (200, body.as_bytes()));
        }
    }

    #[tokio::test]
    async fn nothing_else_is_sent() {
        let page = Page::new();
        for path in [
            "/ui/missing.js",
            "/ui/js",
            "/ui/js/",
            "/ui/index.html/",
            "/ui/index.html.",
            "/ui/notes.txt",
            "/ui/../secret.json",
            "/ui/%2e%2e/secret.json",
            "/ui/..%5csecret.json",
            "/ui//index.html",
            "/ui/C:/index.html",
            "/ui/a%20b.js",
            "/index.html",
            "/uix/index.html",
        ] {
            assert_eq!(page.get("/ui", path).await, None, "{path}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_does_not_lead_out_of_the_folder() {
        let page = Page::new();
        let link = page.0.join("web").join("link.json");
        std::os::unix::fs::symlink(page.0.join("secret.json"), link).unwrap();
        assert_eq!(page.get("/", "/link.json").await, None);
    }

    #[tokio::test]
    async fn a_file_that_is_too_large_is_not_sent() {
        let page = Page::new();
        let file = File::create(page.0.join("web").join("large.png")).unwrap();
        file.set_len(MAX_FILE).unwrap();
        let answer = page.get("/", "/large.png").await.unwrap();
        assert_eq!(answer.body().len(), 8 * 1024 * 1024);
        file.set_len(MAX_FILE + 1).unwrap();
        assert_eq!(page.get("/", "/large.png").await, None);
    }

    #[test]
    fn a_prefix_is_a_plain_path() {
        for (prefix, shown) in [("/", "/*"), ("/ui", "/ui/*"), ("/ui/", "/ui/*")] {
            let folder = Folder::new(prefix, PathBuf::new()).unwrap();
            assert_eq!(folder.shown(), shown);
        }
        for bad in ["", "ui", "//", "/a//b", "/{a}", "/.."] {
            assert!(Folder::new(bad, PathBuf::new()).is_none(), "{bad}");
        }
    }
}
