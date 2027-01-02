// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_agent_setup::skills::DirectoryStore;
use vlie_agent_setup::skills::LockMode;
use vlie_agent_setup::skills::MANIFEST_FILE_NAME;
use vlie_agent_setup::skills::ReplaceOutcome;
use vlie_agent_setup::skills::SkillStore;
use vlie_agent_setup::skills::SkillsError;
use vlie_agent_setup::skills::sha256_hex;
use vlie_test_mocks::agent_setup::MemoryStore;

fn assert_store_contract(store: &impl SkillStore, seed_empty_directories: impl FnOnce()) {
    for path in [
        "",
        "/absolute",
        "a/../b",
        "a//b",
        "COM1.txt",
        ".vlie-skills.lock",
        MANIFEST_FILE_NAME,
    ] {
        assert!(matches!(
            store.exists(path),
            Err(SkillsError::InvalidPath { .. })
        ));
        assert!(matches!(
            store.read(path),
            Err(SkillsError::InvalidPath { .. })
        ));
        assert!(matches!(
            store.create(path, b"x"),
            Err(SkillsError::InvalidPath { .. })
        ));
        assert!(matches!(
            store.replace(path, None, b"x"),
            Err(SkillsError::InvalidPath { .. })
        ));
        assert!(matches!(
            store.remove(path, None),
            Err(SkillsError::InvalidPath { .. })
        ));
        assert!(matches!(
            store.prune_empty_parents(path),
            Err(SkillsError::InvalidPath { .. })
        ));
    }
    let path = "skill/SKILL.md";
    store
        .with_lock(LockMode::CreateDirectory, || {
            seed_empty_directories();
            store.create("file", b"not a directory")?;
            assert!(matches!(
                store.prune_empty_parents("file/absent.md"),
                Err(SkillsError::NotRegularFile { .. })
            ));
            assert_eq!(
                store.read("file")?.as_deref(),
                Some(b"not a directory".as_slice())
            );
            assert!(store.remove("file", None)?);

            // A directory at the target is harmless; only its parents are pruned.
            store.prune_empty_parents("empty/deep")?;
            assert!(matches!(
                store.create("empty", b"x"),
                Err(SkillsError::NotRegularFile { .. })
            ));
            store.prune_empty_parents("empty/deep/absent.md")?;
            store.create("empty", b"pruned")?;
            assert!(store.remove("empty", None)?);

            // Pruning stops at a missing immediate parent, matching the native filesystem.
            store.prune_empty_parents("existing/not-created/absent.md")?;
            assert!(matches!(
                store.create("existing", b"x"),
                Err(SkillsError::NotRegularFile { .. })
            ));
            store.prune_empty_parents("existing/absent.md")?;
            store.create("existing", b"pruned")?;
            assert!(store.remove("existing", None)?);

            assert_eq!(store.read(path)?, None);
            assert!(!store.exists(path)?);
            assert!(matches!(
                store.replace(path, None, b"missing"),
                Err(SkillsError::Conflict { .. })
            ));
            store.create(path, b"original")?;
            assert!(store.exists(path)?);
            assert!(matches!(
                store.create(path, b"competing"),
                Err(SkillsError::Conflict { .. })
            ));
            assert_eq!(store.read(path)?.as_deref(), Some(b"original".as_slice()));
            let original = sha256_hex(b"original");
            let other = sha256_hex(b"other");
            assert_eq!(
                store.replace(path, Some(&other), b"new")?,
                ReplaceOutcome::ModifiedLocally
            );
            assert_eq!(
                store.replace(path, Some(&other), b"original")?,
                ReplaceOutcome::AlreadyMatches
            );
            assert_eq!(
                store.replace(path, Some(&original), b"new")?,
                ReplaceOutcome::Replaced
            );
            assert_eq!(store.read(path)?.as_deref(), Some(b"new".as_slice()));
            assert!(matches!(
                store.remove(path, Some(&original)),
                Err(SkillsError::Conflict { .. })
            ));
            assert!(store.remove(path, Some(&sha256_hex(b"new")))?);
            assert!(!store.remove(path, None)?);
            store.create(path, b"first")?;
            assert_eq!(
                store.replace(path, None, b"forced")?,
                ReplaceOutcome::Replaced
            );
            assert_eq!(store.read(path)?.as_deref(), Some(b"forced".as_slice()));
            assert!(store.remove(path, None)?);
            assert_eq!(store.manifest()?, None);
            store.write_manifest(b"checkpoint")?;
            assert_eq!(store.manifest()?.as_deref(), Some(b"checkpoint".as_slice()));
            assert!(store.remove_manifest()?);
            assert!(!store.remove_manifest()?);
            Ok(())
        })
        .unwrap();
}

#[test]
fn skill_store_contract_matches_memory_and_filesystem() {
    let memory = MemoryStore::default();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("skills");
    let disk = DirectoryStore::new(&root);
    memory
        .with_lock(LockMode::ExistingDirectory, || {
            assert_eq!(memory.manifest()?, None);
            Ok(())
        })
        .unwrap();
    assert!(!memory.root_exists());
    disk.with_lock(LockMode::ExistingDirectory, || {
        assert_eq!(disk.manifest()?, None);
        Ok(())
    })
    .unwrap();
    assert!(!root.exists());
    assert_store_contract(&memory, || {
        assert!(memory.root_exists());
        memory.set_directory("empty/deep");
        memory.set_directory("existing");
    });
    assert_store_contract(&disk, || {
        assert!(root.is_dir());
        std::fs::create_dir_all(root.join("empty").join("deep")).unwrap();
        std::fs::create_dir(root.join("existing")).unwrap();
    });
    assert!(memory.root_exists());
    assert!(root.is_dir());
    assert!(!memory.directory_exists("skill"));
    assert!(!root.join("skill").exists());
}

#[test]
fn remove_manifest_rejects_non_regular_targets() {
    let dir = tempfile::tempdir().unwrap();
    let path = vlie_agent_setup::skills::manifest_path(dir.path());
    let store = DirectoryStore::new(dir.path());
    std::fs::create_dir(&path).unwrap();
    assert!(matches!(
        store.remove_manifest(),
        Err(SkillsError::NotRegularFile { .. })
    ));
    assert!(path.is_dir());
    #[cfg(unix)]
    {
        std::fs::remove_dir(&path).unwrap();
        let outside = dir.path().join("outside");
        std::fs::write(&outside, "keep").unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        assert!(matches!(
            store.remove_manifest(),
            Err(SkillsError::SymlinkNotAllowed { .. })
        ));
        assert!(path.is_symlink());
        assert_eq!(std::fs::read_to_string(outside).unwrap(), "keep");
    }
}
