// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_project_model::repo_group::discover_git_dirs_from;
use vlie_test_mocks::MemoryWorkspaceSource;

#[test]
fn walk_stops_at_a_filesystem_boundary() {
    let repo = std::path::absolute("virtual-repository").unwrap();
    let nested = repo.join("mount/project");
    let mut source = MemoryWorkspaceSource::new(&repo);
    source.directory(&nested);
    source.directory(repo.join(".git/objects"));
    source.directory(repo.join(".git/refs"));
    source.file(repo.join(".git/HEAD"), "ref: refs/heads/main\n");
    assert!(discover_git_dirs_from(&source, &nested).is_some());
    source.device_at(repo.join("mount"), 2);
    assert!(discover_git_dirs_from(&source, &nested).is_none());
}
