// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public editor protocol checks against source snapshots.

use vlie_xtask_verify::editor_protocol::{self, Sources, check};

const LSP: &str = "crates/app/vlie-lsp/src/";
const LSP_PROTO: &str = "crates/app/vlie-lsp-protocol/src/";
const LSP_RUNTIME: &str = "crates/app/vlie-lsp-session/src/";
const LEGACY_LSP: &str = "crates/vlie-lsp/src/";
const PROTOCOL: &str = "crates/app/vlie-lsp-protocol/src/protocol.rs";
const LEGACY_PROTOCOL: &str = "crates/vlie-lsp/src/protocol.rs";

fn live() -> Sources {
    let root = vlie_xtask_core::workspace::workspace_root().unwrap();
    editor_protocol::files_now(&root).unwrap()
}

/// `base` with the first `old` in `path` replaced by `new`.
fn replaced(base: &Sources, path: &str, old: &str, new: &str) -> Sources {
    let mut changed = base.clone();
    let source = &base[path];
    assert!(source.contains(old), "{path}: {old}");
    changed.insert(path.to_owned(), source.replacen(old, new, 1));
    changed
}

fn rejection(base: &Sources, current: &Sources) -> String {
    check(base, current).unwrap_err().to_string()
}

fn with_version(source: &str, version: u64) -> String {
    regex::Regex::new(r"pub const EDITOR_PROTOCOL: u32 = (\d+);")
        .unwrap()
        .replace(
            source,
            format!("pub const EDITOR_PROTOCOL: u32 = {version};"),
        )
        .into_owned()
}

#[test]
fn new_custom_method_requires_a_bump() {
    let base = live();
    let mut changed = base.clone();
    changed.insert(
        format!("{LSP}new_request.rs"),
        r#"LspRequestMethod::Custom("vlie/newRequest")"#.to_owned(),
    );
    assert!(rejection(&base, &changed).contains("Raise EDITOR_PROTOCOL"));
}

#[test]
fn a_test_module_method_does_not_require_a_bump() {
    let base = live();
    for path in [
        "delivery/scope_tests.rs",
        "poison/tests.rs",
        "guard/tests/x.rs",
    ] {
        let mut changed = base.clone();
        changed.insert(
            format!("{LSP}{path}"),
            r#"LspRequestMethod::Custom("test/request")"#.to_owned(),
        );
        check(&base, &changed).unwrap();
    }
}

#[test]
fn version_cannot_decrease() {
    let base = live();
    let mut changed = base.clone();
    let protocol = PROTOCOL;
    changed.insert(protocol.to_owned(), with_version(&base[protocol], 0));
    assert!(rejection(&base, &changed).contains("Missing positive editor protocol version"));
}

#[test]
fn protocol_version_and_wire_ranges_survive_a_crate_move() {
    let protocol = "pub const EDITOR_PROTOCOL: u32 = 13;";
    let before = format!(
        "pub const CUSTOM_REQUESTS: [&str; 1] = [crate::request::TreeRequest::METHOD.as_str()];\n{protocol}"
    );
    let after = format!(
        "pub const TREE: &str = \"vlie/tree\";\npub const CUSTOM_REQUESTS: [&str; 1] = [TREE];\npub const COMMAND_NAMES: [&str; 1] = [\"vlie.sync\"];\n{protocol}"
    );
    let registry = "static COMMANDS: &[Command] = &[\n    Command {\n        name: \"vlie.sync\",\n        run: sync,\n    },\n];";
    let request = "impl Request for TreeRequest { const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom(\"vlie/tree\"); }";
    let old_request = format!("{LEGACY_LSP}request.rs");
    let new_request = format!("{LSP_RUNTIME}request.rs");
    let mut old = Sources::from([
        (LEGACY_PROTOCOL.to_owned(), before),
        (format!("{LEGACY_LSP}commands.rs"), registry.to_owned()),
        (old_request, request.to_owned()),
    ]);
    let mut current = Sources::from([
        (PROTOCOL.to_owned(), after),
        (format!("{LSP}commands.rs"), registry.to_owned()),
        (new_request.clone(), request.to_owned()),
    ]);
    check(&old, &current).unwrap();
    let mismatched = replaced(&current, PROTOCOL, "vlie.sync", "vlie.other");
    assert!(rejection(&old, &mismatched).contains("advertised command names"));
    let explain = "pub const EXPLAIN_KIND: &str = \"vlie.explain\";\n";
    let options = "pub fn options() { send(\"argument\"); }\n";
    let explanation = "fn explanation() {}\n";
    let actions_tail = "fn wanted() {}\npub const APPLY_ACTION: &str = \"vlie.apply\";\nstruct ActionEdit;\nDelivery::Command => {}\nDelivery::Eager => {}";
    old.insert(
        "crates/vlie-lsp/src/actions.rs".to_owned(),
        format!("{explain}{explanation}{options}{actions_tail}"),
    );
    current.insert(
        "crates/app/vlie-lsp-protocol/src/registration_features.rs".to_owned(),
        format!(
            "{explain}{}",
            options.replace("fn options", "fn actions_options")
        ),
    );
    // The remaining ranges of actions.rs still exist at their old owner.
    current.insert(
        format!("{LSP}actions.rs"),
        format!("{explanation}{actions_tail}"),
    );
    check(&old, &current).unwrap();
    let changed = replaced(
        &current,
        "crates/app/vlie-lsp-protocol/src/registration_features.rs",
        "\"argument\"",
        "\"other\"",
    );
    assert!(rejection(&old, &changed).contains("Raise EDITOR_PROTOCOL"));
    let fix = "#[derive(serde::Serialize, serde::Deserialize)]\npub enum CodeActionData { ExtractLocal { expression_hash: vlie_common::ContentHash } }\nimpl CodeActionData {}\n\npub trait CodeActionProvider: Sync {\n    #[cfg(test)]\n    fn type_name(&self) -> &'static str { \"name\" }\n    fn kind(&self) -> CodeActionKind { CodeActionKind::QuickFix }\n    fn codes(&self) {}\n}\n";
    old.insert(
        "crates/vlie-service/src/fixes.rs".to_owned(),
        fix.to_owned(),
    );
    current.insert(
        "crates/ide/vlie-ide-edit/src/code_action_api.rs".to_owned(),
        fix.replace("serde::", "")
            .replace("vlie_common::", "vlie_core::")
            .replace(
                "#[cfg(test)]",
                "#[cfg(any(test, feature = \"test-utils\"))]",
            ),
    );
    // The registry has its own file after the split; the synthetic old
    // source contains none of those ranges.
    current.insert(
        "crates/ide/vlie-ide-code-actions/src/code_actions.rs".to_owned(),
        String::new(),
    );
    check(&old, &current).unwrap();
    let changed = replaced(
        &current,
        "crates/ide/vlie-ide-edit/src/code_action_api.rs",
        "expression_hash: vlie_core::ContentHash",
        "expression_hash: String",
    );
    assert!(rejection(&old, &changed).contains("Raise EDITOR_PROTOCOL"));
    let refactor = "use crate::diagnostics::Shown;\nfn declared() { let shown = Shown::of(state, &uri); }\nimpl Request for Refactor { const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom(\"vlie/input\"); }\n";
    old.insert(
        format!("{LEGACY_LSP}refactor_options.rs"),
        refactor.to_owned(),
    );
    current.insert(
        format!("{LSP}refactor_options.rs"),
        refactor
            .replace("use crate::diagnostics::Shown;\n", "")
            .replace("Shown::of(", "crate::server::shown_of("),
    );
    check(&old, &current).unwrap();
    current.insert(new_request, request.replace("vlie/tree", "vlie/other"));
    // A changed wire contract still requires a bump when the owner moved.
    let failure = rejection(&old, &current);
    assert!(failure.contains("Raise EDITOR_PROTOCOL"), "{failure}");
    current.insert(PROTOCOL.to_owned(), with_version(&current[PROTOCOL], 12));
    assert!(rejection(&old, &current).contains("version decreased"));
    current.insert(PROTOCOL.to_owned(), with_version(&current[PROTOCOL], 14));
    check(&old, &current).unwrap();
}

#[test]
fn standard_lsp_change_does_not_require_a_bump() {
    let base = live();
    let mut changed = replaced(
        &base,
        &format!("{LSP_RUNTIME}server.rs"),
        "position_encoding: Some(self.encoding.kind())",
        "position_encoding: None",
    );
    changed.insert(
        format!("{LSP}hover.rs"),
        "fn standard_lsp_handler() {}".to_owned(),
    );
    check(&base, &changed).unwrap();
}

#[test]
fn lens_target_iteration_does_not_require_a_bump() {
    // A shared target memo changes how locations are obtained, while the
    // command and its serialized locations are the same.
    let base = live();
    let shared = "lens_targets_shared(db, symbol, kind)\n        .iter()\n        .filter_map(|&(file, range)|";
    let owned =
        "lens_targets(db, symbol, kind)\n        .into_iter()\n        .filter_map(|(file, range)|";
    let changed = replaced(&base, &format!("{LSP}lenses.rs"), shared, owned);
    check(&changed, &base).unwrap();
}

#[test]
fn completion_candidate_iteration_does_not_require_a_bump() {
    let base = live();
    let changed = replaced(
        &base,
        &format!("{LSP}completion/list.rs"),
        "found.items.into_iter().enumerate()",
        "found.items.iter().cloned().enumerate()",
    );
    check(&base, &changed).unwrap();
}

#[test]
fn documentation_change_does_not_require_a_bump() {
    let base = live();
    let settings = format!("{LSP_PROTO}settings.rs");
    let changed = replaced(
        &base,
        &settings,
        "/// How a build-file change reaches the project model.",
        "/// The project's sync policy.",
    );
    check(&base, &changed).unwrap();
}

#[test]
fn a_method_after_a_test_only_item_requires_a_bump() {
    let base = live();
    for item in [
        "mod tests;",
        "use crate::testing::Probe;",
        "use crate::testing::{Probe, run};",
        "enum Probe { Early }",
        "impl Probe {\n    fn new() -> Self {\n        Self\n    }\n}",
        "#[expect(clippy::unwrap_used)]\npub(crate) fn probe() {\n    run();\n}",
    ] {
        let mut changed = base.clone();
        changed.insert(
            format!("{LSP}late.rs"),
            format!(
                "mod early;\n#[cfg(test)]\n{item}\n\nfn live() {{\n    \
                 LspRequestMethod::Custom(\"vlie/late\");\n}}\n"
            ),
        );
        let error = check(&base, &changed).err().map(|error| error.to_string());
        assert!(
            error.is_some_and(|error| error.contains("late.rs")),
            "{item}"
        );
    }
    let mut tested = base.clone();
    tested.insert(
        format!("{LSP}late.rs"),
        "fn live() {}\n\n#[cfg(test)]\nmod tests {\n    const TEXT: &str = \"\n}\n\";\n    \
         LspRequestMethod::Custom(\"test/late\");\n}\n"
            .to_owned(),
    );
    check(&base, &tested).unwrap();
    for attribute in [
        "#[cfg(any(test, feature = \"test-utils\"))]",
        "#[cfg(feature = \"test-utils\")]",
    ] {
        let path = format!("{LSP_RUNTIME}test_gate.rs");
        let mut tested = base.clone();
        let test_item = format!(
            "{attribute}\n#[expect(clippy::unwrap_used)]\npub mod tests {{\n    LspRequestMethod::Custom(\"test/gate\");\n}}\n"
        );
        tested.insert(path.clone(), test_item.clone());
        check(&base, &tested).unwrap();
        tested.insert(
            path,
            format!("{test_item}fn live() {{ LspRequestMethod::Custom(\"vlie/live\"); }}\n"),
        );
        assert!(rejection(&base, &tested).contains("test_gate.rs"));
    }
}

#[test]
fn a_tree_without_the_sources_is_an_error_not_an_empty_surface() {
    assert!(
        check(&Sources::new(), &Sources::new())
            .unwrap_err()
            .to_string()
            .contains("Missing")
    );
    assert!(
        check(
            &Sources::new(),
            &Sources::from([(
                PROTOCOL.to_owned(),
                "pub const EDITOR_PROTOCOL: u32 = 1;".to_owned()
            )])
        )
        .is_ok()
    );
}

#[test]
fn git_tree_and_blob_batch_validate_the_complete_source_inventory() {
    use editor_protocol::source_snapshots_with;
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    let root = Path::new("repo");
    let mut fs = MemoryFileSystem::default();
    for directory in [LSP, LSP_PROTO, LSP_RUNTIME] {
        fs.put_directory(root.join(directory));
    }
    fs.put_file(root.join(PROTOCOL), "current\r\n");
    let listing = b"100644 blob a1\tcrates/app/vlie-lsp-protocol/src/protocol.rs\0\
                    100644 blob b2\tcrates/app/vlie-lsp/src/next.rs\0\
                    100644 blob c3\tcrates/app/vlie-lsp/src/readme.md\0";
    let (files, current) = source_snapshots_with(
        root,
        "base",
        &fs,
        |args| {
            assert_eq!(&args[..4], ["ls-tree", "-r", "-z", "base"]);
            assert!(args.contains(&LSP_PROTO));
            Ok(listing.to_vec())
        },
        |requests| {
            assert_eq!(requests, b"a1\nb2\n");
            Ok(b"a1 blob 3\na\r\n\nb2 blob 1\nb\n".to_vec())
        },
    )
    .unwrap();
    assert_eq!(current[PROTOCOL], "current\n");
    assert_eq!(files[PROTOCOL], "a\n");
    assert_eq!(files[&format!("{LSP}next.rs")], "b");
    for (response, message) in [
        (b"".as_slice(), "missing Git blob header"),
        (b"wrong blob 1\na\n", "wrong blob"),
        (b"a1 tree 1\na\n", "is not a blob"),
        (b"a1 blob x\na\n", "invalid Git blob size"),
        (b"a1 blob 99\na\n", "truncated Git blob"),
        (b"a1 blob 1\nab", "unterminated Git blob"),
        (b"a1 blob 1\n\xff\n", "non-UTF-8 Git source"),
        (b"a1 blob 1\na\nextra", "unexpected extra"),
    ] {
        let one = b"100644 blob a1\tcrates/app/vlie-lsp-protocol/src/protocol.rs\0";
        let error = source_snapshots_with(
            root,
            "base",
            &fs,
            |_| Ok(one.to_vec()),
            |_| Ok(response.to_vec()),
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains(message), "{error:#}");
    }
    for malformed in [
        b"missing tab".as_slice(),
        b"100644 tree a1\tfile.rs\0",
        b"100644 blob\tfile.rs\0",
        b"100644 blob aa\t\xff.rs\0",
    ] {
        assert!(
            source_snapshots_with(
                root,
                "base",
                &fs,
                |_| Ok(malformed.to_vec()),
                |_| unreachable!()
            )
            .is_err()
        );
    }
}
