//! What the tray app itself says, in the language of the person. The texts come from the language
//! files of the page, `lang/<language>.json` in its folder; here are only their keys.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::Arc;

use bh_model::error::ApiError;
use serde::{Deserialize, Serialize};

use crate::{files, system};

/// The keys of the texts that only the tray app uses.
pub(crate) mod key {
    pub(crate) const MANAGEMENT: &str = "tray.native.service.management";
    pub(crate) const RECORDING: &str = "tray.native.service.recording";
    pub(crate) const MANAGEMENT_WINDOW: &str = "tray.native.window.management";
    pub(crate) const RECORDING_WINDOW: &str = "tray.native.window.recording";

    pub(crate) const OPEN: &str = "tray.native.menu.open";
    pub(crate) const RESTART: &str = "tray.native.menu.restart";
    pub(crate) const LOG: &str = "tray.native.menu.log";
    pub(crate) const EXIT: &str = "tray.native.menu.exit";

    pub(crate) const ASKING: &str = "tray.native.state.asking";
    pub(crate) const RUNNING: &str = "tray.native.state.running";
    pub(crate) const REASON: &str = "tray.native.state.reason";
    pub(crate) const NO_ANSWER: &str = "tray.native.state.no_answer";
    pub(crate) const NOT_INSTALLED: &str = "tray.native.state.not_installed";
    pub(crate) const STOPPED: &str = "tray.native.state.stopped";
    pub(crate) const STARTING: &str = "tray.native.state.starting";
    pub(crate) const STOPPING: &str = "tray.native.state.stopping";

    pub(crate) const BAD_START: &str = "tray.native.message.bad_start";
    pub(crate) const NO_USER_FOLDER: &str = "tray.native.message.no_user_folder";
    pub(crate) const NO_LOCK: &str = "tray.native.message.no_lock";
    pub(crate) const NO_THREADS: &str = "tray.native.message.no_threads";
    pub(crate) const NO_ICON: &str = "tray.native.message.no_icon";
    pub(crate) const NO_LOG_FOLDER: &str = "tray.native.message.no_log_folder";
    pub(crate) const NO_WINDOW: &str = if cfg!(windows) {
        "tray.native.message.no_window.windows"
    } else {
        "tray.native.message.no_window.linux"
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Language {
    En,
    De,
}

/// Holds the short name of the language that was chosen.
const CHOICE: &str = "language";

impl Language {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::De => "de",
        }
    }

    /// From a short name such as `de`, or the name of a locale such as `de_AT.UTF-8` or `de-CH`.
    pub(crate) fn parse(name: &str) -> Option<Self> {
        let first = name.split(['-', '_', '.', '@']).next()?;
        [Self::En, Self::De]
            .into_iter()
            .find(|language| first.eq_ignore_ascii_case(language.code()))
    }

    /// The language that was chosen in the page, otherwise that of the system, otherwise English.
    pub(crate) fn current(user_folder: Option<&Path>) -> Self {
        user_folder
            .and_then(|folder| std::fs::read_to_string(folder.join(CHOICE)).ok())
            .and_then(|chosen| Self::parse(chosen.trim()))
            .or_else(system::language)
            .unwrap_or(Self::En)
    }

    /// Keeps the choice for the next start.
    pub(crate) fn save(self, user_folder: &Path) -> io::Result<()> {
        std::fs::create_dir_all(user_folder)?;
        std::fs::write(user_folder.join(CHOICE), self.code())
    }
}

type Values = BTreeMap<String, String>;

/// Something to say: the key of its text and what the text needs filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Message {
    pub(crate) key: &'static str,
    pub(crate) values: Values,
}

impl Message {
    pub(crate) fn new(key: &'static str) -> Self {
        Self {
            key,
            values: Values::new(),
        }
    }

    pub(crate) fn with(mut self, name: &str, value: impl ToString) -> Self {
        self.values.insert(name.to_owned(), value.to_string());
        self
    }
}

/// The texts of one language, and the English ones for what it lacks.
#[derive(Clone)]
pub(crate) struct Texts {
    pub(crate) language: Language,
    own: Arc<Values>,
    english: Arc<Values>,
}

impl Texts {
    /// Reads the files. It blocks for as long as the disk needs. A file that cannot be read is
    /// logged and counts as empty.
    pub(crate) fn load(web_folder: &Path, language: Language) -> Self {
        let english = Arc::new(read(web_folder, Language::En));
        let own = if language == Language::En {
            Arc::clone(&english)
        } else {
            Arc::new(read(web_folder, language))
        };
        Self {
            language,
            own,
            english,
        }
    }

    /// The same in English, for the log.
    pub(crate) fn in_english(&self) -> Self {
        Self {
            language: Language::En,
            own: Arc::clone(&self.english),
            english: Arc::clone(&self.english),
        }
    }

    fn find(&self, key: &str) -> Option<&str> {
        let found = self.own.get(key).or_else(|| self.english.get(key));
        found.map(String::as_str)
    }

    /// The text of a message. Without one it is the key, and behind it the values, so that a cause
    /// is not lost.
    pub(crate) fn say(&self, message: &Message) -> String {
        if let Some(text) = self.find(message.key) {
            return fill(text, &message.values);
        }
        let values: Vec<&str> = message.values.values().map(String::as_str).collect();
        if values.is_empty() {
            message.key.to_owned()
        } else {
            format!("{} ({})", message.key, values.join(", "))
        }
    }

    /// The text of something that a service or a client said, as the page finds it: `area` is
    /// `error` or `activity`. Without one it is the sentence that came with it.
    pub(crate) fn cause(&self, area: &str, cause: &ApiError) -> String {
        self.find(&format!("{area}.{}", cause.code))
            .map_or_else(|| cause.error.clone(), |text| fill(text, &cause.values))
    }
}

fn read(web_folder: &Path, language: Language) -> Values {
    let path = format!("/lang/{}.json", language.code());
    let read = files::read(web_folder, &path)
        .map_err(|refusal| refusal.error.error)
        .and_then(|file| serde_json::from_slice(&file.body).map_err(|error| error.to_string()));
    read.unwrap_or_else(|problem| {
        bh_log::warn!(
            "The texts {path} in {} cannot be used: {problem}",
            web_folder.display()
        );
        Values::new()
    })
}

/// Puts the values in the place of their `{name}`. A name without a value stays as it is, and what
/// a value contains is not looked at again.
fn fill(text: &str, values: &Values) -> String {
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        filled.push_str(before);
        let found = after
            .split_once('}')
            .and_then(|(name, tail)| Some((values.get(name)?, tail)));
        if let Some((value, tail)) = found {
            filled.push_str(value);
            rest = tail;
        } else {
            filled.push('{');
            rest = after;
        }
    }
    filled.push_str(rest);
    filled
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The language files of the repository.
    pub(crate) fn repository(language: Language) -> Texts {
        let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web");
        Texts::load(&web, language)
    }

    #[test]
    fn the_language_files_have_every_key() {
        let mut missing = Vec::new();
        for language in [Language::En, Language::De] {
            let texts = repository(language);
            for key in [
                key::MANAGEMENT,
                key::RECORDING,
                key::MANAGEMENT_WINDOW,
                key::RECORDING_WINDOW,
                key::OPEN,
                key::RESTART,
                key::LOG,
                key::EXIT,
                key::ASKING,
                key::RUNNING,
                key::REASON,
                key::NO_ANSWER,
                key::NOT_INSTALLED,
                key::STOPPED,
                key::STARTING,
                key::STOPPING,
                key::BAD_START,
                key::NO_USER_FOLDER,
                key::NO_LOCK,
                key::NO_THREADS,
                key::NO_ICON,
                key::NO_LOG_FOLDER,
                "tray.native.message.no_window.windows",
                "tray.native.message.no_window.linux",
            ] {
                if !texts.own.contains_key(key) {
                    missing.push(format!("{}: {key}", language.code()));
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn values_are_put_in_once() {
        let values = Message::new("").with("a", "{b}").with("b", "2").values;
        assert_eq!(fill("{a} and {b}", &values), "{b} and 2");
        assert_eq!(fill("{c} {b", &values), "{c} {b");
        assert_eq!(fill("{ {b}}", &values), "{ 2}");
        assert_eq!(fill("nothing", &values), "nothing");
    }

    #[test]
    fn what_a_language_lacks_is_english_and_then_the_key() {
        let one =
            |key: &str, text: &str| Arc::new(Values::from([(key.to_owned(), text.to_owned())]));
        let texts = Texts {
            language: Language::De,
            own: one(key::OPEN, "Öffnen"),
            english: one(key::EXIT, "Exit"),
        };
        assert_eq!(texts.say(&Message::new(key::OPEN)), "Öffnen");
        assert_eq!(texts.say(&Message::new(key::EXIT)), "Exit");
        assert_eq!(texts.say(&Message::new(key::LOG)), key::LOG);
        let failed = Message::new(key::NO_ICON).with("reason", "why");
        assert_eq!(texts.say(&failed), format!("{} (why)", key::NO_ICON));
        assert_eq!(texts.in_english().say(&Message::new(key::OPEN)), key::OPEN);
    }

    #[test]
    fn a_cause_has_the_text_of_the_page_or_its_own_sentence() {
        let english = Values::from([("error.a.b".to_owned(), "No {what}.".to_owned())]);
        let texts = Texts {
            language: Language::En,
            own: Arc::new(english),
            english: Arc::default(),
        };
        let known = ApiError::new("a.b", "Sentence.").with("what", "port");
        assert_eq!(texts.cause("error", &known), "No port.");
        assert_eq!(texts.cause("activity", &known), "Sentence.");
    }

    #[test]
    fn a_locale_names_its_language() {
        for name in ["de", "de_AT.UTF-8", "de-CH", "DE"] {
            assert_eq!(Language::parse(name), Some(Language::De), "{name}");
        }
        assert_eq!(Language::parse("en_GB"), Some(Language::En));
        for name in ["", "C.UTF-8", "fr_FR", "deu"] {
            assert_eq!(Language::parse(name), None, "{name}");
        }
    }

    #[test]
    fn the_choice_is_kept() {
        let name = format!("bh-tray-texts-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        for language in [Language::De, Language::En] {
            language.save(&folder).unwrap();
            assert_eq!(Language::current(Some(&folder)), language);
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
