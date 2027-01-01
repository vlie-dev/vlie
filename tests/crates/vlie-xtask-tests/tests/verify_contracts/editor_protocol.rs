// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exercises the guard against changes to the live surface.

use vlie_xtask_verify::editor_protocol::ranges::{PROTOCOL, RANGES};
use vlie_xtask_verify::editor_protocol::{
    Sources, Surface, check, command_catalog, files_now, production, range, surface,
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
    let previous = vlie_xtask_verify::editor_protocol::version(source).expect("the current version");
    source.replacen(
        &format!("pub const EDITOR_PROTOCOL: u32 = {previous};"),
        &format!("pub const EDITOR_PROTOCOL: u32 = {version};"),
        1,
    )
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
            "ide/vlie-ide-edit/src/code_action_api.rs",
            r#"CodeActionKind::QuickFix => "quickfix""#,
            r#"CodeActionKind::QuickFix => "quickFix""#,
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
            "CodeActionKind::Rewrite",
            "CodeActionKind::QuickFix",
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
            "ide/vlie-ide-code-actions/src/code_actions/registry.rs",
            "kinds.push(provider.kind())",
            "kinds.push(CodeActionKind::QuickFix)",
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
fn a_declaration_that_opens_its_file_is_compared_whole() {
    let found = range(
        "pub struct Late {\n    id: u32,\n}\n",
        "pub struct Late",
        "\n}",
    );
    assert_eq!(found.as_deref(), Some("pubstructLate{id:u32,"));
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
