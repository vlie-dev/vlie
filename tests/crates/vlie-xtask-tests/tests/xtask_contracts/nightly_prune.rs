// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use serde_json::Value;
    use vlie_xtask::nightly::prune::*;

    fn release(id: u64, tag: &str) -> Value {
        json!({"id": id, "tag_name": tag, "draft": false, "prerelease": true})
    }

    fn tag(name: &str) -> Value {
        json!({"ref": format!("refs/tags/{name}")})
    }

    #[test]
    fn the_newest_builds_stay_in_any_order_of_the_list() {
        let releases = [
            release(1, "nightly-20261229"),
            release(2, "nightly-20270101"),
            release(3, "nightly-20261231"),
            release(4, "nightly-20261130"),
        ];
        let mut refs = releases
            .iter()
            .map(|release| tag(release["tag_name"].as_str().unwrap()))
            .collect::<Vec<_>>();
        for _ in 0..2 {
            let result = outdated(&releases, &refs, 2).unwrap();
            assert_eq!(
                result.releases,
                [(1, "nightly-20261229"), (4, "nightly-20261130")]
            );
            assert_eq!(result.tags, ["nightly-20261229", "nightly-20261130"]);
            refs.reverse();
        }
    }

    #[test]
    fn no_other_release_or_tag_is_deleted_or_counted() {
        let names = [
            "v0.0.1",
            "v1.0.0-rc",
            "v20260101",
            "nightly",
            "nightly-",
            "nightly-2026010",
            "nightly-202601011",
            "nightly-20260101-v1",
            "nightly-2026010x",
            "nightly-v1.0.0",
            "nightly-2026-1-1",
            "xnightly-20260101",
            "Nightly-20260101",
            "nightly-20260101\n",
            "nightly-٢٠٢٦٠١٠١",
            "nightly-20260229",
            "nightly-20261301",
        ];
        let mut releases: Vec<Value> = (100..).zip(names).map(|(id, n)| release(id, n)).collect();
        let mut refs: Vec<Value> = names.iter().map(|name| tag(name)).collect();
        for (id, name) in [(1, "nightly-20261230"), (2, "nightly-20261231")] {
            releases.push(release(id, name));
            refs.push(tag(name));
        }
        assert_eq!(outdated(&releases, &refs, 2).unwrap(), Outdated::default());
        let outdated = outdated(&releases, &refs, 1).unwrap();
        assert_eq!(outdated.releases, [(1, "nightly-20261230")]);
        assert_eq!(outdated.tags, ["nightly-20261230"]);
    }

    #[test]
    fn too_few_builds_leave_everything() {
        let releases = [release(1, "nightly-20261230")];
        let refs = [tag("nightly-20250101"), tag("nightly-20261230")];
        assert_eq!(outdated(&releases, &refs, 7).unwrap(), Outdated::default());
        assert_eq!(outdated(&[], &refs, 7).unwrap(), Outdated::default());
    }

    #[test]
    fn a_tag_whose_release_is_gone_goes_once_it_is_old() {
        let releases = [
            release(1, "nightly-20261229"),
            release(2, "nightly-20261231"),
        ];
        let refs = [
            tag("nightly-20261228"),
            tag("nightly-20261229"),
            tag("nightly-20261230"),
            tag("nightly-20261231"),
        ];
        let outdated = outdated(&releases, &refs, 2).unwrap();
        assert!(outdated.releases.is_empty());
        assert_eq!(outdated.tags, ["nightly-20261228"]);
    }

    /// The draft of a stable release is somebody's work, and stays.
    #[test]
    fn the_draft_of_a_stopped_upload_goes_and_does_not_count() {
        let draft = |id: u64, tag: &str| {
            let mut draft = release(id, tag);
            draft["draft"] = json!(true);
            draft
        };
        let releases = [
            draft(3, "nightly-20270101"),
            draft(4, "v1.0.0"),
            release(1, "nightly-20261230"),
            release(2, "nightly-20261231"),
        ];
        for keep in [2, 7] {
            assert_eq!(
                outdated(&releases, &[], keep).unwrap(),
                Outdated {
                    drafts: vec![(3, "nightly-20270101")],
                    ..Outdated::default()
                }
            );
        }
    }

    fn response(value: &Value) -> anyhow::Result<vlie_xtask_core::github::Response> {
        Ok(vlie_xtask_core::github::Response {
            success: true,
            stdout: value.to_string().into_bytes(),
            stderr: Vec::new(),
        })
    }

    #[test]
    fn pruning_dry_run_and_retries_preserve_release_before_tag_order() {
        use vlie_test_mocks::xtask_github::ScriptedGitHub;
        use vlie_xtask_core::github::GitHub;
        let releases = json!([[
            release(1, "nightly-20261229"),
            release(2, "nightly-20261231")
        ]]);
        let refs = json!([[tag("nightly-20261229"), tag("nightly-20261231")]]);
        for dry_run in [false, true] {
            let mut replies = vec![response(&releases), response(&refs)];
            if !dry_run {
                replies.extend([response(&json!(null)), response(&json!(null))]);
            }
            let transport = ScriptedGitHub::new(replies);
            let github = GitHub::with_transport("o/r", &transport);
            assert!(prune(&github, 1, dry_run).unwrap().contains(if dry_run {
                "would be removed"
            } else {
                "were removed"
            }));
            let calls = transport.calls();
            if dry_run {
                assert_eq!(calls.len(), 2);
            } else {
                assert_eq!(calls[2].path, "repos/o/r/releases/1");
                assert_eq!(calls[3].path, "repos/o/r/git/refs/tags/nightly-20261229");
            }
        }
        let transport = ScriptedGitHub::new([
            response(&releases),
            response(&refs),
            Err(anyhow::anyhow!("network")),
        ]);
        assert!(prune(&GitHub::with_transport("o/r", &transport), 1, false).is_err());
        assert_eq!(transport.calls().len(), 3);
    }

    #[test]
    fn pruning_rejects_zero_retention_and_duplicate_release_identity() {
        assert!(outdated(&[], &[], 0).is_err());
        for releases in [
            [release(1, "nightly-20261229"), release(1, "v1.0.0")],
            [
                release(1, "nightly-20261229"),
                release(2, "nightly-20261229"),
            ],
        ] {
            assert!(outdated(&releases, &[], 1).is_err());
        }
    }

    #[test]
    fn unfinished_nightly_drafts_lose_their_tags_even_below_the_retention_limit() {
        let draft = |id, name| json!({"id": id, "tag_name": name, "draft": true});
        let releases = [
            release(1, "nightly-20260101"),
            draft(2, "nightly-20260102"),
            draft(3, "nightly-20251231"),
            draft(4, "v1.0.0"),
        ];
        let refs = [
            tag("nightly-20260101"),
            tag("nightly-20260102"),
            tag("nightly-20251231"),
            tag("v1.0.0"),
            tag("nightly-20251230"),
        ];
        for keep in [1, 7] {
            let result = outdated(&releases, &refs, keep).unwrap();
            assert_eq!(
                result.drafts,
                [(2, "nightly-20260102"), (3, "nightly-20251231")]
            );
            assert!(result.releases.is_empty());
            assert!(result.tags.contains(&"nightly-20260102"));
            assert!(result.tags.contains(&"nightly-20251231"));
            assert!(!result.tags.contains(&"nightly-20260101"));
            assert!(!result.tags.contains(&"v1.0.0"));
            assert_eq!(result.tags.contains(&"nightly-20251230"), keep == 1);
        }
    }

    #[test]
    fn pruning_a_draft_waits_for_release_deletion_before_deleting_its_tag() {
        use vlie_test_mocks::xtask_github::ScriptedGitHub;
        use vlie_xtask_core::github::GitHub;
        let drafts = json!([[{"id": 7, "tag_name": "nightly-20260102", "draft": true}]]);
        let refs = json!([[tag("nightly-20260102"), tag("v1.0.0")]]);
        for success in [true, false] {
            let mut replies = vec![response(&drafts), response(&refs)];
            if success {
                replies.extend([response(&json!(null)), response(&json!(null))]);
            } else {
                replies.push(Err(anyhow::anyhow!("failed release deletion")));
            }
            let transport = ScriptedGitHub::new(replies);
            assert_eq!(
                prune(&GitHub::with_transport("o/r", &transport), 7, false).is_ok(),
                success
            );
            let calls = transport.calls();
            assert_eq!(calls[2].path, "repos/o/r/releases/7");
            if success {
                assert_eq!(calls[3].path, "repos/o/r/git/refs/tags/nightly-20260102");
                assert_eq!(calls.len(), 4);
            } else {
                assert_eq!(calls.len(), 3);
            }
        }
    }
}
