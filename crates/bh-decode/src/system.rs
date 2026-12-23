//! Loading a library of the system: one [`Module`] with the same functions on both systems.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub(crate) use unix::Module;
#[cfg(windows)]
pub(crate) use windows::Module;

#[cfg(test)]
mod tests {
    use super::Module;

    #[test]
    fn a_missing_library_is_refused_with_a_reason() {
        let path = std::env::temp_dir().join("bh-decode-there-is-no-such-library");
        assert!(Module::open(&path).is_err_and(|reason| !reason.is_empty()));
    }
}
