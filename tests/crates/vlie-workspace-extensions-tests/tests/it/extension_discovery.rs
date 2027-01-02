// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_extension_starlark::{MANIFEST_FILE, StarlarkHost};
use vlie_salsa::ExtensionHost;
use vlie_workspace_extensions::{
    CollectedExtensions, ExtensionTrust, PROJECT_EXTENSIONS_DIR, collect_extensions,
};

const MANIFEST: &str = r#"
[extension]
id = "lombok"
version = "2.0.0"
api = ">=1.0, <2.0"
kinds = ["plugin"]

[plugin]
entry = "main.star"

[enable]
always = true
"#;

fn write_extension(root: &Path, dir: &str, manifest: &str) {
    let dir = root.join(PROJECT_EXTENSIONS_DIR).join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(MANIFEST_FILE), manifest).unwrap();
    std::fs::write(
        dir.join("main.star"),
        "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
    )
    .unwrap();
}

#[test]
fn a_project_without_extensions_loads_the_bundled_ones() {
    let tmp = tempfile::TempDir::new().unwrap();
    let CollectedExtensions {
        host,
        refused,
        skipped,
    } = collect_extensions(tmp.path(), ExtensionTrust::Trusted);
    assert!(skipped.is_empty());
    assert!(refused.is_empty());
    assert_eq!(
        host.extensions().len(),
        StarlarkHost::bundled_sources().len()
    );
    let mut bundled = StarlarkHost::default();
    for source in StarlarkHost::bundled_sources() {
        bundled.load_source(&source).unwrap();
    }
    assert_eq!(host.extensions(), bundled.extensions());
}

#[test]
fn untrusted_extensions_leave_bundled_extensions_active() {
    let tmp = tempfile::TempDir::new().unwrap();
    write_extension(tmp.path(), "my-lombok", MANIFEST);
    let dir = tmp.path().join(PROJECT_EXTENSIONS_DIR).join("my-lombok");
    std::fs::write(dir.join("main.star"), "invalid entry").unwrap();
    let CollectedExtensions {
        host,
        refused,
        skipped,
    } = collect_extensions(tmp.path(), ExtensionTrust::Untrusted);
    assert!(refused.is_empty());
    assert_eq!(skipped, [dir]);
    let mut bundled = StarlarkHost::default();
    for source in StarlarkHost::bundled_sources() {
        bundled.load_source(&source).unwrap();
    }
    assert_eq!(host.extensions(), bundled.extensions());
}

#[test]
fn an_in_project_extension_replaces_the_bundled_one_of_its_id() {
    let tmp = tempfile::TempDir::new().unwrap();
    write_extension(tmp.path(), "my-lombok", MANIFEST);
    let CollectedExtensions {
        host,
        refused,
        skipped,
    } = collect_extensions(tmp.path(), ExtensionTrust::Trusted);
    assert!(skipped.is_empty());
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(
        host.extensions().len(),
        StarlarkHost::bundled_sources().len()
    );
    assert!(
        host.extensions()
            .iter()
            .any(|info| info.id == "lombok" && info.processor.is_none())
    );
}

#[test]
fn an_invalid_or_duplicate_extension_is_refused_and_named() {
    let tmp = tempfile::TempDir::new().unwrap();
    write_extension(tmp.path(), "a", &MANIFEST.replace("lombok", "dup"));
    write_extension(tmp.path(), "b", &MANIFEST.replace("lombok", "dup"));
    write_extension(tmp.path(), "c", &MANIFEST.replace(">=1.0, <2.0", ">=9.0"));
    let CollectedExtensions {
        host,
        refused,
        skipped,
    } = collect_extensions(tmp.path(), ExtensionTrust::Trusted);
    assert!(skipped.is_empty());
    assert_eq!(
        host.extensions().len(),
        StarlarkHost::bundled_sources().len()
    );
    assert_eq!(refused.len(), 3, "{refused:?}");
    assert!(refused.iter().any(|r| r.reason.contains("API")));
}

/// REQ-8814: an extension whose entry file fails when evaluated is
/// refused with the reason, so the user sees it, and the others load.
#[test]
fn an_extension_that_fails_to_evaluate_is_refused_and_named() {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = tmp.path().join(PROJECT_EXTENSIONS_DIR).join("hostile");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(MANIFEST_FILE),
        MANIFEST.replace("lombok", "hostile"),
    )
    .unwrap();
    for (entry, reason) in [
        ("PLUGIN = plugin(members = lambda cls: [open])\n", "open"),
        ("load(\"x.star\", \"y\")\n", "load"),
        (
            "x = [0 for i in range(2147483647) if False]\nPLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
            "budget",
        ),
    ] {
        std::fs::write(dir.join("main.star"), entry).unwrap();
        let CollectedExtensions {
            host,
            refused,
            skipped,
        } = collect_extensions(tmp.path(), ExtensionTrust::Trusted);
        assert!(skipped.is_empty());
        assert_eq!(
            host.extensions().len(),
            StarlarkHost::bundled_sources().len(),
            "{reason}"
        );
        assert_eq!(refused.len(), 1, "{reason}: {refused:?}");
        assert!(refused[0].location.ends_with("hostile"), "{refused:?}");
    }
}

#[test]
fn skipped_extension_notice_matches_each_trust_policy() {
    use std::path::PathBuf;
    use vlie_project_model::TrustPolicy;
    use vlie_workspace_extensions::skipped_extensions_notice;

    let skipped = [PathBuf::from("first\nline"), PathBuf::from("second")];
    for (policy, advice) in [
        (
            TrustPolicy::UserList,
            " Run `vlie trust --grant` in the workspace.",
        ),
        (
            TrustPolicy::ClientUntrusted,
            " Grant workspace trust in your editor.",
        ),
        (TrustPolicy::ClientTrusted, ""),
    ] {
        assert_eq!(
            skipped_extensions_notice(&skipped, policy),
            format!(
                "Workspace extensions skipped until trusted: first\\nline, second.{advice} \
             Diagnostics about generated members may be wrong until then."
            )
        );
    }
    assert_eq!(ExtensionTrust::from(true), ExtensionTrust::Trusted);
    assert_eq!(ExtensionTrust::from(false), ExtensionTrust::Untrusted);
}
