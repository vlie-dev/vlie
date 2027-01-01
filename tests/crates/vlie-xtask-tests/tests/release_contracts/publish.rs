// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use serde_json::Value;
    use std::{
        fs,
        path::{Path, PathBuf},
    };
    use vlie_xtask_release::release::publish::*;

    fn arguments(verification: &Path, signer: &str) -> PublishDraftArgs {
        PublishDraftArgs {
            target: Target {
                version: "1.2.3-alpha".to_owned(),
                dist: PathBuf::from("dist"),
                tag: "v1.2.3-alpha".to_owned(),
                snapshot: PathBuf::from("perf-snapshot.json"),
            },
            verification: verification.to_owned(),
            verify_result: "success".to_owned(),
            preparation_run: "11".to_owned(),
            signer: signer.to_owned(),
            server_url: "https://github.example".to_owned(),
            run_id: "22".to_owned(),
        }
    }

    #[test]
    fn a_release_is_public_only_with_the_assets_of_the_run() {
        let local = Assets::from(
            [("a.zip", "aa"), ("b.zip", "bb")]
                .map(|(name, sum)| (name.to_owned(), (PathBuf::from(name), sum.to_owned()))),
        );
        let asset = |name: &str, digest: Value| json!({"name": name, "digest": digest});
        let a = asset("a.zip", json!("sha256:aa"));
        let b = asset("b.zip", json!("sha256:bb"));
        let found = |assets: Value| differences(&local, &json!({ "assets": assets }));
        assert!(found(json!([b, a])).is_empty());
        assert_eq!(found(json!([a])), ["b.zip is missing"]);
        assert_eq!(
            found(json!([a, b, asset("c.zip", json!("sha256:cc"))])),
            ["c.zip is not an asset of this run"]
        );
        assert_eq!(
            found(json!([a, asset("b.zip", json!("sha256:xx"))])),
            ["b.zip has sha256:xx, not sha256:bb"]
        );
        assert_eq!(
            found(json!([a, asset("b.zip", Value::Null)])),
            ["b.zip has no digest, not sha256:bb"]
        );
        assert_eq!(found(Value::Null).len(), 2);
    }

    #[test]
    fn the_performance_figures_are_an_asset_of_the_release() {
        let dir = tempfile::tempdir().unwrap();
        let dist = dir.path().join("dist");
        let snapshot = dir.path().join("perf-snapshot.json");
        fs::create_dir(&dist).unwrap();
        fs::write(dist.join("a.zip"), "").unwrap();
        let mut target = arguments(dir.path(), "").target;
        target.dist = dist;
        target.snapshot.clone_from(&snapshot);
        assert!(target.assets().is_err(), "a release without its figures");

        fs::write(&snapshot, "{}").unwrap();
        let assets = target.assets().unwrap();
        assert_eq!(
            assets.keys().collect::<Vec<_>>(),
            ["a.zip", "perf-snapshot.json"]
        );
        assert_eq!(assets["perf-snapshot.json"].0, snapshot);
    }

    #[test]
    fn the_notes_name_the_build_the_signatures_and_the_evidence() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("darwin-x64.txt"), "darwin-x64 verified\n").unwrap();
        let info = json!({"build_id": "1.2.3+1.gabc", "signing": {
            "darwin-x64": "signed and notarized", "win32-x64": "unsigned",
        }});
        let args = arguments(dir.path(), "");
        let text = release_notes("### Added\n\n- A thing.", &info, "o/r", &args).unwrap();
        for part in [
            "### Added\n\n- A thing.\n\nBuild: `1.2.3+1.gabc`\n",
            "- darwin-x64: signed and notarized\n- win32-x64: unsigned\n",
            "[release acceptance run](https://github.example/o/r/actions/runs/11).",
            "tools/verify-release.sh v1.2.3-alpha <directory> o/r",
            "after download\n\n- darwin-x64 verified\n",
            "[workflow run](https://github.example/o/r/actions/runs/22). Its verification finished with `success`.",
        ] {
            assert!(text.contains(part), "{part}\n---\n{text}");
        }
        assert!(!text.contains("Windows signer"));

        let signed = json!({"build_id": "b", "signing": {"win32-arm64": "signed"}});
        assert!(release_notes("x", &signed, "o/r", &args).is_err());
        let args = arguments(dir.path(), "CN=Vlie");
        let text = release_notes("x", &signed, "o/r", &args).unwrap();
        assert!(text.ends_with("\nWindows signer: `CN=Vlie`\n"));
    }

    #[test]
    fn the_notes_need_a_result_of_the_macos_verification() {
        let dir = tempfile::tempdir().unwrap();
        let info = json!({"build_id": "b", "signing": {}});
        let args = arguments(dir.path(), "");
        assert!(release_notes("x", &info, "o/r", &args).is_err());
    }
}
