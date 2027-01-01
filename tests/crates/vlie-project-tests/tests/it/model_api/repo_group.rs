// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use vlie_project_model::discover_common_dir;

fn make_git_dir(dir: &Path) {
    fs::create_dir_all(dir.join("objects")).expect("objects");
    fs::create_dir_all(dir.join("refs")).expect("refs");
    fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD");
}

#[test]
fn invalid_git_directory_is_skipped() {
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let outer = tmp.path().canonicalize().expect("canonical");
    make_git_dir(&outer.join(".git"));
    let inner = outer.join("inner");
    fs::create_dir_all(inner.join(".git")).expect("empty .git");
    assert_eq!(discover_common_dir(&inner), Some(outer.join(".git")));
}

#[cfg(unix)]
#[test]
fn non_utf8_gitdir_resolves() {
    use std::os::unix::ffi::OsStrExt;
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let base = tmp.path().canonicalize().expect("canonical");
    let name = std::ffi::OsStr::from_bytes(b"repo-\xff.git");
    let real = base.join(name);
    make_git_dir(&real);
    let root = base.join("root");
    fs::create_dir_all(&root).expect("root");
    let mut text = b"gitdir: ../".to_vec();
    text.extend_from_slice(name.as_bytes());
    fs::write(root.join(".git"), text).expect("gitfile");
    assert_eq!(discover_common_dir(&root), Some(real));
}
