// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
use std::collections::BTreeMap;
use std::fs;
use vlie_test_support as _;

use std::path::Path;
#[cfg(unix)]
use vlie_project_model::model::ProjectConfig;
use vlie_sync_inputs::{BuildInput, InputChange, hash_build_input};
#[cfg(unix)]
use vlie_sync_inputs::{
    Freshness, StaleInput, check_model, collect_build_file_hashes, model_freshness,
    referenced_build_inputs, stale_anchors,
};

/// The digest of `input`, which is a regular file.
fn digest_of(input: &BuildInput) -> &str {
    match input {
        BuildInput::Regular(digest) => digest,
        other => panic!("not a regular file: {other:?}"),
    }
}

#[test]
fn a_build_input_is_told_apart_from_its_recorded_digest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("build.gradle.kts");
    let missing = hash_build_input(&path);
    assert_eq!(missing, BuildInput::Missing);
    assert_eq!(missing.change_since(None), InputChange::Unchanged);

    fs::write(&path, "plugins {}").unwrap();
    let created = hash_build_input(&path);
    assert_eq!(created.change_since(None), InputChange::Created);
    let recorded = digest_of(&created);
    assert_eq!(created.change_since(Some(recorded)), InputChange::Unchanged);

    // Raw bytes count, so a file that isn't UTF-8 isn't an empty one.
    fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
    let edited = hash_build_input(&path);
    assert_eq!(edited.change_since(Some(recorded)), InputChange::Changed);

    fs::remove_file(&path).unwrap();
    let deleted = hash_build_input(&path);
    assert_eq!(deleted.change_since(Some(recorded)), InputChange::Deleted);

    fs::write(&path, "plugins {}").unwrap();
    let recreated = hash_build_input(&path);
    assert_eq!(recreated.change_since(None), InputChange::Created);
    assert_eq!(
        recreated.change_since(Some(recorded)),
        InputChange::Unchanged
    );

    // A file where a parent directory would be leaves nothing to read.
    assert_eq!(hash_build_input(&path.join("child")), BuildInput::Missing);
    // A directory is never read as a source.
    let directory = hash_build_input(dir.path());
    assert_eq!(
        directory.change_since(Some(recorded)),
        InputChange::NotRegular
    );
}

/// A link that leads to itself can't be opened by any user.
#[cfg(unix)]
#[test]
fn an_unreadable_build_input_is_not_a_deleted_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pom.xml");
    std::os::unix::fs::symlink(&path, &path).unwrap();
    let input = hash_build_input(&path);
    assert_eq!(input, BuildInput::Unreadable);
    assert_eq!(input.change_since(Some("0")), InputChange::Unreadable);
    assert_eq!(input.change_since(None), InputChange::Unreadable);
}

#[cfg(unix)]
#[test]
fn a_fifo_or_socket_is_refused_without_blocking() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("build.gradle");
    make_fifo(&fifo);
    let socket = dir.path().join("pom.xml");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    for path in [fifo, socket] {
        assert_eq!(hash_build_input(&path), BuildInput::NotRegular, "{path:?}");
        assert!(
            vlie_project_model::regular_file::read(&path).is_err(),
            "{path:?}"
        );
    }
}

#[cfg(unix)]
fn make_fifo(path: &Path) {
    let made = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success());
}

/// A model that recorded a build file, and a script it applies, finds both
/// stale once a FIFO takes their place, and reads neither.
#[cfg(unix)]
#[test]
fn freshness_finds_a_fifo_in_place_of_a_build_file_stale() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("build.gradle"), "apply from: 'extra.txt'").unwrap();
    fs::write(root.join("extra.txt"), "// applied").unwrap();
    let model = model_with(&collect_build_file_hashes(root, None));
    assert_eq!(model_freshness(root, &model), Freshness::Current);

    fs::remove_file(root.join("extra.txt")).unwrap();
    make_fifo(&root.join("extra.txt"));
    assert_eq!(
        model_freshness(root, &model),
        Freshness::Stale {
            changed: vec![input(root, "extra.txt", InputChange::NotRegular)]
        }
    );
    let changed = [input(root, "extra.txt", InputChange::NotRegular)];
    assert_eq!(stale_anchors(root, &changed), [root.join("build.gradle")]);

    fs::remove_file(root.join("build.gradle")).unwrap();
    make_fifo(&root.join("build.gradle"));
    let Freshness::Stale { changed } = model_freshness(root, &model) else {
        panic!("a FIFO is not the recorded build file");
    };
    assert_eq!(
        changed,
        ["build.gradle", "extra.txt"].map(|name| input(root, name, InputChange::NotRegular))
    );
    assert_eq!(
        stale_anchors(root, &changed),
        [root.join(".vlie/project.json")],
        "neither a changed input nor the descriptor is a regular file"
    );
}

#[cfg(unix)]
fn model_with(build_files: &BTreeMap<String, String>) -> ProjectConfig {
    serde_json::from_value(serde_json::json!({
        "version": 1,
        "model_features": vlie_project_model::model::MODEL_FEATURES,
        "modules": [],
        "build_files": build_files,
    }))
    .unwrap()
}

#[cfg(unix)]
fn input(root: &Path, name: &str, change: InputChange) -> StaleInput {
    StaleInput {
        path: root.join(name),
        change,
    }
}

#[cfg(unix)]
fn stale(root: &Path, inputs: &[(&str, InputChange)]) -> Freshness {
    Freshness::Stale {
        changed: inputs
            .iter()
            .map(|&(name, change)| input(root, name, change))
            .collect(),
    }
}

/// REQ-1132: the verdict names how each recorded input differs, and the
/// diagnostic goes on the inputs that are still files.
#[cfg(unix)]
#[test]
fn freshness_tells_unreadable_and_deleted_inputs_apart() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("build.gradle"), "plugins { id 'java' }").unwrap();
    fs::write(root.join("gradle.properties"), "a=1").unwrap();
    fs::write(root.join("settings.gradle"), "").unwrap();
    fs::write(root.join("pom.xml"), "<project/>").unwrap();
    let model = model_with(&collect_build_file_hashes(root, None));

    let locked = root.join("build.gradle");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    // A privileged user reads it anyway.
    let readable = fs::File::open(&locked).is_ok();
    fs::remove_file(root.join("gradle.properties")).unwrap();
    fs::write(root.join("settings.gradle"), "rootProject.name = 'a'").unwrap();
    fs::write(root.join("gradle.lockfile"), "").unwrap();
    // A link that leads to itself can't be opened by any user.
    let looping = root.join("pom.xml");
    fs::remove_file(&looping).unwrap();
    std::os::unix::fs::symlink(&looping, &looping).unwrap();

    let freshness = model_freshness(root, &model);
    let mut expected = vec![
        input(root, "build.gradle", InputChange::Unreadable),
        input(root, "gradle.lockfile", InputChange::Created),
        input(root, "gradle.properties", InputChange::Deleted),
        input(root, "pom.xml", InputChange::Unreadable),
        input(root, "settings.gradle", InputChange::Changed),
    ];
    if readable {
        expected.remove(0);
    }
    assert_eq!(freshness, Freshness::Stale { changed: expected });
    let anchors = stale_anchors(root, freshness.changed());
    assert!(
        !anchors.contains(&root.join("gradle.properties")),
        "{anchors:?}"
    );
    assert_eq!(anchors.contains(&locked), !readable, "{anchors:?}");
    assert!(anchors.contains(&looping), "{anchors:?}");
}

/// A build file that can't be read makes the model stale, whether or not a
/// sync recorded it, and leads to no other input.
#[cfg(unix)]
#[test]
fn freshness_finds_an_unreadable_build_input_stale() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("build.gradle"), "// root").unwrap();
    let recorded = model_with(&collect_build_file_hashes(root, None));
    assert_eq!(model_freshness(root, &recorded), Freshness::Current);

    // A link to itself was never recorded, and no user can open it.
    for name in [".vlie.toml", "pom.xml"] {
        let path = root.join(name);
        std::os::unix::fs::symlink(&path, &path).unwrap();
        assert_eq!(
            model_freshness(root, &recorded),
            stale(root, &[(name, InputChange::Unreadable)])
        );
        fs::remove_file(path).unwrap();
    }

    fs::remove_file(root.join("build.gradle")).unwrap();
    let path = root.join("build.gradle");
    std::os::unix::fs::symlink(&path, &path).unwrap();
    assert_eq!(
        model_freshness(root, &recorded),
        stale(root, &[("build.gradle", InputChange::Unreadable)])
    );
}

#[cfg(unix)]
#[test]
fn a_build_file_without_read_permission_is_stale_and_not_followed() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = root.join("build.gradle");
    fs::write(&script, "apply from: 'extra.txt'").unwrap();
    fs::write(root.join("extra.txt"), "// applied").unwrap();
    let model = model_with(&collect_build_file_hashes(root, None));
    fs::set_permissions(&script, fs::Permissions::from_mode(0o000)).unwrap();
    // The superuser reads it all the same.
    if fs::File::open(&script).is_ok() {
        return;
    }

    assert_eq!(hash_build_input(&script), BuildInput::Unreadable);
    // What it applied is no longer known to be an input.
    assert_eq!(
        model_freshness(root, &model),
        stale(
            root,
            &[
                ("build.gradle", InputChange::Unreadable),
                // Still there, and no longer referred to.
                ("extra.txt", InputChange::Changed),
            ]
        )
    );
    assert_eq!(
        model_freshness(root, &model_with(&BTreeMap::new())),
        stale(root, &[("build.gradle", InputChange::Unreadable)])
    );
    // It is an input itself, and leads to no other.
    let referenced = referenced_build_inputs(root, [Path::new("build.gradle")]);
    assert_eq!(referenced, [Path::new("build.gradle")]);
}

/// A configuration that discovery passes over above the workspace is an
/// input too, and so is its place while nothing is there.
#[cfg(unix)]
#[test]
fn an_unreadable_inherited_configuration_is_stale() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().canonicalize().unwrap();
    let root = parent.join("project");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("build.gradle"), "// root").unwrap();
    let model = model_with(&collect_build_file_hashes(&root, None));
    let config = parent.join(".vlie.toml");
    let (freshness, inputs) = check_model(&root, Some(&model));
    assert_eq!(freshness, Freshness::Current);
    assert!(inputs.files().any(|file| file == config), "{inputs:?}");

    std::os::unix::fs::symlink(&config, &config).unwrap();
    assert_eq!(
        model_freshness(&root, &model),
        Freshness::Stale {
            changed: vec![StaleInput {
                path: config,
                change: InputChange::Unreadable,
            }]
        }
    );
}

/// The configuration is read as a build input is, by every loader.
#[cfg(unix)]
#[test]
fn a_fifo_in_place_of_the_configuration_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = root.join(".vlie.toml");
    fs::write(&config, "[sync]\noffline = true").unwrap();
    let model = model_with(&collect_build_file_hashes(root, None));
    assert_eq!(model_freshness(root, &model), Freshness::Current);

    fs::remove_file(&config).unwrap();
    make_fifo(&config);
    assert!(vlie_project_model::config::load(&config).is_err());
    assert!(vlie_project_model::config::load_sync(&config).is_err());
    assert_eq!(
        model_freshness(root, &model),
        stale(root, &[(".vlie.toml", InputChange::NotRegular)])
    );
}

/// A device or a pipe is told from a file by its handle.
#[cfg(windows)]
#[test]
fn a_device_or_named_pipe_is_not_a_regular_file() {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};

    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_OUTBOUND;
    use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE};

    assert_eq!(hash_build_input(Path::new("NUL")), BuildInput::NotRegular);

    let name = format!(r"\\.\pipe\vlie-input-hash-{}", std::process::id());
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the name ends in NUL and outlives the call, and no security
    // attributes are given.
    let handle = unsafe {
        CreateNamedPipeW(
            wide.as_ptr(),
            PIPE_ACCESS_OUTBOUND,
            PIPE_TYPE_BYTE,
            1,
            0,
            0,
            0,
            std::ptr::null(),
        )
    };
    assert_ne!(handle, INVALID_HANDLE_VALUE);
    // SAFETY: the handle was just created and nothing else owns it.
    let _server = unsafe { OwnedHandle::from_raw_handle(handle) };
    assert_eq!(hash_build_input(Path::new(&name)), BuildInput::NotRegular);
}

#[path = "contracts/input_hash.rs"]
mod digest_contract;

#[test]
fn input_change_distinguishes_all_read_states_without_io() {
    for (input, absent, same, other) in [
        (
            BuildInput::Regular("abc".into()),
            InputChange::Created,
            InputChange::Unchanged,
            InputChange::Changed,
        ),
        (
            BuildInput::Missing,
            InputChange::Unchanged,
            InputChange::Deleted,
            InputChange::Deleted,
        ),
        (
            BuildInput::Unreadable,
            InputChange::Unreadable,
            InputChange::Unreadable,
            InputChange::Unreadable,
        ),
        (
            BuildInput::NotRegular,
            InputChange::NotRegular,
            InputChange::NotRegular,
            InputChange::NotRegular,
        ),
    ] {
        assert_eq!(input.change_since(None), absent);
        assert_eq!(input.change_since(Some("abc")), same);
        assert_eq!(input.change_since(Some("def")), other);
    }
}

#[test]
fn freshness_compares_recorded_states_in_key_order_without_io() {
    use std::collections::BTreeMap;
    use vlie_project_model::{MODEL_FEATURES, ProjectConfig};
    use vlie_sync_inputs::{Freshness, StaleInput, freshness::compare};
    let root = Path::new("project");
    let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": 4, "model_features": MODEL_FEATURES, "modules": [],
        "build_files": {"a.gradle": "old", "b.gradle": "old", "d.gradle": "old", "e.gradle": "old"}
    }))
    .unwrap();
    let current = BTreeMap::from([
        ("a.gradle".to_owned(), BuildInput::Regular("old".into())),
        ("b.gradle".to_owned(), BuildInput::Regular("new".into())),
        ("c.gradle".to_owned(), BuildInput::Regular("new".into())),
        ("d.gradle".to_owned(), BuildInput::Missing),
        ("e.gradle".to_owned(), BuildInput::NotRegular),
        ("f.gradle".to_owned(), BuildInput::NotRegular),
        ("g.gradle".to_owned(), BuildInput::Unreadable),
        ("h.gradle".to_owned(), BuildInput::Missing),
    ]);
    assert_eq!(
        compare(root, &model, &current),
        Freshness::Stale {
            changed: [
                ("b.gradle", InputChange::Changed),
                ("c.gradle", InputChange::Created),
                ("d.gradle", InputChange::Deleted),
                ("e.gradle", InputChange::NotRegular),
                ("g.gradle", InputChange::Unreadable),
            ]
            .map(|(name, change)| StaleInput {
                path: root.join(name),
                change
            })
            .into()
        }
    );
    let current = BTreeMap::from([("a.gradle".into(), BuildInput::Regular("old".into()))]);
    model.build_files = Some(BTreeMap::from([("a.gradle".into(), "old".into())]));
    assert_eq!(compare(root, &model, &current), Freshness::Current);
    model.model_features = MODEL_FEATURES - 1;
    assert_eq!(
        compare(root, &model, &current).changed(),
        &[StaleInput {
            path: root.join(".vlie/project.json"),
            change: InputChange::Changed
        }]
    );
    model.model_features = MODEL_FEATURES;
    model.build_files = None;
    assert_eq!(
        compare(root, &model, &current).changed(),
        &[StaleInput {
            path: root.join(".vlie/project.json"),
            change: InputChange::Changed
        }]
    );
    assert!(Freshness::Unknown.changed().is_empty());
    assert!(Freshness::Current.changed().is_empty());
}

#[test]
fn only_successful_input_reads_contribute_digests() {
    use std::collections::BTreeMap;
    use vlie_sync_inputs::hashes::{digests, holds_unreadable};
    let mut states = BTreeMap::from([
        ("valid".to_owned(), BuildInput::Regular("abcd".into())),
        ("missing".to_owned(), BuildInput::Missing),
        ("special".to_owned(), BuildInput::NotRegular),
    ]);
    assert_eq!(
        digests(&states),
        BTreeMap::from([("valid".into(), "abcd".into())])
    );
    assert!(!holds_unreadable(&states));
    states.insert("unreadable".to_owned(), BuildInput::Unreadable);
    assert_eq!(
        digests(&states),
        BTreeMap::from([("valid".into(), "abcd".into())])
    );
    assert!(holds_unreadable(&states));
}
