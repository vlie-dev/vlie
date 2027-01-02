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

mod retirement {
    use serde_json::{Value, json};
    use vlie_test_mocks::xtask_github::ScriptedGitHub;
    use vlie_xtask::ci::caches::{MAIN, RetireCachesArgs, retire_caches};
    use vlie_xtask_core::github::{GitHub, Response};

    fn reply(value: &Value) -> anyhow::Result<Response> {
        Ok(Response {
            success: true,
            stdout: value.to_string().into_bytes(),
            stderr: Vec::new(),
        })
    }

    fn main(commit: &str) -> anyhow::Result<Response> {
        reply(&json!({"object":{"sha":commit}}))
    }

    fn listed() -> anyhow::Result<Response> {
        reply(&json!([{"actions_caches":[
            {"id":1,"key":"debug-sccache-v1-old","ref":MAIN,"created_at":"2026-12-01T00:00:00Z","size_in_bytes":5},
            {"id":2,"key":"debug-sccache-v1-new","ref":MAIN,"created_at":"2026-12-02T00:00:00Z","size_in_bytes":10},
            {"id":3,"key":"unknown","ref":MAIN,"created_at":"2026-12-03T00:00:00Z","size_in_bytes":7},
            {"id":4,"key":"unknown","ref":"refs/pull/1/merge","created_at":"2026-12-04T00:00:00Z","size_in_bytes":9}
        ]}]))
    }

    fn args(dry_run: bool) -> RetireCachesArgs {
        RetireCachesArgs {
            commit: "current".to_owned(),
            dry_run,
            budget: 18,
        }
    }

    #[test]
    fn retirement_dry_run_counts_all_refs_without_deleting_anything() {
        let transport = ScriptedGitHub::new([main("current"), listed()]);
        let github = GitHub::with_transport("owner/repo", &transport);
        let mut lines = Vec::new();
        let mut summary = String::new();
        retire_caches(
            &github,
            &args(true),
            |line| {
                lines.push(line.to_owned());
                Ok(())
            },
            |text| {
                summary = text.to_owned();
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            lines,
            [
                "retiring unknown (7 bytes)",
                "retiring debug-sccache-v1-old (5 bytes)",
                "::warning::the repository caches exceed the budget of 18 bytes",
            ]
        );
        assert_eq!(
            summary,
            "Repository caches: 19 of 18 bytes, after retiring 2 of them."
        );
        assert_eq!(transport.calls().len(), 2);
    }

    #[test]
    fn retirement_rechecks_main_before_every_deletion() {
        let transport = ScriptedGitHub::new([
            main("current"),
            listed(),
            main("current"),
            reply(&json!(null)),
            main("next"),
        ]);
        let github = GitHub::with_transport("owner/repo", &transport);
        let mut lines = Vec::new();
        let mut summary = String::new();
        retire_caches(
            &github,
            &args(false),
            |line| {
                lines.push(line.to_owned());
                Ok(())
            },
            |text| {
                summary = text.to_owned();
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "retiring unknown (7 bytes)");
        assert!(lines[1].contains("has moved past current"));
        assert_eq!(
            lines[2],
            "::warning::the repository caches exceed the budget of 18 bytes"
        );
        assert_eq!(
            summary,
            "Repository caches: 24 of 18 bytes, after retiring 1 of them."
        );
        let calls = transport.calls();
        assert_eq!(calls.len(), 5);
        assert!(calls[3].path.ends_with("/actions/caches/3"));
        assert_eq!(calls[3].arguments, ["--method", "DELETE"]);
        assert!(calls[4].path.ends_with("/git/ref/heads/main"));
    }

    #[test]
    fn retirement_refuses_a_stale_checkout_and_invalid_cache_usage_before_deletion() {
        let transport = ScriptedGitHub::new([main("next")]);
        let github = GitHub::with_transport("owner/repo", &transport);
        retire_caches(
            &github,
            &args(false),
            |_| Ok(()),
            |_| panic!("no summary for stale checkout"),
        )
        .unwrap();
        assert_eq!(transport.calls().len(), 1);
        for (ids, sizes) in [([1, 1], [1, 1]), ([1, 2], [u64::MAX, 1])] {
            let caches = ids.into_iter().zip(sizes).map(|(id, size)| json!({
                "id":id,"key":"unknown","ref":MAIN,"created_at":"2026-12-01T00:00:00Z","size_in_bytes":size,
            })).collect::<Vec<_>>();
            let transport =
                ScriptedGitHub::new([main("current"), reply(&json!([{"actions_caches":caches}]))]);
            let github = GitHub::with_transport("owner/repo", &transport);
            assert!(
                retire_caches(
                    &github,
                    &args(false),
                    |_| panic!("invalid listing"),
                    |_| panic!("invalid listing")
                )
                .is_err()
            );
            assert_eq!(transport.calls().len(), 2);
        }
    }

    #[test]
    fn retirement_propagates_deletion_failure_without_retiring_another_cache() {
        let transport = ScriptedGitHub::new([
            main("current"),
            listed(),
            main("current"),
            Err(anyhow::anyhow!("delete failed")),
        ]);
        let github = GitHub::with_transport("owner/repo", &transport);
        let error = retire_caches(
            &github,
            &args(false),
            |_| Ok(()),
            |_| panic!("delete failed"),
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "delete failed");
        assert_eq!(transport.calls().len(), 4);
    }
}
