// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::fs;
    use std::path::{Path, PathBuf};

    use regex::Regex;

    use anyhow::{Context as _, Result};
    use vlie_xtask::ci::caches::*;
    use vlie_xtask_core::workspace::workspace_root;

    fn cache(id: u64, key: &str, reference: &str, day: u32) -> Cache {
        Cache {
            id,
            key: key.to_owned(),
            reference: reference.to_owned(),
            created_at: format!("2026-12-{day:02}T00:00:00Z"),
            size_in_bytes: 1,
        }
    }

    fn ids(caches: &[Cache]) -> Vec<u64> {
        let mut ids: Vec<_> = retired(caches).iter().map(|cache| cache.id).collect();
        ids.sort_unstable();
        ids
    }

    #[test]
    fn each_family_keeps_its_newest_caches() {
        let caches = [
            cache(1, "debug-sccache-v1-a-1", MAIN, 1),
            cache(2, "debug-sccache-v1-a-2", MAIN, 3),
            cache(3, "debug-sccache-v1-b-3", MAIN, 2),
            cache(4, "test-env-v1-a", MAIN, 1),
            cache(5, "test-env-v1-b", MAIN, 2),
        ];
        assert_eq!(ids(&caches), [1, 3]);
    }

    #[test]
    fn legacy_coverage_is_kept_until_a_consolidated_cache_replaces_it() {
        let old = [
            cache(1, "coverage-sccache-v1-unit-a-1", MAIN, 1),
            cache(2, "coverage-sccache-v1-unit-a-2", MAIN, 2),
        ];
        assert_eq!(ids(&old), [1]);
        let replacement = cache(3, "coverage-sccache-v2-shared-a-3", MAIN, 3);
        let caches = [old[0].clone(), old[1].clone(), replacement];
        assert_eq!(ids(&caches), [1, 2]);
    }

    /// The systems that run at night save their `xtask` after Linux has.
    #[test]
    fn each_system_keeps_its_newest_xtask() {
        let caches = [
            cache(1, "xtask-v1-Linux-X64-a", MAIN, 1),
            cache(2, "xtask-v1-Linux-X64-b", MAIN, 2),
            cache(3, "xtask-v1-Linux-ARM64-b", MAIN, 3),
            cache(4, "xtask-v1-macOS-ARM64-b", MAIN, 3),
            cache(5, "xtask-v1-macOS-X64-b", MAIN, 3),
            cache(6, "xtask-v1-Windows-ARM64-b", MAIN, 3),
            cache(7, "xtask-v1-Windows-X64-b", MAIN, 3),
        ];
        assert_eq!(ids(&caches), [1]);
    }

    #[test]
    fn a_cache_that_no_workflow_restores_is_retired() {
        let caches = [
            cache(1, "node-cache-Linux-x64-npm-1", MAIN, 1),
            cache(2, "npm-v1-1", MAIN, 1),
        ];
        assert_eq!(ids(&caches), [1]);
    }

    /// A workflow's key of no family would be deleted by the next push, and a
    /// family that no workflow saves is left over.
    #[test]
    fn every_key_of_a_workflow_has_a_family() -> Result<()> {
        fn yaml(directory: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
            for entry in fs::read_dir(directory)? {
                let path = entry?.path();
                if path.is_dir() {
                    yaml(&path, found)?;
                } else if path.extension().is_some_and(|extension| extension == "yml") {
                    found.push(path);
                }
            }
            Ok(())
        }
        let root = workspace_root()?;
        let mut files = Vec::new();
        yaml(&root.join(".github/workflows"), &mut files)?;
        yaml(&root.join(".github/actions"), &mut files)?;
        // A key that another step computed was found where it is written.
        let key = Regex::new(r#"(?:key: |restore-keys: |echo "key=)([a-z0-9][^\s]*)"#)?;
        let mut unused: Vec<_> = FAMILIES.iter().map(|(prefix, _)| *prefix).collect();
        // The compiler cache actions get their keys from the Rust command.
        use vlie_xtask::ci::compiler_cache::Family;
        for family in [Family::Debug, Family::Coverage] {
            assert!(
                FAMILIES
                    .iter()
                    .any(|(prefix, _)| *prefix == family.cache_prefix())
            );
            unused.retain(|prefix| *prefix != family.cache_prefix());
        }
        for file in files {
            let text = fs::read_to_string(&file)?;
            if text.contains("uses: Swatinem/rust-cache@") {
                unused.retain(|family| *family != "v0-rust-");
            }
            // `rust-cache` puts its own prefix before the keys it gets.
            let blocks = text.split("      - ");
            for block in blocks.filter(|block| !block.contains("uses: Swatinem/rust-cache@")) {
                for found in key.captures_iter(block) {
                    let key = &found[1];
                    let (fixed, _) = key.split_once("$").unwrap_or((key, ""));
                    let mut known = false;
                    unused.retain(|family| {
                        let matches = fixed.starts_with(family) || family.starts_with(fixed);
                        known |= matches;
                        !matches
                    });
                    known |= FAMILIES
                        .iter()
                        .any(|(family, _)| fixed.starts_with(family) || family.starts_with(fixed));
                    assert!(known, "{}: {key}", file.display());
                }
            }
        }
        assert_eq!(unused, [""; 0]);
        Ok(())
    }

    /// The families of the corpora are those of the fuzz workspace.
    #[test]
    fn every_fuzz_target_keeps_its_corpus() -> Result<()> {
        let manifest = fs::read_to_string(workspace_root()?.join("fuzz/Cargo.toml"))?;
        let manifest: toml::Table = toml::from_str(&manifest)?;
        let mut expected: Vec<_> = manifest["bin"]
            .as_array()
            .context("the fuzz targets")?
            .iter()
            .filter_map(|target| target["name"].as_str())
            .map(|target| format!("fuzz-corpus-v1-{target}-"))
            .collect();
        expected.sort();
        let families: Vec<_> = FAMILIES
            .iter()
            .map(|(prefix, _)| *prefix)
            .filter(|prefix| prefix.starts_with("fuzz-corpus-"))
            .collect();
        assert_eq!(families, expected);
        Ok(())
    }

    /// A pull request and the queue own their caches, which GitHub drops with
    /// their branch.
    #[test]
    fn only_caches_of_main_are_retired() {
        let caches = [
            cache(1, "debug-sccache-v1-a-1", "refs/pull/1/merge", 1),
            cache(2, "node-cache-1", "refs/pull/1/merge", 1),
            cache(3, "debug-sccache-v1-a-2", MAIN, 2),
        ];
        assert!(ids(&caches).is_empty());
    }
}
