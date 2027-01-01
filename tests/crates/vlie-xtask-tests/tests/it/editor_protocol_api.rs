// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public editor protocol checks against scratch Git source snapshots.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::Parser;
use vlie_xtask_verify::editor_protocol::{self, CheckEditorProtocolArgs};

const LSP: &str = "crates/app/vlie-lsp/src/";
const LSP_PROTO: &str = "crates/app/vlie-lsp-protocol/src/";
const LSP_RUNTIME: &str = "crates/app/vlie-lsp-session/src/";
const LEGACY_LSP: &str = "crates/vlie-lsp/src/";
const PROTOCOL: &str = "crates/app/vlie-lsp-protocol/src/protocol.rs";
const LEGACY_PROTOCOL: &str = "crates/vlie-lsp/src/protocol.rs";
const CHILD: &str = "VLIE_WIRE_CHECK_CHILD";
const RESULT: &str = "VLIE_WIRE_CHECK_RESULT=";

type Sources = BTreeMap<String, String>;

fn public_child() -> bool {
    if std::env::var_os(CHILD).is_none() {
        return false;
    }
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: CheckEditorProtocolArgs,
    }
    let args = Cli::parse_from(["wire", "--base", "HEAD"]);
    let result = editor_protocol::run(&args.args);
    if let Err(error) = &result {
        writeln!(std::io::stderr(), "{error:#}").unwrap();
    }
    writeln!(
        std::io::stdout(),
        "{RESULT}{}",
        result.is_ok_and(|code| code == ExitCode::SUCCESS)
    )
    .unwrap();
    true
}

fn checkout() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap()
}

fn live() -> Sources {
    let root = checkout();
    let mut files = Sources::new();
    // These are the current source owners of the wire contracts. The public
    // check independently selects the actual contract ranges from the fixture.
    let mut folders: Vec<_> = [LSP, LSP_PROTO, LSP_RUNTIME]
        .into_iter()
        .map(|path| root.join(path))
        .collect();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let name = path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                files.insert(
                    name,
                    vlie_xtask_core::universal_newlines(&fs::read_to_string(path).unwrap()),
                );
            }
        }
    }
    for path in [
        "crates/ide/vlie-ide-symbol-queries/src/symbol.rs",
        "crates/ide/vlie-ide-edit/src/code_action_api.rs",
        "crates/ide/vlie-ide-code-actions/src/code_actions.rs",
        "crates/ide/vlie-ide-code-actions/src/code_actions/registry.rs",
        "crates/ide/vlie-ide-edit/src/add_override.rs",
        "crates/ide/vlie-ide-decorations/src/lenses.rs",
    ] {
        files.insert(
            path.to_owned(),
            vlie_xtask_core::universal_newlines(&fs::read_to_string(root.join(path)).unwrap()),
        );
    }
    files
}

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=.no-hooks",
        ])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn base_repository(base: &Sources) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "Cargo.toml", "[workspace]\n");
    for (name, source) in base {
        write(root, name, source);
    }
    git(root, &["init", "-q"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "wire fixture"]);
    dir
}

fn public_check(root: &Path) -> anyhow::Result<()> {
    let test = std::thread::current();
    let name = test.name().unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .current_dir(root)
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let success = stdout
        .lines()
        .find_map(|line| line.strip_prefix(RESULT))
        .unwrap();
    if success == "true" {
        Ok(())
    } else {
        anyhow::bail!("{}", String::from_utf8(output.stderr).unwrap())
    }
}

fn check(base: &Sources, current: &Sources) -> anyhow::Result<()> {
    let dir = base_repository(base);
    let root = dir.path();
    for path in base.keys().filter(|path| !current.contains_key(*path)) {
        fs::remove_file(root.join(path)).unwrap();
    }
    for (path, source) in current
        .iter()
        .filter(|(path, source)| base.get(*path) != Some(*source))
    {
        write(root, path, source);
    }
    for folder in [LSP, LSP_PROTO, LSP_RUNTIME] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    public_check(root)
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
    let base = live();
    let mut changed = base.clone();
    let protocol = PROTOCOL;
    changed.insert(protocol.to_owned(), with_version(&base[protocol], 0));
    assert!(rejection(&base, &changed).contains("Missing positive editor protocol version"));
}

#[test]
fn protocol_version_and_wire_ranges_survive_a_crate_move() {
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
    let empty = base_repository(&Sources::new());
    assert!(public_check(empty.path()).is_err());
}
