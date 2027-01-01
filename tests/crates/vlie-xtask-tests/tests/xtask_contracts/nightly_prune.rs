// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use vlie_xtask::nightly::prune::*;
    use serde_json::Value;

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
        let refs = releases
            .iter()
            .map(|release| tag(release["tag_name"].as_str().unwrap()))
            .collect::<Vec<_>>();
        let outdated = outdated(&releases, &refs, 2).unwrap();
        assert_eq!(
            outdated.releases,
            [(1, "nightly-20261229"), (4, "nightly-20261130")]
        );
        assert_eq!(outdated.tags, ["nightly-20261229", "nightly-20261130"]);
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
}
