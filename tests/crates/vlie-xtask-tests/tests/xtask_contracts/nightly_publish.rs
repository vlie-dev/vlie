// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;

    use vlie_xtask::nightly::publish::*;
    use std::fs;
    use serde_json::Value;
    use vlie_xtask::nightly::parts::{self, Failures};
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
        assert_eq!(title(TAG), "Nightly 2026-12-31");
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
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.zip"), "a").unwrap();
        let record = checksums::record(dir.path(), "a.zip").unwrap();
        fs::write(dir.path().join(SUMS), record).unwrap();
        assert_eq!(assets(dir.path()).unwrap().len(), 2);
        fs::write(dir.path().join("b.zip"), "b").unwrap();
        assert!(assets(dir.path()).is_err());
        fs::remove_file(dir.path().join("b.zip")).unwrap();
        fs::write(dir.path().join("a.zip"), "changed").unwrap();
        assert!(assets(dir.path()).is_err());
    }
}
