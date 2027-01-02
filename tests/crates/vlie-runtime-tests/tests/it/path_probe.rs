// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::ErrorKind;

use vlie_compiler_options::PathProbe as _;
use vlie_runtime::OsPathProbe;

#[test]
fn the_probe_finds_files_and_directories() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("file"), b"").unwrap();
    assert!(OsPathProbe.exists(dir.path()));
    assert!(OsPathProbe.exists(&dir.path().join("file")));
    assert!(!OsPathProbe.exists(&dir.path().join("absent")));
}

/// A canonical path has no links and no steps back, so two spellings of one
/// classpath entry compare equal.
#[test]
fn the_probe_resolves_every_spelling_to_one_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join("file"), b"").unwrap();
    for spelling in ["file", "sub/../file", "./file"] {
        let resolved = OsPathProbe.canonicalize(&dir.path().join(spelling));
        assert_eq!(resolved.unwrap(), root.join("file"), "{spelling}");
    }
    let missing = OsPathProbe.canonicalize(&dir.path().join("absent"));
    assert_eq!(missing.unwrap_err().kind(), ErrorKind::NotFound);
}

/// A link counts as what it leads to.
#[cfg(unix)]
#[test]
fn the_probe_follows_links() {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    fs::write(root.join("file"), b"").unwrap();
    for (link, target) in [("link", "file"), ("broken", "absent")] {
        std::os::unix::fs::symlink(target, root.join(link)).unwrap();
    }
    assert!(OsPathProbe.exists(&root.join("link")));
    assert_eq!(
        OsPathProbe.canonicalize(&root.join("link")).unwrap(),
        root.join("file")
    );
    assert!(!OsPathProbe.exists(&root.join("broken")));
    assert!(OsPathProbe.canonicalize(&root.join("broken")).is_err());
}
