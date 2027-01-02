// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::time::SystemTime;
use vlie_sync_inputs::inputs::BuildFiles;
use vlie_test_support as _;

use std::time::Duration;

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// A snapshot holds a file by its path and vouches for it by its digest:
/// an edit or a deletion makes the snapshots differ, and a file no
/// snapshot holds is vouched for only by a time before the instant.
#[test]
fn a_snapshot_holds_its_files_and_differs_once_one_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "build.gradle.kts", "plugins { java }\n");
    write(root, "gradle.properties", "a=b\n");
    let before = BuildFiles::read(root, None);
    assert_eq!(before, BuildFiles::read(root, None));
    assert!(before.held_by([&before]));

    std::fs::remove_file(root.join("gradle.properties")).unwrap();
    let deleted = BuildFiles::read(root, None);
    assert_ne!(before, deleted);
    assert!(deleted.held_by([&before]));
    assert!(!before.held_by([&deleted]));

    write(root, "settings.gradle.kts", "rootProject.name = \"a\"\n");
    let added = BuildFiles::read(root, None);
    assert!(!added.held_by([&before]));
    let later = SystemTime::now() + Duration::from_secs(60);
    let earlier = SystemTime::now() - Duration::from_secs(60);
    assert!(added.unheld_older_than([&before], later));
    assert!(!added.unheld_older_than([&before], earlier));
    assert!(
        added.unheld_older_than([&added], earlier),
        "a held file needs no time"
    );
}

#[test]
fn a_snapshot_retains_only_successful_digests_and_marks_unreadable_inputs() {
    use std::collections::BTreeMap;
    use vlie_sync_inputs::BuildInput;
    use vlie_test_mocks::MemoryBuildSnapshotSource;

    let root = Path::new("workspace");
    let mut source = MemoryBuildSnapshotSource::default();
    let states = BTreeMap::from([
        ("a.gradle".to_owned(), BuildInput::Regular("abc".into())),
        ("b.gradle".to_owned(), BuildInput::Unreadable),
        ("c.gradle".to_owned(), BuildInput::NotRegular),
        ("d.gradle".to_owned(), BuildInput::Missing),
    ]);
    source.set_observation(root.to_path_buf(), states, [root.join("a.gradle")]);
    let before = BuildFiles::read_from(root, None, &source);
    assert_eq!(
        before.hashes,
        BTreeMap::from([("a.gradle".to_owned(), "abc".to_owned())])
    );
    assert!(before.unreadable);
    assert!(before.held_by([&before]));
    let fresh = BTreeMap::from([("a.gradle".to_owned(), BuildInput::Regular("abc".into()))]);
    source.set_observation(root.to_path_buf(), fresh, [root.join("a.gradle")]);
    let after = BuildFiles::read_from(root, None, &source);
    assert_eq!(before.hashes, after.hashes);
    assert!(!after.unreadable);
    assert_ne!(before, after);
}

#[test]
fn snapshot_age_requires_strictly_older_unheld_files_and_never_probes_held_files() {
    use std::collections::BTreeMap;
    use std::io::ErrorKind;
    use vlie_sync_inputs::BuildInput;
    use vlie_test_mocks::MemoryBuildSnapshotSource;

    let root = Path::new("workspace");
    let a = root.join("a.gradle");
    let b = root.join("b.gradle");
    let mut source = MemoryBuildSnapshotSource::default();
    source.set_observation(
        root.to_path_buf(),
        BTreeMap::from([("a.gradle".to_owned(), BuildInput::Regular("a".into()))]),
        [a.clone()],
    );
    let first = BuildFiles::read_from(root, None, &source);
    source.set_observation(
        root.to_path_buf(),
        BTreeMap::from([("b.gradle".to_owned(), BuildInput::Regular("b".into()))]),
        [b.clone()],
    );
    let second = BuildFiles::read_from(root, None, &source);
    source.set_observation(
        root.to_path_buf(),
        BTreeMap::from([
            ("a.gradle".to_owned(), BuildInput::Regular("a".into())),
            ("b.gradle".to_owned(), BuildInput::Regular("b".into())),
        ]),
        [a, b.clone()],
    );
    let combined = BuildFiles::read_from(root, None, &source);
    assert!(combined.held_by([&first, &second]));
    assert!(!combined.held_by([&first]));
    assert!(!combined.held_by([]));
    let instant = SystemTime::UNIX_EPOCH + Duration::from_secs(30);
    assert!(combined.unheld_older_than_from([&first, &second], instant, &source));
    assert!(source.modified_paths().is_empty());
    for (time, older) in [
        (Ok(instant - Duration::from_secs(1)), true),
        (Ok(instant), false),
        (Ok(instant + Duration::from_secs(1)), false),
        (Err(ErrorKind::NotFound), false),
        (Err(ErrorKind::PermissionDenied), false),
    ] {
        source.set_modified(b.clone(), time);
        assert_eq!(
            combined.unheld_older_than_from([&first], instant, &source),
            older
        );
    }
    assert_eq!(source.modified_paths(), vec![b; 5]);
    let no_files = BuildFiles::read_from(Path::new("empty"), None, &source);
    assert!(no_files.held_by([]));
    assert!(no_files.unheld_older_than_from([], instant, &source));
}

#[test]
fn disk_and_memory_snapshot_sources_agree_on_observed_content_and_time() {
    use std::collections::BTreeMap;
    use vlie_sync_inputs::build_input_path;
    use vlie_sync_inputs::inputs::{BuildSnapshotSource, DiskBuildSnapshotSource};
    use vlie_sync_inputs::{BuildInput, hash_build_input};
    use vlie_test_mocks::MemoryBuildSnapshotSource;

    let temp = tempfile::tempdir().unwrap();
    let root = build_input_path(temp.path());
    write(&root, "BUILD", "java_library(name = 'lib')");
    // Stop inherited configuration discovery at the workspace root.
    write(&root, ".vlie.toml", "schema_version = 1\n");
    let file = root.join("BUILD");
    let input = hash_build_input(&file);
    assert!(matches!(input, BuildInput::Regular(_)));
    let disk = DiskBuildSnapshotSource;
    let time = disk.modified(&file).unwrap();
    let mut memory = MemoryBuildSnapshotSource::default();
    memory.set_observation(
        root.clone(),
        BTreeMap::from([("BUILD".to_owned(), input)]),
        [file.clone()],
    );
    memory.set_modified(file.clone(), Ok(time));
    let real_snapshot = BuildFiles::read_from(&root, None, &disk);
    let mock_snapshot = BuildFiles::read_from(&root, None, &memory);
    assert_eq!(real_snapshot, mock_snapshot);
    for (instant, expected) in [(time, false), (time + Duration::from_secs(1), true)] {
        assert_eq!(
            real_snapshot.unheld_older_than_from([], instant, &disk),
            expected
        );
        assert_eq!(
            mock_snapshot.unheld_older_than_from([], instant, &memory),
            expected
        );
    }
    std::fs::remove_file(file).unwrap();
    assert!(!real_snapshot.unheld_older_than_from([], time + Duration::from_secs(1), &disk));
}
