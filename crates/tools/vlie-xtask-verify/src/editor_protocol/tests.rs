// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exercises the guard against changes to the live surface.

use super::ranges::{LEGACY_LSP, LEGACY_PROTOCOL, LSP, LSP_PROTO, LSP_RUNTIME, PROTOCOL, RANGES};
use super::{
    Sources, Surface, VERSION, check, command_catalog, files_now, production, range, surface,
    version,
};
use vlie_xtask_core::workspace::workspace_root;

fn live() -> Sources {
    files_now(&workspace_root().unwrap()).unwrap()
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
    VERSION
        .replace(
            source,
            format!("pub const EDITOR_PROTOCOL: u32 = {version};"),
        )
        .into_owned()
}

#[test]
fn wire_changes_require_a_bump() {
    let base = live();
    let protocol = PROTOCOL;
    let cases = [
        (
            "app/vlie-lsp/src/debug.rs",
            r#""vlie/syntaxTree""#,
            r#""vlie/tree""#,
        ),
        (
            "app/vlie-lsp-protocol/src/protocol.rs",
            r#""vlie/syntaxTree""#,
            r#""vlie/tree""#,
        ),
        (
            "app/vlie-lsp/src/commands.rs",
            r#""vlie.sync""#,
            r#""vlie.refresh""#,
        ),
        (
            "app/vlie-lsp-protocol/src/settings.rs",
            r#"key: "telemetry""#,
            r#"key: "metrics""#,
        ),
        (
            "app/vlie-lsp/src/text_search.rs",
            "pub pattern: String",
            "pub pattern: Vec<String>",
        ),
        (
            "app/vlie-lsp-session/src/sync.rs",
            "    Incomplete,",
            "    Partial,",
        ),
        (
            "app/vlie-lsp-protocol/src/protocol/initialization.rs",
            r#"key: "jobs""#,
            r#"key: "threads""#,
        ),
        (
            "ide/vlie-ide-edit/src/fix_api.rs",
            r#"ActionKind::QuickFix => "quickfix""#,
            r#"ActionKind::QuickFix => "quickFix""#,
        ),
        (
            "app/vlie-lsp-protocol/src/registration_features.rs",
            r#""arguments": [kind.as_str()]"#,
            r#""arguments": ["other"]"#,
        ),
        (
            "app/vlie-lsp/src/completion/list.rs",
            "command: crate::recency::ACCEPTED.to_owned()",
            r#"command: "vlie.completion.other".to_owned()"#,
        ),
        (
            "app/vlie-lsp/src/completion/list.rs",
            "arguments: Some(vec![serde_json::to_value(symbol).ok()?])",
            "arguments: Some(vec![])",
        ),
        (
            "app/vlie-lsp/src/completion/list.rs",
            "command: accepted,",
            "command: None,",
        ),
        (
            "app/vlie-lsp/src/lenses.rs",
            r#""vlie.showReferences""#,
            r#""vlie.showUsages""#,
        ),
        (
            "app/vlie-lsp/src/lenses.rs",
            "arguments: Some(vec![json!(uri), json!(lens.range.start), json!(locations)])",
            "arguments: Some(vec![json!(uri), json!(locations)])",
        ),
        (
            "app/vlie-lsp/src/lenses.rs",
            "Ok(location) => Some(location)",
            "Ok(location) => None",
        ),
        (
            "app/vlie-lsp/src/lenses.rs",
            "let locations: Vec<Location>",
            "let locations: Vec<String>",
        ),
        (
            "ide/vlie-ide-edit/src/add_override.rs",
            "ActionKind::Rewrite",
            "ActionKind::QuickFix",
        ),
        (
            "app/vlie-lsp-session/src/server.rs",
            "self.client_trust = options.trust",
            "self.client_trust = vlie_sync_dispatch::TrustPolicy::UserList",
        ),
        (
            "app/vlie-lsp-protocol/src/resolve.rs",
            "found.version == VERSION",
            "found.version <= VERSION",
        ),
        (
            "app/vlie-lsp-protocol/src/resolve.rs",
            "serde_json::to_value(self).ok()",
            "Some(Value::Null)",
        ),
        (
            "app/vlie-lsp-protocol/src/uri.rs",
            r#""vlie-lib";"#,
            r#""vlie-source";"#,
        ),
        (
            "ide/vlie-ide-extract-local/src/fixes/registry.rs",
            "kinds.push(provider.kind())",
            "kinds.push(ActionKind::QuickFix)",
        ),
        (
            "ide/vlie-ide-symbol-queries/src/symbol.rs",
            "pub key: SmolStr",
            "pub key: u64",
        ),
    ];
    for (path, old, new) in cases {
        let path = format!("crates/{path}");
        let mut changed = replaced(&base, &path, old, new);
        let error = rejection(&base, &changed);
        assert!(error.contains("Raise EDITOR_PROTOCOL"), "{path}: {error}");
        let next = version(&changed[protocol]).unwrap() + 1;
        let bumped = with_version(&changed[protocol], next);
        changed.insert(protocol.to_owned(), bumped);
        check(&base, &changed).unwrap();
    }
}

#[test]
fn every_range_marker_exists() {
    // A missing marker silently widens or empties its range. A range that
    // ends at the test module may run to the end of the file.
    let base = live();
    for owner in RANGES {
        let path = owner.path;
        let source = production(&base[path]);
        for markers in owner.ranges {
            let (start, end) = markers.current;
            let (_, after) = source
                .split_once(start)
                .unwrap_or_else(|| panic!("{path}: no {start:?}"));
            if end != "#[cfg(test)]" {
                assert!(after.contains(end), "{path}: no {end:?} after {start:?}");
            }
        }
    }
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
    let fix = "#[derive(serde::Serialize, serde::Deserialize)]\npub enum FixData { ExtractLocal { expression_hash: vlie_common::ContentHash } }\nimpl FixData {}\n\npub trait FixProvider: Sync {\n    #[cfg(test)]\n    fn type_name(&self) -> &'static str { \"name\" }\n    fn kind(&self) -> ActionKind { ActionKind::QuickFix }\n    fn codes(&self) {}\n}\n";
    old.insert(
        "crates/vlie-service/src/fixes.rs".to_owned(),
        fix.to_owned(),
    );
    current.insert(
        "crates/ide/vlie-ide-edit/src/fix_api.rs".to_owned(),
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
        "crates/ide/vlie-ide-quick-fixes/src/fixes.rs".to_owned(),
        String::new(),
    );
    check(&old, &current).unwrap();
    let changed = replaced(
        &current,
        "crates/ide/vlie-ide-edit/src/fix_api.rs",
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
fn listed_service_files_exist() {
    let base = live();
    for owner in RANGES {
        assert!(base.contains_key(owner.path), "{}", owner.path);
    }
    assert!(base.keys().any(|path| path.starts_with("crates/ide/")));
    assert!(command_catalog(&base, false).is_some_and(|names| !names.is_empty()));
    let surface = surface(&base, false);
    assert!(!surface.contains_key("custom method file guard.rs"));
    let Surface::Methods(methods) = &surface["custom method declarations"] else {
        panic!("the guard must collect the actual custom methods");
    };
    let names: std::collections::BTreeSet<_> =
        methods.iter().map(|(_, method)| method.as_str()).collect();
    assert_eq!(
        names,
        [
            "\"vlie/inputRequest\"",
            "\"vlie/itemTree\"",
            "\"vlie/metrics\"",
            "\"vlie/syncStatus\"",
            "\"vlie/syntaxTree\"",
            "\"vlie/textSearch\""
        ]
        .into_iter()
        .collect()
    );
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
fn a_declaration_that_opens_its_file_is_compared_whole() {
    let found = range(
        "pub struct Late {\n    id: u32,\n}\n",
        "pub struct Late",
        "\n}",
    );
    assert_eq!(found.as_deref(), Some("pubstructLate{id:u32,"));
}

#[test]
fn a_tree_without_the_sources_is_an_error_not_an_empty_surface() {
    let empty = tempfile::tempdir().unwrap();
    assert!(files_now(empty.path()).is_err());
}

/// A brace in a literal or a comment opens no block, so the code after a test
/// item stays.
#[test]
fn a_brace_in_a_literal_or_comment_hides_no_production_code() {
    for item in [
        "const OPEN: &str = \"{\";",
        "const OPEN: char = '{';",
        "const OPEN: u8 = b'{';",
        "const OPEN: &str = r#\"a \"{\" b\"#;",
        "const OPEN: &str = \"\\\"{\";",
        "const OPEN: u8 = 1; // {",
        "const OPEN: u8 = /* { */ 1;",
        "fn open<'a>(text: &'a str) -> bool {\n    text == \"{\"\n}",
        "/// Opens a `{`.\nfn open() {}",
    ] {
        let kept = production(&format!(
            "fn before() {{}}\n#[cfg(test)]\n{item}\n\nfn after() {{}}\n"
        ));
        assert_eq!(kept, "fn before() {}\n\nfn after() {}\n", "{item}");
    }
    let text = "const TEXT: &str = r\"\n#[cfg(test)]\n\";\nfn after() {}\n";
    assert_eq!(production(text), text);
}
