// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use serde_json::Value;
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_test_mocks::xtask_external::exit_status;
    use vlie_test_mocks::xtask_github::ScriptedGitHub;
    use vlie_xtask::nightly::parts::{self, Failures};
    use vlie_xtask::nightly::publish::*;
    use vlie_xtask_core::filesystem::effects::FileSystem;
    use vlie_xtask_core::github::{GitHub, Response};
    use vlie_xtask_release::release::checksums::{self, SUMS};

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    const TAG: &str = "nightly-20261231";

    fn reference(commit: &str) -> Value {
        json!({"ref": format!("refs/tags/{TAG}"), "object": {"sha": commit, "type": "commit"}})
    }

    fn release(draft: bool) -> Value {
        json!({"id": 1, "tag_name": TAG, "draft": draft})
    }

    #[test]
    fn the_tag_has_the_date_of_the_build() {
        let info = |id: &str| json!({"build_id": id, "commit": COMMIT});
        assert_eq!(
            tag(&info("nightly+20261231.g0123456789ab"), COMMIT).unwrap(),
            TAG
        );
        assert_eq!(title(TAG).unwrap(), "Nightly 2026-12-31");
        for id in [
            "0.0.5+20261231.g0123456789ab",
            "nightly+20261231.gba9876543210",
            "nightly+2026123.g0123456789ab",
            "nightly+20261231.g0123456",
            "nightly+20261231",
            "",
        ] {
            assert!(tag(&info(id), COMMIT).is_err(), "{id}");
        }
        let other = json!({"build_id": "nightly+20261231.g0123456789ab", "commit": "0123456789ab"});
        assert!(tag(&other, COMMIT).is_err());
    }

    #[test]
    fn the_text_names_what_failed() {
        let url = "https://example.org/1";
        let text = notes(TAG, COMMIT, &Failures::new(), url);
        assert!(
            text.contains("[The nightly run](https://example.org/1) passed."),
            "{text}"
        );
        assert!(!text.contains("didn't"), "{text}");
        let failed = parts::from_line("corpora=failed fuzz=failed memory=cancelled").unwrap();
        let text = notes(TAG, COMMIT, &failed, url);
        assert!(
            text.contains("\n\n- `corpora`: failed\n- `fuzz`: failed\n- `memory`: cancelled\n\n"),
            "{text}"
        );
        assert!(text.contains("fuzz its readers"), "{text}");
        assert!(text.contains("--version nightly-20261231"), "{text}");
    }

    #[test]
    fn a_date_is_published_once() {
        let released = [release(false)];
        let published =
            |refs: &[Value], releases: &[Value]| is_published(TAG, COMMIT, refs, releases);
        assert!(!published(&[], &[]).unwrap());
        assert!(published(&[reference(COMMIT)], &released).unwrap());
        for releases in [&released[..], &[]] {
            let error = published(&[reference("other")], releases).unwrap_err();
            assert!(
                error.to_string().contains("is the build of other"),
                "{error}"
            );
        }
        assert!(published(&[], &released).is_err());
    }

    /// GitHub makes the tag when a draft is published.
    #[test]
    fn a_stopped_upload_is_tried_again() {
        assert!(!is_published(TAG, COMMIT, &[], &[release(true)]).unwrap());
        assert!(!is_published(TAG, COMMIT, &[reference(COMMIT)], &[]).unwrap());
    }

    #[test]
    fn a_file_without_a_checksum_is_not_published() {
        let mut files = MemoryFileSystem::default();
        let dir = Path::new("/packages");
        files.put_file(dir.join("a.zip"), "a");
        let record =
            checksums::record_for("a.zip", &digest(&files, &dir.join("a.zip")).unwrap()).unwrap();
        files.put_file(dir.join(SUMS), record);
        assert_eq!(assets(&files, dir, digest).unwrap().len(), 2);
        files.put_file(dir.join("b.zip"), "b");
        assert!(assets(&files, dir, digest).is_err());
        files.remove_file(&dir.join("b.zip")).unwrap();
        files.put_file(dir.join("a.zip"), "changed");
        assert!(assets(&files, dir, digest).is_err());
        files.put_symlink(dir.join("a.zip"), "/elsewhere");
        assert!(assets(&files, dir, digest).is_err());
    }

    fn digest(files: &dyn FileSystem, path: &Path) -> anyhow::Result<String> {
        checksums::sha256_reader(files.read_bytes(path)?.as_slice())
    }

    fn packages() -> MemoryFileSystem {
        let mut files = MemoryFileSystem::default();
        files.put_file(
            "/packages/build-info.json",
            json!({"build_id":"nightly+20261231.g0123456789ab","commit":COMMIT}).to_string(),
        );
        files.put_file("/packages/a.zip", "asset");
        vlie_xtask::nightly::package::write_sums(&mut files, Path::new("/packages"), digest)
            .unwrap();
        files
    }

    fn inputs() -> PublishInputs<'static> {
        PublishInputs {
            directory: Path::new("/packages"),
            commit: COMMIT,
            reference: "refs/heads/main",
            failed: "fuzz=failed",
            server: "https://example.org",
            run: 42,
        }
    }

    fn response(value: &Value) -> anyhow::Result<Response> {
        Ok(Response {
            success: true,
            stdout: value.to_string().into_bytes(),
            stderr: Vec::new(),
        })
    }

    #[test]
    fn publication_replaces_a_draft_then_uploads_the_sorted_assets() {
        let files = packages();
        let transport = ScriptedGitHub::new([
            response(&json!([[]])),
            response(&json!([[release(true)]])),
            response(&json!(null)),
        ]);
        let github = GitHub::with_transport("owner/repo", &transport);
        let summary = publish(&files, &github, &inputs(), digest, |command| {
            assert_eq!(command.get_program(), "gh");
            let args: Vec<_> = command
                .get_args()
                .map(|arg| arg.to_str().unwrap())
                .collect();
            assert_eq!(
                &args[..6],
                &[
                    "release",
                    "create",
                    TAG,
                    "/packages/SHA256SUMS",
                    "/packages/a.zip",
                    "/packages/build-info.json"
                ]
            );
            assert!(args.contains(&COMMIT));
            assert!(args.contains(&"--prerelease"));
            assert!(args.contains(&"Nightly 2026-12-31"));
            assert!(
                args.last()
                    .unwrap()
                    .contains("https://example.org/owner/repo/actions/runs/42")
            );
            Ok(exit_status(0))
        })
        .unwrap();
        assert_eq!(summary, "Published nightly-20261231 with 3 files.");
        assert_eq!(transport.calls()[2].path, "repos/owner/repo/releases/1");
    }

    #[test]
    fn publication_skips_an_existing_build_and_validates_before_remote_effects() {
        let files = packages();
        let transport = ScriptedGitHub::new([
            response(&json!([[reference(COMMIT)]])),
            response(&json!([[release(false)]])),
        ]);
        let github = GitHub::with_transport("owner/repo", &transport);
        assert!(
            publish(&files, &github, &inputs(), digest, |_| panic!("gh"))
                .unwrap()
                .contains("already published")
        );
        let transport = ScriptedGitHub::new([]);
        let github = GitHub::with_transport("owner/repo", &transport);
        let mut invalid = inputs();
        invalid.reference = "refs/heads/feature";
        assert!(publish(&files, &github, &invalid, digest, |_| panic!("gh")).is_err());
        assert!(transport.calls().is_empty());
        assert!(title("nightly-20260229").is_err());
        assert!(title("x").is_err());
    }

    #[test]
    fn publish_failure_is_reported() {
        for status in [Ok(exit_status(1)), Err(std::io::ErrorKind::NotFound.into())] {
            let files = packages();
            let transport = ScriptedGitHub::new([response(&json!([[]])), response(&json!([[]]))]);
            let github = GitHub::with_transport("owner/repo", &transport);
            let mut status = Some(status);
            assert!(
                publish(&files, &github, &inputs(), digest, |_| status
                    .take()
                    .unwrap())
                .is_err()
            );
        }
        assert!(
            is_published(
                TAG,
                COMMIT,
                &[json!({"ref":format!("refs/tags/{TAG}")})],
                &[]
            )
            .is_err()
        );
        assert!(is_published(TAG, COMMIT, &[], &[json!({"tag_name":TAG})]).is_err());
    }
}
