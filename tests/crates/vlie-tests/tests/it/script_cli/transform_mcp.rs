// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Transforms invoked through `vlie_eval` under `mode`, on the MCP server.

use vlie_testsuite::McpClient;

use super::*;

const JAVA: &str =
    include_str!("../../../../../fixtures/transforms/replace-deprecated-call/p/Clock.java");
const KOTLIN: &str =
    include_str!("../../../../../fixtures/transforms/replace-deprecated-call/p/Use.kt");

fn clock() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "p/Clock.java", JAVA);
    write(root.path(), "p/Use.kt", KOTLIN);
    write(
        root.path(),
        ".vlie/project.json",
        &serde_json::json!({"version": 2, "model_features": vlie_sync_dispatch::MODEL_FEATURES, "build_files": {},"modules":[{"id":":app","path":".","source_roots":[{"path":"p","kind":"source","language":"java"}],"dependencies":[]}]}).to_string(),
    );
    root
}

fn invoke(mode: &str, replacement: &str) -> Value {
    json!({
        "name": "replace-deprecated-call",
        "args": {"target": "p.Clock#oldNow", "replacement": replacement},
        "mode": mode,
        "allow_dirty": true,
        "no_sync": true
    })
}

fn sources(root: &Path) -> (String, String) {
    let read = |path| fs::read_to_string(root.join(path)).unwrap();
    (read("p/Clock.java"), read("p/Use.kt"))
}

fn replaced() -> (String, String) {
    (
        JAVA.replace("return Clock.oldNow();", "return Clock.now();"),
        KOTLIN.replace("Clock.oldNow()", "Clock.now()"),
    )
}

fn untouched() -> (String, String) {
    (JAVA.to_owned(), KOTLIN.to_owned())
}

/// The bundled transform through `vlie run` with `flags`.
fn cli(platform: &Path, config: &Path, root: &Path, flags: &[&str]) -> Output {
    vlie_on(platform, config)
        .current_dir(root)
        .args(["run", "replace-deprecated-call", "--no-sync"])
        .args(["--arg", "target=p.Clock#oldNow", "--arg", "replacement=now"])
        .args(flags)
        .output()
        .unwrap()
}

/// REQ-6221, REQ-0644, REQ-0667: `read_only`, the default, refuses a
/// transform, one with nothing to edit too, and `dry_run` returns the bytes
/// `vlie run` previews. Neither writes.
#[test]
fn mcp_refuses_a_transform_read_only_and_previews_it_as_run_does() {
    let config = tempfile::tempdir().unwrap();
    let platform = tempfile::tempdir().unwrap();
    let root = clock();
    let mut mcp = McpClient::start(vlie_on(platform.path(), config.path()), root.path());

    let mut default = invoke("read_only", "now");
    default.as_object_mut().unwrap().remove("mode");
    let empty = json!({"script":"ctx.edits", "no_sync":true});
    for arguments in [default, invoke("read_only", "now"), empty] {
        let refused = mcp.eval(&arguments);
        assert_eq!(refused["isError"], true, "{refused}");
        assert!(
            refused["structuredContent"]["tx"]["error"]
                .as_str()
                .unwrap()
                .contains("transaction calls are forbidden in read_only mode"),
            "{refused}"
        );
    }

    let preview = mcp.eval(&invoke("dry_run", "now"));
    assert_eq!(preview["isError"], false, "{preview}");
    let tx = &preview["structuredContent"]["tx"];
    assert_eq!(tx["status"], "dry_run", "{preview}");
    assert_eq!(tx["files_changed"], 2, "{preview}");
    let run = cli(platform.path(), config.path(), root.path(), &[]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(tx["diff"].as_str().unwrap().as_bytes(), run.stdout);
    assert_eq!(sources(root.path()), untouched());
    mcp.finish();
}

/// REQ-6221, REQ-0667, REQ-0668: `commit` needs a trusted workspace, passes
/// the semantic gate, and writes the files `vlie run --apply` writes.
#[test]
fn mcp_commits_a_transform_as_run_applies_it() {
    let config = tempfile::tempdir().unwrap();
    let platform = tempfile::tempdir().unwrap();
    let root = clock();
    let start = || McpClient::start(vlie_on(platform.path(), config.path()), root.path());

    let mut mcp = start();
    mcp.send(
        Some(1),
        "tools/call",
        json!({"name":"vlie_eval","arguments":invoke("commit", "now")}),
    );
    let refused = mcp.receive();
    assert_eq!(refused["error"]["code"], -32010, "{refused}");
    mcp.finish();
    assert_eq!(sources(root.path()), untouched());
    let trusted = run(config.path(), root.path(), &["trust", "--grant"]);
    assert!(trusted.status.success(), "{}", stderr(&trusted));

    let mut mcp = start();
    // `verify` chooses the syntax check and never turns the gate off.
    for verify in ["none", "parse_ok"] {
        let with = |mode, replacement| {
            let mut arguments = invoke(mode, replacement);
            arguments["verify"] = json!(verify);
            arguments
        };
        let preview = mcp.eval(&with("dry_run", "now"));
        let tx = &preview["structuredContent"]["tx"];
        assert_eq!(tx["status"], "dry_run", "{verify}: {preview}");
        for mode in ["dry_run", "commit"] {
            let gated = mcp.eval(&with(mode, "missing"));
            assert_eq!(gated["isError"], true, "{verify} {mode}: {gated}");
            let tx = &gated["structuredContent"]["tx"];
            assert_eq!(tx["status"], "refused", "{verify} {mode}: {gated}");
            assert!(
                tx["error"]
                    .as_str()
                    .unwrap()
                    .contains("error-level diagnostics"),
                "{verify} {mode}: {gated}"
            );
            assert_eq!(sources(root.path()), untouched());
        }
    }
    let committed = mcp.eval(&invoke("commit", "now"));
    let tx = &committed["structuredContent"]["tx"];
    assert_eq!(tx["status"], "committed", "{committed}");
    assert_eq!(tx["files_changed"], 2, "{committed}");
    mcp.finish();
    assert_eq!(sources(root.path()), replaced());

    let applied = clock();
    let output = cli(
        platform.path(),
        config.path(),
        applied.path(),
        &["--apply", "--allow-dirty"],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(sources(applied.path()), sources(root.path()));
}

/// REQ-6221: what a transform returns doesn't change what `mode` means. It
/// runs in no `read_only` call, and the other modes require its edit set.
#[test]
fn mcp_holds_a_named_transform_to_its_declaration_whatever_it_returns() {
    let config = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "A.java", "class A {}\n");
    project_extension(root.path(), "transform", "returns", RETURNS);
    project_extension(
        root.path(),
        "script",
        "leaks",
        "def main(ctx, args):\n    return ctx.edits\n",
    );
    let trusted = run(config.path(), root.path(), &["trust", "--grant"]);
    assert!(trusted.status.success(), "{}", stderr(&trusted));
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let mut refused = |name: &str, args: Value, mode: &str, expected: &str| {
        let answer = mcp.eval(&json!({
            "name":name, "args":args, "mode":mode, "allow_dirty":true, "no_sync":true
        }));
        assert_eq!(answer["isError"], true, "{name} {mode}: {answer}");
        let tx = &answer["structuredContent"]["tx"];
        assert_eq!(tx["status"], "refused", "{name} {mode}: {answer}");
        assert!(
            tx["error"].as_str().unwrap().contains(expected),
            "{name} {mode}: {answer}"
        );
    };
    for stage in [false, true] {
        let args = || json!({"stage": stage});
        refused(
            "returns",
            args(),
            "read_only",
            "forbidden in read_only mode",
        );
        for mode in ["dry_run", "commit"] {
            refused("returns", args(), mode, "returned no edit set");
        }
    }
    for mode in ["dry_run", "commit"] {
        refused("leaks", json!({}), mode, "only a packaged transform");
    }
    assert_eq!(
        fs::read_to_string(root.path().join("A.java")).unwrap(),
        "class A {}\n"
    );
    mcp.finish();
}

const RETURNS: &str = "def main(ctx, args):
    if args.stage:
        ctx.edits.rename(ctx.find('A').items[0], 'B')
    return 1
";

/// Writes a project extension whose one script of `kind` is `name`. A
/// transform declares the argument `stage`.
fn project_extension(root: &Path, kind: &str, name: &str, entry: &str) {
    let transform = if kind == "transform" {
        "applies_to = [\"**\"]\n\n[transform.args.stage]\ntype = \"bool\"\n\
         description = \"Whether to stage an edit.\"\n"
    } else {
        ""
    };
    write(
        root,
        &format!(".vlie/extensions/{name}/vlie-extension.toml"),
        &format!(
            "[extension]\nid = \"{name}\"\nversion = \"0.1.0\"\napi = \">=2.0, <3.0\"\n\
             script_api = \">=0.1.0, <0.2.0\"\nkinds = [\"{kind}\"]\ndescription = \"{name}\"\n\n\
             [{kind}]\nentry = \"main.star\"\nname = \"{name}\"\ndescription = \"{name}\"\n\
             {transform}"
        ),
    );
    write(root, &format!(".vlie/extensions/{name}/main.star"), entry);
}

/// Writes a project transform that renames `A` to the argument `name`.
fn rename_transform(root: &Path) {
    write(
        root,
        ".vlie/extensions/rename-a/vlie-extension.toml",
        r#"[extension]
id = "rename-a"
version = "0.1.0"
api = ">=2.0, <3.0"
script_api = ">=0.1.0, <0.2.0"
kinds = ["transform"]
description = "Rename A."

[transform]
entry = "rename.star"
name = "rename-a"
description = "Rename A."
applies_to = ["**"]

[transform.args.name]
type = "string"
description = "The new name."

"#,
    );
    write(
        root,
        ".vlie/extensions/rename-a/rename.star",
        "def main(ctx, args):\n    ctx.edits.rename(ctx.find('A').items[0], args.name)\n    return ctx.edits\n",
    );
}

/// REQ-6221, REQ-0668: the daemon's server gates a transform too, and a
/// target that changes on disk after the script's snapshot is a conflict that
/// writes nothing.
#[test]
fn a_daemon_transform_passes_the_gate_and_reports_a_conflict() {
    let home = crate::daemon::Home::new();
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "A.java", "class A {}\n");
    write(root.path(), "B.java", "class B {}\n");
    write(
        root.path(),
        ".vlie.toml",
        "[starlark]\nscript_ticks = 1000000000\nscript_deadline_seconds = 600\n",
    );
    rename_transform(root.path());
    let trusted = home
        .vlie()
        .current_dir(root.path())
        .args(["trust", "--grant"])
        .output()
        .unwrap();
    assert!(trusted.status.success(), "{}", stderr(&trusted));
    let read = |path| fs::read_to_string(root.path().join(path)).unwrap();
    let mut mcp = McpClient::start(home.vlie(), root.path());
    let arguments = |name: &str, mode: &str| {
        json!({
            "name":"rename-a", "args":{"name":name}, "mode":mode,
            "allow_dirty":true, "no_sync":true
        })
    };

    let gated = mcp.eval(&arguments("B", "dry_run"));
    assert_eq!(
        gated["structuredContent"]["tx"]["status"], "refused",
        "{gated}"
    );
    let preview = mcp.eval(&arguments("C", "dry_run"));
    let tx = &preview["structuredContent"]["tx"];
    assert_eq!(tx["status"], "dry_run", "{preview}");
    assert!(
        tx["diff"].as_str().unwrap().contains("class C"),
        "{preview}"
    );

    mcp.finish();

    // The daemon uses this retained-session adapter to run each semantic
    // script. Its on-start callback is invoked after capturing the snapshot,
    // so the competing edit is ordered exactly instead of racing a spin loop.
    use std::sync::atomic::AtomicBool;
    use vlie_runtime::evaluation::{EvalMode, Verify};
    use vlie_script::{Arguments, Attached, Script};
    use vlied_script_commands::script::ScriptCall;
    let mut session = vlied::WorkspaceSession::retained();
    let session_root = root.path().canonicalize().unwrap();
    // The daemon's Home and this test process have separate isolated
    // configuration roots. Grant the same workspace to the retained adapter
    // here so the commit reaches its real writer preflight.
    vlie_sync_dispatch::trust_workspace(&session_root).unwrap();
    assert!(vlie_sync_dispatch::is_workspace_trusted(&session_root));
    for (name, changed, text) in [
        ("C", "A.java", "class A { int changed; }\n"),
        ("D", "D.java", "class D {}\n"),
    ] {
        let body = format!("ctx.edits.rename(ctx.find('A').items[0], '{name}')\nctx.edits");
        let script = Script::text("rename-a", body)
            .with_evaluation(EvalMode::Commit, Verify::ParseOk)
            .with_allow_dirty(true);
        let cancelled = AtomicBool::new(false);
        let call = ScriptCall {
            script: &script,
            arguments: Arguments::Text(&[]),
            ticks: None,
            attached: Attached::Nothing,
            cancelled: &cancelled,
        };
        let result = session
            .run_script(&session_root, &[], call, &mut |_| {}, &mut |_| {
                write(root.path(), changed, text);
            })
            .unwrap()
            .result
            .unwrap();
        let tx = result.transaction_report.unwrap();
        assert_eq!(tx.status, "conflict", "{tx:?}");
        assert!(
            tx.error
                .as_deref()
                .is_some_and(|error| error.contains(changed)),
            "{tx:?}"
        );
    }
    assert_eq!(read("D.java"), "class D {}\n");
    assert_eq!(read("A.java"), "class A { int changed; }\n");
    assert!(!root.path().join("C.java").exists());
    assert!(vlie_sync_dispatch::revoke_workspace(&session_root).unwrap());
}
