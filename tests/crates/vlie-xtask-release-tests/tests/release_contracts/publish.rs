// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use serde_json::Value;
    use std::path::{Path, PathBuf};
    use vlie_test_mocks::xtask_external::ScriptedCalls;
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
        let target = arguments(Path::new("verification"), "").target;
        let snapshot = target.snapshot.clone();
        let names = || ["a.zip".to_owned()];
        let mut digests = ScriptedCalls::new([
            Ok("aa".to_owned()),
            Err(anyhow::anyhow!("missing snapshot")),
        ]);
        assert!(
            target
                .assets(names(), |path| digests.call(path.to_owned()).unwrap())
                .is_err()
        );
        assert_eq!(
            digests.calls(),
            &[target.dist.join("a.zip"), snapshot.clone()]
        );

        let mut digests = ScriptedCalls::new([Ok("aa".to_owned()), Ok("bb".to_owned())]);
        let assets = target
            .assets(names(), |path| digests.call(path.to_owned()).unwrap())
            .unwrap();
        assert_eq!(
            assets.keys().collect::<Vec<_>>(),
            ["a.zip", "perf-snapshot.json"]
        );
        assert_eq!(assets["perf-snapshot.json"], (snapshot, "bb".to_owned()));
        assert_eq!(
            assets["a.zip"],
            (target.dist.join("a.zip"), "aa".to_owned())
        );

        assert!(
            target
                .assets(["perf-snapshot.json".to_owned()], |_| Ok("hash".to_owned()))
                .is_err()
        );
        assert!(
            target
                .assets(["../outside".to_owned()], |_| panic!("not an asset"))
                .is_err()
        );
        assert!(
            target
                .assets(["a.zip".to_owned(), "a.zip".to_owned()], |_| Ok(
                    "hash".to_owned()
                ))
                .is_err()
        );
    }

    #[test]
    fn the_notes_name_the_build_the_signatures_and_the_evidence() {
        let verification = ["darwin-x64 verified\n".to_owned()];
        let format = |changes, info, args: &PublishDraftArgs| {
            release_notes(
                &ReleaseEvidence {
                    changes,
                    info,
                    repository: "o/r",
                    verification: &verification,
                },
                args,
            )
        };
        let info = json!({"build_id": "1.2.3+1.gabc", "signing": {
            "darwin-x64": "signed and notarized", "win32-x64": "unsigned",
        }});
        let args = arguments(Path::new("verification"), "");
        let text = format("### Added\n\n- A thing.", &info, &args).unwrap();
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
        assert!(format("x", &signed, &args).is_err());
        let args = arguments(Path::new("verification"), "CN=Vlie");
        let text = format("x", &signed, &args).unwrap();
        assert!(text.ends_with("\nWindows signer: `CN=Vlie`\n"));
    }

    #[test]
    fn the_notes_need_a_result_of_the_macos_verification() {
        let info = json!({"build_id": "b", "signing": {}});
        let args = arguments(Path::new("verification"), "");
        let evidence = ReleaseEvidence {
            changes: "x",
            info: &info,
            repository: "o/r",
            verification: &[],
        };
        assert!(release_notes(&evidence, &args).is_err());
    }
}

use super::ports::{ScriptedCommands, output};
use anyhow::Result;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use vlie_test_mocks::xtask_github::ScriptedGitHub;
use vlie_xtask_core::github::{GitHub, Response};
use vlie_xtask_release::release::publish::*;

fn target(version: &str) -> Target {
    Target {
        version: version.into(),
        dist: "dist".into(),
        tag: format!("v{version}"),
        snapshot: "snapshot.json".into(),
    }
}
fn assets() -> Assets {
    Assets::from([
        (
            String::from("a.zip"),
            (PathBuf::from("dist/a.zip"), "aa".into()),
        ),
        (
            String::from("snapshot.json"),
            (PathBuf::from("snapshot.json"), "bb".into()),
        ),
    ])
}
fn publication<'a>(target: &'a Target, assets: &'a Assets) -> Publication<'a> {
    Publication {
        target,
        assets,
        root: Path::new("repo"),
        download: Path::new("download"),
    }
}
fn response(value: &Value) -> Result<Response> {
    Ok(Response {
        success: true,
        stdout: serde_json::to_vec(value).unwrap(),
        stderr: Vec::new(),
    })
}
fn release(draft: bool) -> Value {
    json!({"tag_name":"v1.2.3","draft":draft,"assets":[{"id":1,"name":"a.zip","digest":"sha256:aa"},{"id":2,"name":"snapshot.json","digest":"sha256:bb"}]})
}

#[test]
fn publication_retries_draft_by_deleting_foreign_assets_uploading_notes_and_verifying_download() {
    let mut existing = release(true);
    existing["assets"].as_array_mut().unwrap().extend([
        json!({"id":3,"name":"old.zip"}),
        json!({"id":4,"name":"older.zip"}),
    ]);
    let gh = ScriptedGitHub::new([
        response(&json!([[existing]])),
        response(&Value::Null),
        response(&Value::Null),
    ]);
    let github = GitHub::with_transport("o/r", &gh);
    let mut io = ScriptedCommands::new((0..4).map(|_| output(0, "", "")));
    draft_with(
        &mut io,
        &github,
        &publication(&target("1.2.3"), &assets()),
        Path::new("notes.md"),
    )
    .unwrap();
    let api = gh.calls();
    assert_eq!(api[0].path, "repos/o/r/releases?per_page=100");
    assert_eq!(api[1].path, "repos/o/r/releases/assets/3");
    assert_eq!(api[2].path, "repos/o/r/releases/assets/4");
    let calls = io.calls();
    assert_eq!(
        calls[0].args,
        [
            "release",
            "upload",
            "v1.2.3",
            "--repo",
            "o/r",
            "--clobber",
            Path::new("dist").join("a.zip").to_str().unwrap(),
            "snapshot.json"
        ]
    );
    assert_eq!(
        calls[1].args,
        [
            "release",
            "edit",
            "v1.2.3",
            "--repo",
            "o/r",
            "--notes-file",
            "notes.md"
        ]
    );
    assert_eq!(
        calls[2].args,
        [
            "release",
            "download",
            "v1.2.3",
            "--repo",
            "o/r",
            "--dir",
            "download",
            "--pattern",
            "vlie-*",
            "--pattern",
            "SHA256SUMS"
        ]
    );
    assert_eq!(calls[3].args, ["refs/tags/v1.2.3", "download", "o/r"]);
}

#[test]
fn publication_creates_only_missing_draft_with_expected_release_channel() {
    for (version, prerelease) in [("1.2.3", false), ("1.2.3-beta", true)] {
        let github = GitHub::with_transport("o/r", ScriptedGitHub::new([response(&json!([[]]))]));
        let mut io = ScriptedCommands::new((0..3).map(|_| output(0, "", "")));
        draft_with(
            &mut io,
            &github,
            &publication(&target(version), &assets()),
            Path::new("notes.md"),
        )
        .unwrap();
        let args = &io.calls()[0].args;
        assert_eq!(args[0..2], ["release", "create"]);
        assert!(args.contains(&format!("--prerelease={prerelease}").into()));
        assert!(args.contains(&"--verify-tag".into()));
        assert!(args.contains(&"--draft".into()));
    }
}

#[test]
fn publication_refuses_public_duplicate_malformed_drafts_and_failed_foreign_asset_deletion() {
    for (value, reason) in [
        (json!([[release(false)]]), "already published"),
        (
            json!([[release(true), release(true)]]),
            "more than one release",
        ),
        (
            json!([[{"tag_name":"v1.2.3","draft":true}]]),
            "no list of assets",
        ),
        (
            json!([[{"tag_name":"v1.2.3","draft":true,"assets":[{}]}]]),
            "no name",
        ),
        (
            json!([[{"tag_name":"v1.2.3","draft":true,"assets":[{"name":"foreign"}]}]]),
            "no ID",
        ),
    ] {
        let github = GitHub::with_transport("o/r", ScriptedGitHub::new([response(&value)]));
        let mut io = ScriptedCommands::new([]);
        assert!(
            draft_with(
                &mut io,
                &github,
                &publication(&target("1.2.3"), &assets()),
                Path::new("notes.md")
            )
            .unwrap_err()
            .to_string()
            .contains(reason)
        );
        assert!(io.calls().is_empty());
    }
    let gh = ScriptedGitHub::new([
        response(
            &json!([[{"tag_name":"v1.2.3","draft":true,"assets":[{"name":"foreign","id":3}]}]]),
        ),
        Ok(Response {
            success: false,
            stdout: Vec::new(),
            stderr: b"Forbidden (HTTP 403)".to_vec(),
        }),
    ]);
    let github = GitHub::with_transport("o/r", &gh);
    let mut io = ScriptedCommands::new([]);
    assert!(
        draft_with(
            &mut io,
            &github,
            &publication(&target("1.2.3"), &assets()),
            Path::new("notes.md")
        )
        .is_err()
    );
    assert!(io.calls().is_empty());
    assert_eq!(gh.calls().len(), 2);
}

#[test]
fn final_publication_verifies_exact_assets_and_stops_on_edit_download_or_attestation_failure() {
    for (remote, reason) in [
        (json!([[]]), "no draft"),
        (
            json!([[{"tag_name":"v1.2.3","draft":true,"assets":[]}]]),
            "not those of this run",
        ),
    ] {
        let github = GitHub::with_transport("o/r", ScriptedGitHub::new([response(&remote)]));
        let mut io = ScriptedCommands::new([]);
        assert!(
            publish_with(&mut io, &github, &publication(&target("1.2.3"), &assets()))
                .unwrap_err()
                .to_string()
                .contains(reason)
        );
        assert!(io.calls().is_empty());
    }
    for draft in [true, false] {
        let github = GitHub::with_transport(
            "o/r",
            ScriptedGitHub::new([response(&json!([[release(draft)]]))]),
        );
        let mut io = ScriptedCommands::new((0..3).map(|_| output(0, "", "")));
        publish_with(&mut io, &github, &publication(&target("1.2.3"), &assets())).unwrap();
        assert_eq!(
            io.calls()[0].args,
            [
                "release",
                "edit",
                "v1.2.3",
                "--repo",
                "o/r",
                "--draft=false",
                "--prerelease=false"
            ]
        );
    }
    for failed in 0..3 {
        let github = GitHub::with_transport(
            "o/r",
            ScriptedGitHub::new([response(&json!([[release(true)]]))]),
        );
        let mut io =
            ScriptedCommands::new((0..=failed).map(|i| output(u8::from(i == failed), "", "")));
        assert!(publish_with(&mut io, &github, &publication(&target("1.2.3"), &assets())).is_err());
        assert_eq!(io.calls().len(), failed + 1);
    }
}
