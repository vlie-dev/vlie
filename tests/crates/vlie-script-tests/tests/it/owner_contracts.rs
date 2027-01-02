// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused script host contracts with in-memory snapshots and host answers.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde_json::{Value as Json, json};
use starlark::environment::Module;
use starlark::values::list::AllocList;
use vlie_core::FileId;
use vlie_extension_starlark::Stability;
use vlie_runtime::evaluation::{EvalMode, Verify};
use vlie_salsa::VlieDatabase;
use vlie_script::render::render;
use vlie_script::{Analysis, CodeActionMode, Limits, Script, ScriptError, Snapshot};
use vlie_script_execution::run::Run;
use vlie_test_mocks::MemoryScriptAnalysis;

use crate::support::{eval, invocation, snapshot, workspace};

fn rendering_run() -> Run {
    Run::new(
        Snapshot {
            db: VlieDatabase::default(),
            root: "/w".into(),
            analysis: Arc::new(MemoryScriptAnalysis::default()),
            scripts: vlie_script::packaged_scripts(Vec::new),
        },
        Stability::Experimental,
        Limits::default(),
        false,
        None,
        None,
    )
}

#[test]
fn script_owner_rendered_strings_match_json_for_generated_unicode_and_controls() {
    let run = rendering_run();
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        for left in [
            '\0', '\x08', '\x0c', '\n', '\r', '\t', '\x1f', '"', '\\', 'A', 'é', '水', '😀',
        ] {
            for right in ['\0', '"', '\\', 'z', 'λ', '🦀'] {
                let text = format!("{left}{right}");
                let result = render(&run, heap, heap.alloc(text.as_str())).unwrap();
                assert_eq!(result.text, serde_json::to_string(&text).unwrap());
                assert!(result.diagnostics.is_empty());
            }
        }
    });
}

#[test]
fn script_owner_rendering_counts_characters_and_escaping_at_the_exact_bound() {
    let run = rendering_run();
    let bound = vlie_script::MAX_RESULT_CHARS;
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        for (character, cost) in [('😀', 1), ('"', 2), ('\0', 6)] {
            let repeat = (bound - 2) / cost;
            let text = character.to_string().repeat(repeat);
            let expected = serde_json::to_string(&text).unwrap();
            assert_eq!(
                render(&run, heap, heap.alloc(text.as_str())).unwrap().text,
                expected
            );
            let full = format!("{text}{character}");
            let chars = serde_json::to_string(&full).unwrap().chars().count();
            assert!(matches!(
                render(&run, heap, heap.alloc(full.as_str())),
                Err(ScriptError::ResultSize { chars: actual, bound: maximum })
                    if actual == chars && maximum == bound
            ));
        }
    });
}

#[test]
fn script_owner_renderer_refuses_depth_even_when_a_subtree_was_memoized() {
    let run = rendering_run();
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let mut nested = heap.alloc(0);
        for _ in 0..100 {
            nested = heap.alloc(AllocList([nested]));
        }
        assert_eq!(
            render(&run, heap, nested).unwrap().text,
            format!("{}0{}", "[".repeat(100), "]".repeat(100))
        );
        let deep = heap.alloc(AllocList([nested]));
        assert!(
            matches!(render(&run, heap, deep), Err(ScriptError::Unrenderable(message)) if message.contains("100"))
        );
        let mut inner = heap.alloc(1);
        for _ in 0..99 {
            inner = heap.alloc(AllocList([inner]));
        }
        let huge = heap.alloc("x".repeat(vlie_script::MAX_RESULT_CHARS));
        let memo_then_deeper = heap.alloc(AllocList([huge, inner, heap.alloc(AllocList([inner]))]));
        assert!(
            matches!(render(&run, heap, memo_then_deeper), Err(ScriptError::Unrenderable(message)) if message.contains("100"))
        );
    });
}

#[test]
fn script_owner_json_bridge_preserves_numbers_and_nested_fields() {
    let db = workspace(&[("A.java", "class A {}")]);
    let source = json!({
        "file": "A.java", "code": "J1", "message": "test", "severity": "error",
        "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
        "related": [{"value": u64::MAX, "minimum": i64::MIN, "fraction": 1.25, "active": true, "empty": null}],
        "codeActions": []
    });
    let script = Script::text(
        "inline",
        "workspace.file('A.java').diagnostics()[0].related",
    );
    let output = vlie_script::run(
        invocation(&script, Limits::default()),
        &AtomicBool::new(false),
        &mut || Snapshot {
            analysis: Arc::new(MemoryScriptAnalysis::seeded([(
                Some(FileId::new(0)),
                source.clone(),
            )])),
            ..snapshot(&db)
        },
    );
    let rendered: Json = serde_json::from_str(&output.result.unwrap().text).unwrap();
    assert_eq!(rendered, source["related"]);
}

#[test]
fn script_owner_workspace_pages_validate_limits_and_count_distinct_files() {
    let db = workspace(&[("B.kt", "class B"), ("A.java", "class A {}")]);
    for (limit, expected) in [
        (1, json!([1, 2, true])),
        (2, json!([2, 2, false])),
        (3, json!([2, 2, false])),
    ] {
        assert_eq!(
            crate::support::json(
                &db,
                &format!(
                    "p = workspace.files(limit = {limit})\n[len(p.items), p.total, p.truncated]"
                )
            ),
            expected
        );
    }
    assert_eq!(
        crate::support::json(
            &db,
            "p = workspace.files('*.txt', limit = 1)\n[len(p.items), p.total, p.truncated]"
        ),
        json!([0, 0, false])
    );
    assert_eq!(
        crate::support::json(&db, "[f.path for f in workspace.files(limit = 1).items]"),
        json!(["A.java"])
    );
    for limit in [0, -1, i32::MIN] {
        let result = eval(&db, &format!("workspace.files(limit = {limit})"));
        assert!(
            matches!(result, Err(ScriptError::Raised(message)) if message.contains("limit") && message.contains("at least 1"))
        );
    }
}

#[test]
fn script_owner_overlay_decoder_names_malformed_fields() {
    let db = workspace(&[("A.java", "class A {}")]);
    for (value, message) in [
        ("{1: 'A.java', 'text': ''}", "string `path` and `text`"),
        ("{'path': 1, 'text': ''}", "`path` must be a string"),
        ("{'text': ''}", "missing `path`"),
        ("struct(path = 'A.java')", "missing `text`"),
        (
            "struct(path = 'A.java', text = 1)",
            "`text` must be a string",
        ),
        (
            "struct(path = 'A.java', text = '', extra = '')",
            "unknown overlay field `extra`",
        ),
    ] {
        let result = eval(&db, &format!("workspace.diagnostics(overlays = [{value}])"));
        assert!(
            matches!(result, Err(ScriptError::InvalidOverlay(reason)) if reason.contains(message)),
            "{value}"
        );
    }
    for value in [
        "{'path': 'A.java', 'text': 'class A {}'}",
        "struct(path = 'A.java', text = 'class A {}')",
    ] {
        assert_eq!(
            crate::support::json(
                &db,
                &format!("workspace.diagnostics(overlays = [{value}]).total")
            ),
            json!(1)
        );
    }
}

#[test]
fn script_owner_offline_dispatch_rejects_staging_and_identifier_near_misses() {
    let scripts = || vlie_script::packaged_scripts(Vec::new);
    let cancelled = AtomicBool::new(false);
    for source in [
        "api_suffix = 1\napi_suffix",
        "prefix_api = 1\nprefix_api",
        "skills2 = 1\nskills2",
        "tx_value = 1\ntx_value",
    ] {
        let script = Script::text("inline", source);
        assert!(
            vlie_script::run_without_workspace(
                invocation(&script, Limits::default()),
                &cancelled,
                scripts()
            )
            .is_none()
        );
    }
    let script = Script::text("inline", "api()");
    assert!(
        vlie_script::run_without_workspace(
            invocation(&script, Limits::default()),
            &cancelled,
            scripts()
        )
        .unwrap()
        .result
        .is_ok()
    );
    let staged = script.with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    assert!(!staged.allow_dirty());
    assert_eq!(
        staged.evaluation(),
        Some((EvalMode::DryRun, Verify::ParseOk))
    );
    assert!(
        vlie_script::run_without_workspace(
            invocation(&staged, Limits::default()),
            &cancelled,
            scripts()
        )
        .is_none()
    );
    assert!(staged.with_allow_dirty(true).allow_dirty());
}

#[test]
fn script_owner_file_and_declaration_handles_have_structural_identity() {
    let db = workspace(&[("A.java", "class A {}"), ("B.kt", "class B")]);
    let result = crate::support::json(
        &db,
        r#"
f = workspace.file('A.java')
same = workspace.file('A.java')
other = workspace.file('B.kt')
d = f.declarations()[0]
selected = workspace.find('A').items[0]
b = other.declarations()[0]
[f == same, f == other, f == 'A.java', {f: 42}[same],
 d == selected, d == b, d == 'A', {d: 7}[selected], same.language, other.language]
"#,
    );
    assert_eq!(
        result,
        json!([
            true, false, false, 42, true, false, false, 7, "java", "kotlin"
        ])
    );
}

#[test]
fn script_owner_node_paths_round_trip_through_children_and_distinguish_files() {
    let db = workspace(&[
        ("A.java", "class A { int x; }"),
        ("B.java", "class B { int y; }"),
    ]);
    let result = crate::support::json(
        &db,
        r#"
f = workspace.file('A.java')
node = f.node_at((1, 7))
other = workspace.file('B.java').node_at((1, 7))
children = node.children
leaf = [c for c in children if c.is_token][0]
[ node == f.node_at((1, 7)), node == other, node == 'A',
  len(children) > 0, all([c.parent == node for c in children]),
  leaf.is_token, leaf.children, node.is_token, node.location.path,
  f.node_at(node.location) == node ]
"#,
    );
    assert_eq!(
        result,
        json!([
            true,
            false,
            false,
            true,
            true,
            true,
            [],
            false,
            "A.java",
            true
        ])
    );
}

struct MappedArguments;

impl Analysis for MappedArguments {
    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &[FileId],
        fixes: CodeActionMode,
    ) -> Option<Vec<Json>> {
        MemoryScriptAnalysis::default().diagnostics(db, files, fixes)
    }

    fn argument_path(&self, path: &str) -> Result<String, vlie_script::TransactionHostError> {
        path.strip_prefix("/client/")
            .map(str::to_owned)
            .ok_or(vlie_script::TransactionHostError::OutsideWorkspace)
    }
}

#[test]
fn script_owner_argument_paths_are_translated_for_both_invocation_formats() {
    let db = workspace(&[]);
    let script = Script::text(
        "inline",
        r#"
ARGS = {'path': arg.path(doc = 'File.'), 'name': arg.string(doc = 'Literal.')}
def main(args):
    return [args.path, args.name]
"#,
    );
    let run = |arguments| {
        let mut call = invocation(&script, Limits::default());
        call.arguments = arguments;
        vlie_script::run(call, &AtomicBool::new(false), &mut || Snapshot {
            analysis: Arc::new(MappedArguments),
            ..snapshot(&db)
        })
        .result
        .map(|result| result.text)
    };
    let text_args = [
        ("path".to_owned(), "/client/A.java".to_owned()),
        ("name".to_owned(), "/client/literal".to_owned()),
    ];
    let json_args = json!({"path": "/client/A.java", "name": "/client/literal"});
    assert_eq!(
        run(vlie_script::Arguments::Text(&text_args)).unwrap(),
        r#"["A.java","/client/literal"]"#
    );
    assert_eq!(
        run(vlie_script::Arguments::Json(json_args.as_object().unwrap())).unwrap(),
        r#"["A.java","/client/literal"]"#
    );
    let invalid = json!({"path": "/outside/A.java", "name": "x"});
    assert!(matches!(
        run(vlie_script::Arguments::Json(invalid.as_object().unwrap())),
        Err(ScriptError::Raised(_))
    ));
    let invalid_type = json!({"path": 1, "name": "x"});
    assert!(matches!(
        run(vlie_script::Arguments::Json(
            invalid_type.as_object().unwrap()
        )),
        Err(ScriptError::Args(_))
    ));
}

#[test]
fn script_owner_diagnostic_fields_have_the_documented_order_and_hide_fixes() {
    let db = workspace(&[("A.java", "class A {}")]);
    let record = json!({
        "message": "bad", "severity": "error", "code": "J1", "file": "A.java",
        "range": {"end": {"character": 2, "line": 0}, "start": {"character": 1, "line": 0}},
        "z": true, "a": null, "codeActions": []
    });
    let script = Script::text("inline", "workspace.file('A.java').diagnostics()[0]");
    let output = vlie_script::run(
        invocation(&script, Limits::default()),
        &AtomicBool::new(false),
        &mut || Snapshot {
            analysis: Arc::new(MemoryScriptAnalysis::seeded([(
                Some(FileId::new(0)),
                record.clone(),
            )])),
            ..snapshot(&db)
        },
    );
    assert_eq!(
        output.result.unwrap().text,
        r#"{"file":"A.java","range":{"start":{"line":0,"character":1},"end":{"line":0,"character":2}},"severity":"error","code":"J1","message":"bad","a":null,"z":true}"#
    );
}

#[test]
fn script_owner_workspace_diagnostics_without_locations_compare_by_complete_value() {
    let db = workspace(&[("A.java", "class A {}")]);
    let first =
        json!({"severity": "warning", "code": "W1", "message": "workspace", "codeActions": []});
    let second =
        json!({"severity": "error", "code": "W1", "message": "workspace", "codeActions": []});
    let script = Script::text(
        "inline",
        r#"
d = workspace.diagnostics().items
[d[0] == d[1], d[0] == d[2], d[0] == 'W1', d[0], d[1], d[2]]
"#,
    );
    let mut call = invocation(&script, Limits::default());
    call.attached = vlie_script::Attached::Diagnostics;
    let output = vlie_script::run(call, &AtomicBool::new(false), &mut || Snapshot {
        analysis: Arc::new(MemoryScriptAnalysis::seeded([
            (None, first.clone()),
            (None, first.clone()),
            (None, second.clone()),
        ])),
        ..snapshot(&db)
    });
    let result = output.result.unwrap();
    let rendered: Json = serde_json::from_str(&result.text).unwrap();
    assert_eq!(
        &rendered.as_array().unwrap()[..3],
        &[json!(true), json!(false), json!(false)]
    );
    assert_eq!(result.diagnostics, vec![first, second]);
}

#[test]
fn script_owner_top_level_main_assignment_takes_the_place_of_an_earlier_definition() {
    let db = workspace(&[]);
    for assignment in ["main = one", "main, spare = one, 1", "[main] = [one]"] {
        let source =
            format!("def main(ctx, args): return 'old'\ndef one(args): return 'new'\n{assignment}");
        assert_eq!(eval(&db, &source).as_deref(), Ok("\"new\""), "{assignment}");
    }
    let source = "def one(args): return 'old'\nmain = one\ndef main(ctx, args): return 'new'";
    assert_eq!(eval(&db, source).as_deref(), Ok("\"new\""));
}

#[test]
fn script_owner_dialect_refuses_non_module_argument_bindings_before_any_effect() {
    let db = workspace(&[]);
    for source in [
        "print('ran')\nif True:\n    ARGS = {}\ndef main(args): return 1",
        "print('ran')\nfor ARGS in [{}]: pass\ndef main(args): return 1",
        "print('ran')\nload('other.star', 'ARGS')\ndef main(args): return 1",
    ] {
        let script = Script::text("inline", source);
        let output = vlie_script::run(
            invocation(&script, Limits::default()),
            &AtomicBool::new(false),
            &mut || snapshot(&db),
        );
        assert!(
            matches!(output.result, Err(ScriptError::Load(_))),
            "{source}"
        );
        assert!(output.log.is_empty());
    }
    assert_eq!(
        eval(
            &db,
            "def helper():\n    ARGS = 1\n    return ARGS\nhelper()"
        )
        .as_deref(),
        Ok("1")
    );
}

#[test]
fn script_owner_log_limit_counts_utf8_bytes_and_keeps_only_the_prefix() {
    let db = workspace(&[]);
    let bound = vlie_script_execution::limits::MAX_LOG_BYTES;
    let source = format!(
        "print('😀' * {})\nprint('a' * 3)\nprint('b')\n42",
        (bound - 1) / 4
    );
    let script = Script::text("inline", source);
    let output = vlie_script::run(
        invocation(&script, Limits::default()),
        &AtomicBool::new(false),
        &mut || snapshot(&db),
    );
    let prefix = format!("{}\n", "😀".repeat((bound - 1) / 4));
    assert_eq!(
        output.log,
        format!("{prefix}(the rest of the log is dropped)\n")
    );
    assert_eq!(output.result.unwrap().text, "42");
}

#[test]
fn script_owner_context_main_uses_effective_callable_signature() {
    let db = workspace(&[("A.java", "class A {}")]);
    for source in [
        "def main(ctx, args): return ctx.files().total\nmain = main",
        "def transform(ctx, args): return ctx.files().total\nmain = transform",
        "def transform(ctx, args): return ctx.files().total\ndef main(args): return 0\nmain = transform",
        "def main(ctx, *rest): return [ctx.files().total, len(rest)][0]",
        "def transform(ctx, *rest): return len(rest)\nmain = transform",
    ] {
        assert_eq!(eval(&db, source).as_deref(), Ok("1"), "{source}");
    }
    let one_arg = "def main(args, fallback = 7): return fallback";
    assert_eq!(eval(&db, one_arg).as_deref(), Ok("7"));
    let named_only = "def main(ctx, *, fallback = 7): return fallback";
    assert!(
        matches!(eval(&db, named_only), Err(ScriptError::Load(message)) if message.contains("keyword-only-arguments is not allowed in this dialect"))
    );
    for source in [
        "def main(ctx, **kw): return 42",
        "def transform(ctx, **kw): return 42\nmain = transform",
    ] {
        let error = eval(&db, source).unwrap_err();
        assert!(
            matches!(error, ScriptError::Raised(message) if message.contains("positional")),
            "{source}"
        );
    }
}

#[test]
fn script_owner_positions_refuse_locations_in_a_different_file() {
    let db = workspace(&[("A.java", "class A {}"), ("B.java", "class B {}")]);
    let setup = "a = workspace.file('A.java')\nb = workspace.file('B.java')\n";
    for position in [
        "b.declarations()[0].location",
        "struct(path='B.java', line=1, column=7)",
    ] {
        let source = format!("{setup}a.node_at({position})");
        let error = eval(&db, &source).unwrap_err();
        assert!(
            matches!(error, ScriptError::Raised(message) if message.contains("the location is in B.java, not in A.java"))
        );
    }
    for position in [
        "a.declarations()[0].location",
        "struct(path='A.java', line=1, column=7)",
    ] {
        let source = format!("{setup}a.node_at({position}) == a.node_at((1, 7))");
        assert_eq!(eval(&db, &source).as_deref(), Ok("true"));
    }
}

#[test]
fn script_owner_resolve_orders_overloaded_import_targets_by_source_path() {
    // The facade names sort in the opposite order to the source paths.
    for files in [
        [
            ("z/A.kt", "package p\nfun f(x: String) = x"),
            ("a/Z.kt", "package p\nfun f(x: Int) = x"),
        ],
        [
            ("a/Z.kt", "package p\nfun f(x: Int) = x"),
            ("z/A.kt", "package p\nfun f(x: String) = x"),
        ],
    ] {
        let db = workspace(&[files[0], files[1], ("Use.kt", "import p.f\nfun g() = f(1)")]);
        assert_eq!(
            crate::support::json(
                &db,
                "f = workspace.file('Use.kt')\n[d.location.path for d in f.resolve((1, 10))]"
            ),
            json!(["a/Z.kt", "z/A.kt"])
        );
        assert_eq!(
            crate::support::json(
                &db,
                "f = workspace.file('Use.kt')\n[d.location.path for d in f.resolve((2, 11))]"
            ),
            json!(["a/Z.kt"])
        );
    }
}

struct ChangingFindings {
    before: Json,
    after: Json,
}

impl Analysis for ChangingFindings {
    fn diagnostics(
        &self,
        _: &VlieDatabase,
        _: &[FileId],
        fixes: CodeActionMode,
    ) -> Option<Vec<Json>> {
        Some(vec![match fixes {
            CodeActionMode::Omit => self.before.clone(),
            CodeActionMode::Include => self.after.clone(),
        }])
    }

    fn overlay_diagnostics(
        &self,
        _: &[(std::path::PathBuf, Arc<str>)],
        _: Option<&dyn Fn(&str) -> bool>,
        _: Arc<vlie_salsa::CallCancellation>,
    ) -> Result<vlie_script::OverlayDiagnostics, vlie_script::OverlayError> {
        Ok(vlie_script::OverlayDiagnostics {
            diagnostics: vec![self.after.clone()],
            text_sources: Vec::new(),
        })
    }
}

#[test]
fn script_owner_code_actions_refuse_a_diagnostic_that_is_gone() {
    let db = workspace(&[("A.java", "class A {}")]);
    let before = json!({"file":"A.java", "code":"J1", "message":"wrong", "severity":"error", "range":{"start":{"line":0,"character":0},"end":{"line":0,"character":5}}, "codeActions":[]});
    let mut after = before.clone();
    after["codeActions"] = json!([{"id":"fix-it"}]);
    let run = |source: &str, after: Json| {
        let script = Script::text("inline", source);
        vlie_script::run(
            invocation(&script, Limits::default()),
            &AtomicBool::new(false),
            &mut || Snapshot {
                analysis: Arc::new(ChangingFindings {
                    before: before.clone(),
                    after: after.clone(),
                }),
                ..snapshot(&db)
            },
        )
        .result
        .map(|result| result.text)
    };
    let regular =
        "f = workspace.file('A.java')\n[c.id for c in f.code_actions(f.diagnostics()[0])]";
    let complete = "f = workspace.file('A.java')\nd = workspace.diagnostics(overlays=[{'path':'A.java','text':'class A {}'}]).items[0]\n[c.id for c in f.code_actions(d)]";
    for source in [regular, complete] {
        assert_eq!(run(source, after.clone()).as_deref(), Ok("[\"fix-it\"]"));
        assert_eq!(run(source, before.clone()).as_deref(), Ok("[]"));
        let mut missing = after.clone();
        missing.as_object_mut().unwrap().remove("codeActions");
        assert!(
            matches!(run(source, missing), Err(ScriptError::Raised(message)) if message.contains("A.java has no such diagnostic"))
        );
    }
    let mut different = after;
    different["message"] = json!("changed");
    assert!(
        matches!(run(regular, different), Err(ScriptError::Raised(message)) if message.contains("A.java has no such diagnostic"))
    );
}
