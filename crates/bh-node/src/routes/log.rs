//! Where the log of the service is, and its last lines.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use bh_http::{Access, Method, Request, Response, Router};
use bh_model::error::ApiError;
use serde::{Deserialize, Serialize};

use super::blocking;
use crate::node::Node;
use crate::program::service_name;

const MOST_LINES: usize = 500;
const USUAL_LINES: usize = 100;
/// How much of the end of the file is read. Written as JSON it still fits into one answer.
const TAIL_BYTES: u64 = 256 * 1024;

/// The answer of `GET /local/log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogPlace {
    pub folder: String,
    /// The file that is written to now, with its folder. Older ones lie beside it.
    pub file: String,
}

/// The answer of `GET /local/log/tail?lines=n`: the last lines, the newest at the end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogTail {
    pub lines: Vec<String>,
}

pub(super) fn add(node: &Node, router: &mut Router) {
    router
        .route(
            Method::Get,
            "/local/log",
            Access::Local,
            "Says where the log of the service is.",
            node.handler(place),
        )
        .route(
            Method::Get,
            "/local/log/tail",
            Access::Local,
            "Gives the last lines of the log.",
            node.handler(tail),
        );
}

fn current_file(node: &Node) -> PathBuf {
    let name = format!("{}.log", service_name(node.kind()));
    node.places().log_folder.join(name)
}

async fn place(node: Node, _: Request) -> Response {
    Response::json(&LogPlace {
        folder: node.places().log_folder.display().to_string(),
        file: current_file(&node).display().to_string(),
    })
}

async fn tail(node: Node, request: Request) -> Result<Response, Response> {
    let count = wanted_lines(request.query("lines"))
        .map_err(|problem| Response::from_error(400, problem))?;
    let file = current_file(&node);
    let lines = blocking(move || {
        // The newest lines may still wait in memory.
        bh_log::flush();
        read_tail(&file, count).map_err(|problem| unreadable(&file, &problem))
    })
    .await??;
    Ok(Response::json(&LogTail { lines }))
}

fn wanted_lines(given: Option<&str>) -> Result<usize, ApiError> {
    let Some(given) = given else {
        return Ok(USUAL_LINES);
    };
    given
        .parse()
        .ok()
        .filter(|count| (1..=MOST_LINES).contains(count))
        .ok_or_else(|| {
            ApiError::new(
                "log.bad_line_count",
                format!("The number of lines must be from 1 to {MOST_LINES}."),
            )
            .with("given", given)
            .with("most", MOST_LINES.to_string())
        })
}

fn read_tail(path: &Path, count: usize) -> io::Result<Vec<String>> {
    let mut file = File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
    Ok(last_lines(
        &String::from_utf8_lossy(&bytes),
        start == 0,
        count,
    ))
}

/// `from_start`: whether `text` begins where the file does. If not, its first line is only the
/// rest of one.
fn last_lines(text: &str, from_start: bool, count: usize) -> Vec<String> {
    let whole = if from_start {
        text
    } else {
        text.split_once('\n').map_or("", |(_, rest)| rest)
    };
    let lines: Vec<&str> = whole.lines().collect();
    lines
        .iter()
        .skip(lines.len().saturating_sub(count))
        .map(|line| (*line).to_owned())
        .collect()
}

fn unreadable(file: &Path, problem: &io::Error) -> Response {
    let file = file.display().to_string();
    let (status, code, sentence) = if problem.kind() == io::ErrorKind::NotFound {
        let sentence = format!("There is no log file {file} yet: check the log folder.");
        (404, "log.no_file", sentence)
    } else {
        let sentence = format!(
            "The log file {file} could not be read ({problem}): check its permissions and the disk."
        );
        (500, "log.unreadable", sentence)
    };
    Response::error(status, code, sentence)
        .with_value("path", file)
        .with_value("reason", problem.to_string())
}

#[cfg(test)]
mod tests {
    use bh_http::ClientError;

    use super::*;
    use crate::Service;
    use crate::testing::{Folder, Running};

    #[test]
    fn the_number_of_lines_has_an_upper_end() {
        assert_eq!(wanted_lines(None).unwrap(), 100);
        assert_eq!(wanted_lines(Some("500")).unwrap(), 500);
        for given in ["0", "501", "-1", "", "ten"] {
            let refusal = wanted_lines(Some(given)).unwrap_err();
            assert_eq!(refusal.code, "log.bad_line_count", "{given:?}");
        }
    }

    #[test]
    fn the_last_lines_are_whole_ones() {
        assert_eq!(last_lines("a\nb\nc\n", true, 2), ["b", "c"]);
        assert_eq!(last_lines("a\nb\nc\n", true, 9), ["a", "b", "c"]);
        assert_eq!(last_lines("rest\nb\nc\n", false, 9), ["b", "c"]);
        assert!(last_lines("rest", false, 9).is_empty());
        assert!(last_lines("", true, 9).is_empty());
    }

    #[test]
    fn only_the_end_of_a_large_file_is_read() {
        let folder = Folder::new();
        let path = folder.0.join("large.log");
        let line = "x".repeat(1023);
        let text: String = (0..600).map(|_| format!("{line}\n")).collect();
        std::fs::write(&path, text).unwrap();
        let lines = read_tail(&path, 500).unwrap();
        // The cut falls on the end of a line, whose length cannot be known from there.
        assert_eq!(lines.len(), 255);
        assert!(lines.iter().all(|found| *found == line));
    }

    #[tokio::test]
    async fn the_routes_give_the_file_and_its_lines() {
        let running = Running::start(|_| Service::new()).await;
        let client = &running.client;
        let place: LogPlace = client.get_json("/local/log").await.unwrap();
        assert!(place.file.ends_with("management.log"), "{}", place.file);

        let none = client.get_json::<LogTail>("/local/log/tail").await;
        assert!(
            matches!(&none, Err(ClientError::Refused { status: 404, error }) if error.code == "log.no_file"),
            "{none:?}"
        );
        std::fs::create_dir_all(&place.folder).unwrap();
        std::fs::write(&place.file, "one\ntwo\nthree\n").unwrap();
        let tail: LogTail = client.get_json("/local/log/tail?lines=2").await.unwrap();
        assert_eq!(tail.lines, ["two", "three"]);
    }
}
