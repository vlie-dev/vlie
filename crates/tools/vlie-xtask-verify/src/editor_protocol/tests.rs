// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exercises the guard against changes to the live surface.

use super::ranges::{LSP, RANGES, SERVICE};
use super::{Sources, VERSION, check, files_now, production, range, version};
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
    let protocol = format!("{LSP}protocol.rs");
    let cases = [
        (
            "vlie-lsp/src/debug.rs",
            r#""vlie/syntaxTree""#,
            r#""vlie/tree""#,
        ),
        (
            "vlie-lsp/src/commands.rs",
            r#""vlie.sync""#,
            r#""vlie.refresh""#,
        ),
        (
            "vlie-lsp/src/workspace/settings.rs",
            r#"key: "telemetry""#,
            r#"key: "metrics""#,
        ),
        (
            "vlie-lsp/src/text_search.rs",
            "pub pattern: String",
            "pub pattern: Vec<String>",
        ),
        ("vlie-lsp/src/sync.rs", "    Incomplete,", "    Partial,"),
        (
            "vlie-lsp/src/protocol/initialization.rs",
            r#"key: "jobs""#,
            r#"key: "threads""#,
        ),
        (
            "vlie-service/src/fixes.rs",
            r#"ActionKind::QuickFix => "quickfix""#,
            r#"ActionKind::QuickFix => "quickFix""#,
        ),
        (
            "vlie-lsp/src/actions.rs",
            r#""arguments": [kind.as_str()]"#,
            r#""arguments": ["other"]"#,
        ),
        (
            "vlie-lsp/src/completion/list.rs",
            "command: crate::recency::ACCEPTED.to_owned()",
            r#"command: "vlie.completion.other".to_owned()"#,
        ),
        (
            "vlie-lsp/src/completion/list.rs",
            "arguments: Some(vec![serde_json::to_value(symbol).ok()?])",
            "arguments: Some(vec![])",
        ),
        (
            "vlie-lsp/src/completion/list.rs",
            "command: accepted,",
            "command: None,",
        ),
        (
            "vlie-lsp/src/lenses.rs",
            r#""vlie.showReferences""#,
            r#""vlie.showUsages""#,
        ),
        (
            "vlie-lsp/src/lenses.rs",
            "arguments: Some(vec![json!(uri), json!(lens.range.start), json!(locations)])",
            "arguments: Some(vec![json!(uri), json!(locations)])",
        ),
        (
            "vlie-lsp/src/lenses.rs",
            "Ok(location) => Some(location)",
            "Ok(location) => None",
        ),
        (
            "vlie-lsp/src/lenses.rs",
            "let locations: Vec<Location>",
            "let locations: Vec<String>",
        ),
        (
            "vlie-service/src/add_override.rs",
            "ActionKind::Rewrite",
            "ActionKind::QuickFix",
        ),
        (
            "vlie-lsp/src/server.rs",
            "self.client_trust = options.trust",
            "self.client_trust = vlie_project::TrustPolicy::UserList",
        ),
        (
            "vlie-lsp/src/resolve.rs",
            "found.version == VERSION",
            "found.version <= VERSION",
        ),
        (
            "vlie-lsp/src/resolve.rs",
            "serde_json::to_value(self).ok()",
            "Some(Value::Null)",
        ),
        ("vlie-lsp/src/uri.rs", r#""vlie-lib";"#, r#""vlie-source";"#),
        (
            "vlie-service/src/fixes/registry.rs",
            "kinds.push(provider.kind())",
            "kinds.push(ActionKind::QuickFix)",
        ),
        (
            "vlie-service/src/symbol.rs",
            "pub key: SmolStr",
            "pub key: u64",
        ),
    ];
    for (path, old, new) in cases {
        let path = format!("crates/{path}");
        let mut changed = replaced(&base, &path, old, new);
        let error = rejection(&base, &changed);
        assert!(error.contains("Raise EDITOR_PROTOCOL"), "{path}: {error}");
        let next = version(&changed[&protocol]).unwrap() + 1;
        let bumped = with_version(&changed[&protocol], next);
        changed.insert(protocol.clone(), bumped);
        check(&base, &changed).unwrap();
    }
}

#[test]
fn every_range_marker_exists() {
    // A missing marker silently widens or empties its range. A range that
    // ends at the test module may run to the end of the file.
    let base = live();
    for (path, ranges) in RANGES {
        let source = production(&base[*path]);
        for (start, end) in *ranges {
            let (_, after) = source
                .split_once(start)
                .unwrap_or_else(|| panic!("{path}: no {start:?}"));
            if *end != "#[cfg(test)]" {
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
    let protocol = format!("{LSP}protocol.rs");
    changed.insert(protocol.clone(), with_version(&base[&protocol], 0));
    assert!(rejection(&base, &changed).contains("Missing positive editor protocol version"));
}

#[test]
fn standard_lsp_change_does_not_require_a_bump() {
    let base = live();
    let mut changed = replaced(
        &base,
        &format!("{LSP}server.rs"),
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
    let settings = format!("{LSP}workspace/settings.rs");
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
    for (path, _) in RANGES {
        assert!(base.contains_key(*path), "{path}");
    }
    assert!(base.keys().any(|path| path.starts_with(SERVICE)));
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
