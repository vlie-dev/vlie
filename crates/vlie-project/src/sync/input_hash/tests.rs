// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::*;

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
        assert!(regular_file::read(&path).is_err(), "{path:?}");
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
    use crate::sync::{Freshness, collect_build_file_hashes, model_freshness};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("build.gradle"), "apply from: 'extra.txt'").unwrap();
    fs::write(root.join("extra.txt"), "// applied").unwrap();
    let model = model_with(collect_build_file_hashes(root, None));
    assert_eq!(model_freshness(root, &model), Freshness::Current);

    fs::remove_file(root.join("extra.txt")).unwrap();
    make_fifo(&root.join("extra.txt"));
    assert_eq!(
        model_freshness(root, &model),
        Freshness::Stale {
            changed: vec![root.join("extra.txt")]
        }
    );

    fs::remove_file(root.join("build.gradle")).unwrap();
    make_fifo(&root.join("build.gradle"));
    let Freshness::Stale { changed } = model_freshness(root, &model) else {
        panic!("a FIFO is not the recorded build file");
    };
    assert_eq!(
        changed,
        [root.join("build.gradle"), root.join("extra.txt")]
    );
}

#[cfg(unix)]
fn model_with(
    build_files: std::collections::BTreeMap<String, String>,
) -> crate::sync::ProjectConfig {
    serde_json::from_value(serde_json::json!({
        "version": 1,
        "model_features": crate::sync::config::MODEL_FEATURES,
        "modules": [],
        "build_files": build_files,
    }))
    .unwrap()
}

/// Records how much each read asks for.
struct Measured {
    left: usize,
    largest_request: usize,
}

impl Read for Measured {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.largest_request = self.largest_request.max(buffer.len());
        let read = self.left.min(buffer.len());
        buffer[..read].fill(b'a');
        self.left -= read;
        Ok(read)
    }
}

#[test]
fn a_large_input_is_hashed_through_a_bounded_buffer() {
    let size = 4 * 1024 * 1024 + 1;
    let mut input = Measured {
        left: size,
        largest_request: 0,
    };
    let streamed = digest(&mut input).unwrap();
    assert_eq!(input.left, 0);
    assert_eq!(input.largest_request, HASH_BUFFER_BYTES);
    let whole = xxhash_rust::xxh3::xxh3_64(&vec![b'a'; size]);
    assert_eq!(streamed, format!("{whole:016x}"));
}
