use std::sync::atomic::{AtomicU32, Ordering};

use p12_keystore::{Certificate, KeyStore, KeyStoreEntry, PrivateKey, PrivateKeyChain};

use super::*;

/// A folder of its own for one test, removed when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "bh-tls-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    /// The names of the files in it, sorted.
    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn names() -> Vec<String> {
    vec!["vms.example".to_owned(), "192.0.2.7".to_owned()]
}

/// A pair valid from `from` to `until` days around now.
fn pair(from: i64, until: i64) -> Pair {
    make::self_signed(&names(), now() + from * DAY, now() + until * DAY).unwrap()
}

fn replace_with(folder: &Folder, cert: &Pair, key: &Pair) -> Result<Identity, TlsError> {
    replace_from_pem(
        &folder.0,
        cert.cert_pem().as_bytes(),
        key.key_pem().as_bytes(),
    )
}

#[test]
fn a_made_identity_loads_again() {
    let folder = Folder::new();
    // A folder that is not there yet is made.
    let inner = folder.path("tls");
    let made = load_or_create(&inner, &names()).unwrap();
    assert_eq!(made.info().names, names());
    assert!(made.info().self_signed);
    assert!(made.check_validity(now()).is_ok());
    assert!(made.check_validity(now() + 3650 * DAY).is_ok());
    assert!(made.check_validity(now() + 3653 * DAY).is_err());

    let loaded = load_or_create(&inner, &["other.example".to_owned()]).unwrap();
    assert_eq!(loaded.info(), made.info());
}

#[test]
fn half_a_pair_is_refused_and_left_alone() {
    for (there, missing) in [("cert.pem", "key.pem"), ("key.pem", "cert.pem")] {
        let folder = Folder::new();
        load_or_create(&folder.0, &names()).unwrap();
        fs::remove_file(folder.path(missing)).unwrap();
        let before = folder.text(there);

        let problem = load_or_create(&folder.0, &names()).unwrap_err();
        assert!(matches!(problem, TlsError::HalfPair { .. }), "{problem}");
        assert!(problem.to_string().contains(missing));
        assert_eq!(folder.text(there), before);
        assert_eq!(folder.files(), [there]);
    }
}

#[test]
fn an_unreadable_file_is_named_and_left_alone() {
    for name in ["cert.pem", "key.pem"] {
        for content in ["hello".to_owned(), "x".repeat(LARGEST_FILE + 1)] {
            let folder = Folder::new();
            load_or_create(&folder.0, &names()).unwrap();
            fs::write(folder.path(name), &content).unwrap();

            let problem = load_or_create(&folder.0, &names()).unwrap_err();
            assert!(problem.to_string().contains(name), "{problem}");
            assert_eq!(folder.text(name), content);
        }
    }
}

#[test]
fn a_new_pair_replaces_the_old_one_which_is_kept_once() {
    let folder = Folder::new();
    load_or_create(&folder.0, &names()).unwrap();
    for _ in 0..2 {
        let (old_cert, old_key) = (folder.text("cert.pem"), folder.text("key.pem"));
        let new = pair(-1, 30);
        let replaced = replace_with(&folder, &new, &new).unwrap();
        let loaded = load_or_create(&folder.0, &names()).unwrap();
        assert_eq!(loaded.fingerprint(), replaced.fingerprint());
        assert_eq!(folder.text("cert.previous.pem"), old_cert);
        assert_eq!(folder.text("key.previous.pem"), old_key);
        assert_eq!(
            folder.files(),
            [
                "cert.pem",
                "cert.previous.pem",
                "key.pem",
                "key.previous.pem"
            ]
        );
    }
}

#[test]
fn a_bad_pair_is_refused_and_the_old_one_still_loads() {
    let folder = Folder::new();
    let old = load_or_create(&folder.0, &names()).unwrap();
    let (good, expired, early) = (pair(-1, 30), pair(-30, -1), pair(1, 30));

    assert!(matches!(
        replace_with(&folder, &good, &expired),
        Err(TlsError::WrongKey)
    ));
    assert!(matches!(
        replace_with(&folder, &expired, &expired),
        Err(TlsError::Expired { .. })
    ));
    assert!(matches!(
        replace_with(&folder, &early, &early),
        Err(TlsError::NotYetValid { .. })
    ));

    assert_eq!(folder.files(), ["cert.pem", "key.pem"]);
    let loaded = load_or_create(&folder.0, &names()).unwrap();
    assert_eq!(loaded.fingerprint(), old.fingerprint());
}

#[test]
fn an_expired_certificate_in_use_still_loads() {
    let folder = Folder::new();
    let expired = pair(-30, -1);
    store(&folder.0, &expired).unwrap();
    let loaded = load_or_create(&folder.0, &names()).unwrap();
    assert_eq!(
        loaded.fingerprint(),
        expired.identity().unwrap().fingerprint()
    );
}

#[test]
fn an_exchange_cut_off_between_the_renames_is_finished() {
    let folder = Folder::new();
    load_or_create(&folder.0, &names()).unwrap();
    let new = pair(-1, 30);
    fs::write(folder.path("key.pem"), new.key_pem()).unwrap();
    fs::write(folder.path("cert.new.pem"), new.cert_pem()).unwrap();

    let expected = new.identity().unwrap();
    for _ in 0..2 {
        let loaded = load_or_create(&folder.0, &names()).unwrap();
        assert_eq!(loaded.fingerprint(), expected.fingerprint());
        assert_eq!(folder.files(), ["cert.pem", "key.pem"]);
    }
}

#[test]
fn an_exchange_cut_off_before_the_renames_leaves_the_old_pair() {
    let folder = Folder::new();
    let old = load_or_create(&folder.0, &names()).unwrap();
    let new = pair(-1, 30);
    fs::write(folder.path("key.new.pem"), new.key_pem()).unwrap();
    fs::write(folder.path("cert.new.pem"), new.cert_pem()).unwrap();

    let loaded = load_or_create(&folder.0, &names()).unwrap();
    assert_eq!(loaded.fingerprint(), old.fingerprint());
    assert_eq!(folder.files(), ["cert.pem", "key.pem"]);
}

#[test]
fn a_pfx_file_replaces_the_pair_with_the_right_password_only() {
    let folder = Folder::new();
    let old = load_or_create(&folder.0, &names()).unwrap();
    let new = pair(-1, 30);
    let mut store = KeyStore::new();
    store.add_entry(
        "service",
        KeyStoreEntry::PrivateKeyChain(PrivateKeyChain::new(
            b"1".to_vec(),
            PrivateKey::from_der(new.key.secret_pkcs8_der()).unwrap(),
            [Certificate::from_der(&new.chain[0]).unwrap()],
        )),
    );
    let pfx = store.writer("right").write().unwrap();

    let problem = replace_from_pfx(&folder.0, &pfx, "wrong").unwrap_err();
    assert!(matches!(problem, TlsError::BadPfx), "{problem}");
    let loaded = load_or_create(&folder.0, &names()).unwrap();
    assert_eq!(loaded.fingerprint(), old.fingerprint());

    let replaced = replace_from_pfx(&folder.0, &pfx, "right").unwrap();
    assert_eq!(
        replaced.fingerprint(),
        new.identity().unwrap().fingerprint()
    );
    let loaded = load_or_create(&folder.0, &names()).unwrap();
    assert_eq!(loaded.fingerprint(), replaced.fingerprint());
}

#[cfg(unix)]
#[test]
fn only_the_service_can_read_the_key() {
    use std::os::unix::fs::PermissionsExt;

    let folder = Folder::new();
    load_or_create(&folder.0, &names()).unwrap();
    let new = pair(-1, 30);
    replace_with(&folder, &new, &new).unwrap();
    for name in ["key.pem", "key.previous.pem"] {
        let mode = fs::metadata(folder.path(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
}
