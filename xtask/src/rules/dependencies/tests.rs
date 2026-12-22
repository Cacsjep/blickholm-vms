use std::collections::BTreeSet;

use super::{homes, layers, xtask};
use crate::finding::Finding;
use crate::manifest::{Dependency, Kind, Manifest};
use crate::workspace::Member;

fn dependency(package: &str, kind: Kind) -> Dependency {
    Dependency {
        package: package.to_owned(),
        kind,
        line: 7,
    }
}

fn member(name: &str, layer: Option<u8>, packages: &[&str]) -> Member {
    let dependencies = packages
        .iter()
        .map(|package| dependency(package, Kind::Normal))
        .collect();
    Member {
        folder: format!("crates/{name}"),
        manifest: Manifest {
            name: Some(name.to_owned()),
            layer,
            dependencies,
        },
        source: None,
    }
}

fn with_kind(mut member: Member, package: &str, kind: Kind) -> Member {
    member.manifest.dependencies.push(dependency(package, kind));
    member
}

/// The base of every case: two crates of layer 1 beside the model.
fn base() -> Vec<Member> {
    vec![
        member("bh-model", Some(0), &["serde"]),
        member("bh-log", Some(1), &["bh-model"]),
        member("bh-db", Some(1), &["bh-model", "bh-log"]),
        member("bh-management", Some(2), &["bh-db", "bh-log", "bh-model"]),
    ]
}

fn layers_with(extra: Member) -> Vec<Finding> {
    let mut crates = base();
    crates.push(extra);
    layers(&crates)
}

#[test]
fn the_planned_layout_is_allowed() {
    assert_eq!(layers(&base()), Vec::<Finding>::new());
}

#[test]
fn a_missing_layer_is_found() {
    assert_eq!(layers_with(member("bh-x", None, &[])).len(), 1);
}

#[test]
fn a_name_without_the_prefix_is_found() {
    assert_eq!(layers_with(member("model", Some(0), &[])).len(), 1);
}

#[test]
fn a_crate_names_only_lower_layers() {
    let same = member("bh-recording", Some(2), &["bh-management"]);
    assert_eq!(layers_with(same).len(), 1);
    let higher = member("bh-base", Some(0), &["bh-db"]);
    assert_eq!(layers_with(higher).len(), 1);
}

#[test]
fn layers_2_and_3_name_any_lower_layer() {
    let mut crates = base();
    crates.push(member("bh-http", Some(2), &["bh-model", "bh-db"]));
    let lower = &["bh-model", "bh-db", "bh-http"];
    crates.push(member("bh-tray", Some(3), lower));
    assert_eq!(layers(&crates), Vec::<Finding>::new());
}

#[test]
fn layer_1_names_layer_0_and_the_log() {
    let mut crates = base();
    crates.push(member("bh-rights", Some(0), &["bh-model"]));
    let lower = &["bh-model", "bh-rights", "bh-log"];
    crates.push(member("bh-archive", Some(1), lower));
    assert_eq!(layers(&crates), Vec::<Finding>::new());

    let found = layers_with(member("bh-http", Some(1), &["bh-model", "bh-log", "bh-db"]));
    assert_eq!(found.len(), 1);
    assert!(found.iter().all(|f| f.text.contains("`bh-db`")));
}

#[test]
fn layer_0_names_only_the_model() {
    let mut crates = base();
    crates.push(member("bh-media", Some(0), &["bh-model"]));
    assert_eq!(layers(&crates), Vec::<Finding>::new());
    crates.push(member("bh-mp4", Some(0), &["bh-media"]));
    assert_eq!(layers(&crates).len(), 1);
}

#[test]
fn the_model_names_no_crate_of_ours() {
    let crates = [
        member("bh-model", Some(0), &["bh-rights"]),
        member("bh-rights", Some(0), &[]),
    ];
    assert_eq!(layers(&crates).len(), 1);
}

#[test]
fn the_log_names_no_crate_of_its_layer() {
    let crates = [
        member("bh-model", Some(0), &[]),
        member("bh-db", Some(1), &[]),
        member("bh-log", Some(1), &["bh-model", "bh-db"]),
    ];
    assert_eq!(layers(&crates).len(), 1);
}

#[test]
fn a_crate_of_ours_that_is_not_there_is_found() {
    assert_eq!(layers_with(member("bh-x", Some(2), &["bh-gone"])).len(), 1);
}

#[test]
fn build_dependencies_count_and_dev_dependencies_do_not() {
    let plain = || member("bh-http", Some(1), &[]);
    let build = with_kind(plain(), "bh-db", Kind::Build);
    assert_eq!(layers_with(build).len(), 1);
    let dev = with_kind(plain(), "bh-db", Kind::Dev);
    assert_eq!(layers_with(dev).len(), 0);
}

#[test]
fn an_outside_crate_in_two_crates_is_found_for_each() {
    let crates = [
        member("bh-a", Some(1), &["rustls", "serde"]),
        member("bh-b", Some(1), &["rustls", "serde"]),
        member("bh-c", Some(1), &["other"]),
    ];
    let shared = BTreeSet::from(["serde".to_owned()]);
    let found = homes(&crates, &shared);
    let paths: Vec<&str> = found.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["crates/bh-a/Cargo.toml", "crates/bh-b/Cargo.toml"]
    );
}

#[test]
fn one_crate_may_name_its_outside_crate_twice() {
    let twice = with_kind(member("bh-a", Some(1), &["cc"]), "cc", Kind::Build);
    let test_only = with_kind(member("bh-b", Some(1), &[]), "cc", Kind::Dev);
    assert_eq!(homes(&[twice, test_only], &BTreeSet::new()).len(), 0);
}

#[test]
fn xtask_has_no_dependency_of_any_kind() {
    assert_eq!(xtask(&Manifest::default()).len(), 0);
    let member = with_kind(member("xtask", None, &["serde"]), "tempfile", Kind::Dev);
    assert_eq!(xtask(&member.manifest).len(), 2);
}
