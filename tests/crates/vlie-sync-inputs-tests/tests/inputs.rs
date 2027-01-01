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
