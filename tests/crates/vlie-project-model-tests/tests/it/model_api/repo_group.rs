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

#[test]
fn a_directory_named_head_is_not_a_git_repository() {
    let tmp = tempfile::TempDir::new().unwrap();
    let outer = tmp.path().canonicalize().unwrap();
    make_git_dir(&outer.join(".git"));
    let inner = outer.join("inner");
    fs::create_dir_all(inner.join(".git/objects")).unwrap();
    fs::create_dir_all(inner.join(".git/refs")).unwrap();
    fs::create_dir_all(inner.join(".git/HEAD")).unwrap();
    assert_eq!(discover_common_dir(&inner), Some(outer.join(".git")));
}

#[test]
fn repository_discovery_handles_gitfile_targets_and_invalid_entries() {
    use vlie_project_model::repo_group::{WorktreeLocation, discover_git_dirs_from};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let base = std::path::absolute("virtual-git").unwrap();
    let mut source = MemoryWorkspaceSource::new(&base);
    let common = base.join("common");
    source.directory(common.join("objects"));
    source.directory(common.join("refs"));
    source.file(common.join("HEAD"), "ref: refs/heads/main");
    let linked = base.join("linked");
    let gitdir = common.join("worktrees/linked");
    source.file(gitdir.join("HEAD"), "123");
    source.file(gitdir.join("commondir"), "../..\nignored");
    source.file(linked.join(".git"), "gitdir: ../common/worktrees/linked\n");
    let dirs = discover_git_dirs_from(&source, &linked).unwrap();
    assert_eq!(dirs.top, linked);
    assert_eq!(dirs.git_dir, gitdir);
    assert_eq!(dirs.common_dir, common);
    let group = WorktreeLocation::of_from(&source, &linked).group;
    assert_eq!(group.to_string(), group.to_hex());
    assert_eq!(group.to_hex().len(), 64);
    assert_eq!(
        group.cache_dir(&base),
        base.join("repos").join(group.to_hex())
    );

    for text in ["", "gitdir:", "gitdir: missing", "other: ../common"] {
        source.file(linked.join(".git"), text);
        assert!(discover_git_dirs_from(&source, &linked).is_none(), "{text}");
    }
    source.file(linked.join(".git"), vec![b'x'; 65537]);
    assert!(discover_git_dirs_from(&source, &linked).is_none());
    source.unreadable(linked.join(".git"));
    assert!(discover_git_dirs_from(&source, &linked).is_none());
    source.file(linked.join(".git"), "gitdir: ../common");
    assert_eq!(
        discover_git_dirs_from(&source, &linked).unwrap().common_dir,
        common
    );
    source.unreadable(common.join("commondir"));
    assert!(discover_git_dirs_from(&source, &linked).is_none());
    source.file(common.join("commondir"), "\n");
    assert!(discover_git_dirs_from(&source, &linked).is_none());
    source.file(common.join("commondir"), "missing");
    assert!(discover_git_dirs_from(&source, &linked).is_none());
    let missing = base.join("missing");
    let fallback = WorktreeLocation::of_from(&source, &missing);
    assert_eq!(fallback.directory, missing);
    assert_ne!(fallback.group, group);
}

#[test]
fn repository_source_contract_holds_for_memory_and_disk() {
    use vlie_project_model::discovery::DiskWorkspaceSource;
    use vlie_project_model::repo_group::{RepositorySource, discover_git_dirs_from};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let common = root.join("common");
    let linked = root.join("linked");
    let gitdir = common.join("worktrees/linked");
    make_git_dir(&common);
    fs::create_dir_all(&gitdir).unwrap();
    fs::create_dir(&linked).unwrap();
    let mut memory = MemoryWorkspaceSource::new(&root);
    memory.directory(common.join("objects"));
    memory.directory(common.join("refs"));
    for (path, text) in [
        (common.join("HEAD"), "ref: refs/heads/main\n"),
        (gitdir.join("HEAD"), "123\n"),
        (gitdir.join("commondir"), "../..\n"),
        (linked.join(".git"), "gitdir: ../common/worktrees/linked\n"),
    ] {
        fs::write(&path, text).unwrap();
        memory.file(path, text);
    }
    for source in [&memory as &dyn RepositorySource, &DiskWorkspaceSource] {
        assert_eq!(source.entry_is_directory(&linked), Some(true));
        assert_eq!(source.entry_is_directory(&linked.join(".git")), Some(false));
        assert_eq!(source.entry_is_directory(&linked.join("absent")), None);
        assert_eq!(
            source.workspace_device(&linked),
            source.workspace_device(&linked.join(".git"))
        );
        assert!(source.workspace_device(&linked.join("absent")).is_none());
        let dirs = discover_git_dirs_from(source, &linked).unwrap();
        assert_eq!(dirs.top, linked);
        assert_eq!(dirs.git_dir, gitdir);
        assert_eq!(dirs.common_dir, common);
    }
    #[cfg(unix)]
    {
        let child = linked.join("child");
        fs::create_dir(&child).unwrap();
        let special = child.join(".git");
        let _socket = std::os::unix::net::UnixListener::bind(&special).unwrap();
        memory.special(&special);
        for source in [&memory as &dyn RepositorySource, &DiskWorkspaceSource] {
            assert_eq!(source.entry_is_directory(&special), None);
            assert_eq!(source.workspace_device(&special), None);
            assert_eq!(
                discover_git_dirs_from(source, &child).unwrap().common_dir,
                common
            );
        }
    }
}
