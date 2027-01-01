// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::{fs, path::Path};
use vlie_project_model::repo_group::git_dirs_from;

fn make_git_dir(dir: &Path) {
    fs::create_dir_all(dir.join("objects")).expect("objects");
    fs::create_dir_all(dir.join("refs")).expect("refs");
    fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD");
}

#[test]
fn walk_stops_at_a_filesystem_boundary() {
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let repo = tmp.path().canonicalize().expect("canonical").join("repo");
    let nested = repo.join("mount/project");
    fs::create_dir_all(&nested).expect("nested");
    make_git_dir(&repo.join(".git"));
    let same = |_: &Path| Some(1);
    assert!(git_dirs_from(&nested, same).is_some());
    let mount = repo.join("mount");
    let split = |path: &Path| Some(u64::from(path.starts_with(&mount)));
    assert!(git_dirs_from(&nested, split).is_none());
}
