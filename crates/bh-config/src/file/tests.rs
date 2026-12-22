use std::sync::atomic::{AtomicU32, Ordering};

use bh_model::fingerprint::Fingerprint;

use super::*;

const KINDS: [ServiceKind; 2] = [ServiceKind::Management, ServiceKind::Recording];

/// A folder of its own for one test, removed when the test ends, also when it fails.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("bh-config-{}-{number}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn file(&self) -> PathBuf {
        self.0.join("settings.json")
    }

    fn holding(text: &str) -> Self {
        let folder = Self::new();
        fs::write(folder.file(), text).unwrap();
        folder
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn full() -> Settings {
    Settings {
        port: 9000,
        database: Some(Database {
            host: "db.vms.example".to_owned(),
            port: 5433,
            name: "vms".to_owned(),
            user: "vms".to_owned(),
            password: "not-a-real-one".to_owned(),
        }),
        management: Some(Management {
            address: "vms.example:7443".to_owned(),
            fingerprint: Some(Fingerprint::parse(&"ab".repeat(32)).unwrap()),
        }),
        role: None,
    }
}

/// The sentence with which a file of this content is refused.
fn refusal(text: &str) -> String {
    let folder = Folder::holding(text);
    let sentence = load(&folder.file(), ServiceKind::Management)
        .unwrap_err()
        .to_string();
    assert!(sentence.contains("settings.json"), "{sentence}");
    sentence
}

#[test]
fn defaults_have_the_port_of_the_kind() {
    assert_eq!(Settings::defaults(ServiceKind::Management).port, 7443);
    assert_eq!(Settings::defaults(ServiceKind::Recording).port, 7444);
    for kind in KINDS {
        let defaults = Settings::defaults(kind);
        assert!(defaults.database.is_none() && defaults.management.is_none());
        assert!(defaults.check(kind).is_ok());
    }
}

#[test]
fn a_missing_file_and_an_empty_object_give_the_defaults() {
    let missing = Folder::new();
    let empty = Folder::holding("{}");
    let marked = Folder::holding("\u{feff}{}");
    for kind in KINDS {
        for folder in [&missing, &empty, &marked] {
            let loaded = load(&folder.file(), kind).unwrap();
            assert_eq!(loaded, Settings::defaults(kind));
        }
    }
}

#[test]
fn unknown_fields_are_refused_by_name() {
    for text in [
        r#"{"colour":1}"#,
        r#"{"database":{"colour":1}}"#,
        r#"{"management":{"colour":1}}"#,
    ] {
        assert!(refusal(text).contains("colour"), "{text}");
    }
}

#[test]
fn broken_json_and_a_large_file_are_refused() {
    assert!(refusal("{\"port\":").contains("not valid JSON"));
    let large = format!("{{}}{}", " ".repeat(LARGEST_FILE));
    assert!(refusal(&large).contains("64 KiB"));
}

#[test]
fn a_value_of_the_wrong_type_is_not_repeated() {
    let sentence = refusal(r#"{"database":{"password":918273645}}"#);
    assert!(sentence.contains("wrong type"), "{sentence}");
    assert!(!sentence.contains("918273645"), "{sentence}");
    let sentence = refusal(r#"{"database":"postgres://u:hunter2@vms.example"}"#);
    assert!(!sentence.contains("hunter2"), "{sentence}");
}

#[test]
fn every_rule_has_its_refusal() {
    type Break = fn(&mut Settings);
    let cases: [(Break, &str); 8] = [
        (|s| s.port = 0, "port is 0"),
        (
            |s| s.database.as_mut().unwrap().port = 0,
            "database port is 0",
        ),
        (
            |s| s.database.as_mut().unwrap().host.clear(),
            "host is empty",
        ),
        (
            |s| s.database.as_mut().unwrap().name.clear(),
            "name is empty",
        ),
        (
            |s| s.database.as_mut().unwrap().user.clear(),
            "user is empty",
        ),
        (
            |s| s.database.as_mut().unwrap().host = "a".repeat(256),
            "host is too long",
        ),
        (
            |s| s.database.as_mut().unwrap().name = "a".repeat(256),
            "name is too long",
        ),
        (
            |s| s.database.as_mut().unwrap().user = "a".repeat(256),
            "user is too long",
        ),
    ];
    for (spoil, expected) in cases {
        let mut settings = full();
        spoil(&mut settings);
        let sentence = settings
            .check(ServiceKind::Management)
            .unwrap_err()
            .to_string();
        assert!(sentence.contains(expected), "{sentence}");
    }
}

#[test]
fn the_management_address_is_host_and_port() {
    let mut settings = full();
    let mut check = |address: &str| {
        settings.management.as_mut().unwrap().address = address.to_owned();
        settings.check(ServiceKind::Recording)
    };
    for good in ["vms.example:1", "192.0.2.1:65535", "[2001:db8::1]:7443"] {
        assert!(check(good).is_ok(), "{good}");
    }
    for bad in [
        "",
        "vms.example",
        "vms.example:0",
        "vms.example:65536",
        ":7443",
        "v ms:7443",
    ] {
        assert!(check(bad).is_err(), "{bad:?} was accepted");
    }
}

#[test]
fn load_applies_the_rules_and_names_the_file() {
    assert!(refusal(r#"{"port":0}"#).contains("port is 0"));
    assert!(refusal(r#"{"database":{}}"#).contains("host is empty"));
    assert!(refusal(r#"{"management":{}}"#).contains("management server"));
}

#[test]
fn saved_settings_are_read_back() {
    let folder = Folder::new();
    // A folder that does not exist yet, then a second write over the first.
    let path = folder.0.join("new").join("settings.json");
    save(&path, &Settings::defaults(ServiceKind::Recording)).unwrap();
    save(&path, &full()).unwrap();
    assert_eq!(load(&path, ServiceKind::Management).unwrap(), full());
    assert_eq!(fs::read_dir(folder.0.join("new")).unwrap().count(), 1);
}

#[test]
fn the_role_is_of_a_recording_server_only() {
    let folder = Folder::new();
    let mut settings = Settings::defaults(ServiceKind::Recording);
    save(&folder.file(), &settings).unwrap();
    assert!(!fs::read_to_string(folder.file()).unwrap().contains("role"));

    settings.role = Some(RecordingRole::Failover);
    save(&folder.file(), &settings).unwrap();
    assert_eq!(
        load(&folder.file(), ServiceKind::Recording).unwrap(),
        settings
    );
    let refused = load(&folder.file(), ServiceKind::Management).unwrap_err();
    assert_eq!(refused.code(), "settings.role_on_management");
}

#[test]
fn save_refuses_what_load_would_refuse_and_keeps_the_old_file() {
    let folder = Folder::new();
    save(&folder.file(), &full()).unwrap();
    let mut bad = full();
    bad.port = 0;
    assert!(save(&folder.file(), &bad).is_err());
    let mut large = full();
    large.database.as_mut().unwrap().password = "a".repeat(LARGEST_FILE);
    assert!(matches!(
        save(&folder.file(), &large),
        Err(ConfigError::TooLarge { .. })
    ));
    assert_eq!(
        load(&folder.file(), ServiceKind::Management).unwrap(),
        full()
    );
}

#[test]
#[cfg(unix)]
fn the_saved_file_is_private() {
    use std::os::unix::fs::PermissionsExt;

    let folder = Folder::new();
    save(&folder.file(), &full()).unwrap();
    let mode = fs::metadata(folder.file()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn debug_hides_the_password() {
    let shown = format!("{:?}", full());
    assert!(shown.contains("***"), "{shown}");
    assert!(!shown.contains("not-a-real-one"), "{shown}");
}
