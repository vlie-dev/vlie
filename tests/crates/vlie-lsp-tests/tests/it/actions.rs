// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use async_lsp::ErrorCode;
use gen_lsp_types::WorkspaceEditMetadata;
use rowan::TextRange;
use serde_json::json;
use vlie_diagnostics::Diagnostic;
use vlie_ide_code_actions::code_actions::CodeActionRegistry;
use vlie_ide_edit::code_action_api::{ActionAnchor, CodeActionData, CodeActionKind};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_lsp::actions::{
    Delivery, apply, current_action, edit_metadata, needs_complete_report, permitted_actions,
    wanted,
};
use vlie_lsp::diagnostics::FileReport;
use vlie_lsp::resolve::{ResolveData, ResolveItem};

#[test]
fn action_delivery_requires_a_form_the_client_can_apply() {
    for (caps, expected) in [
        (json!({}), None),
        (
            json!({"workspace": {"applyEdit": true}, "textDocument": {"codeAction": {
                "dataSupport": true, "resolveSupport": {"properties": ["edit"]}
            }}}),
            Some(Delivery::Command),
        ),
        (
            json!({"textDocument": {"codeAction": {
                "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}}
            }}}),
            Some(Delivery::Eager),
        ),
    ] {
        let state = vlie_lsp_tests::state::closed_state();
        state.client.filter().set_client(caps);
        assert_eq!(Delivery::of(&state), expected);
    }
}

#[tokio::test]
async fn direct_action_commands_require_apply_edit_support() {
    let mut state = vlie_lsp_tests::state::closed_state();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let data = ResolveData::new(
        &gen_lsp_types::Uri::from("file:///A.java"),
        &vlie_core::ContentHash::of("class A {}"),
        ResolveItem::Action {
            title: "Import".to_owned(),
            code_action: CodeActionData::AddImport { fqn: "p.A".into() },
            anchor: None,
        },
    )
    .to_value()
    .unwrap();
    let arguments = [data];
    let apply_error = apply(&mut state, &arguments).await.unwrap_err();
    assert_eq!(apply_error.code, ErrorCode::REQUEST_FAILED);
    let option_error = vlie_lsp::refactor_options::run(&mut state, &arguments)
        .await
        .unwrap_err();
    assert_eq!(option_error.code, ErrorCode::REQUEST_FAILED);
}

#[test]
fn partial_reports_refuse_import_removal_at_offer_and_resolve() {
    use gen_lsp_types::Uri;
    use vlie_core::ContentHash;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    let text = "import java.util.List;\n\nclass A {}\n";
    let (db, file) = TestDb::single_java(text);
    let unused = Diagnostic::new(DiagnosticKind::UnusedImport, TextRange::up_to(22.into()));
    let report = FileReport {
        sources: vec![unused],
        ..FileReport::empty()
    };
    let layout = || FormatOptions::default().imports;
    let offer = |report: &FileReport| {
        let actions = vlie_ide_code_actions::code_actions::code_actions(
            db.db(),
            file,
            None,
            &report.sources,
            &report.sources,
            &|_| true,
            &layout,
        );
        permitted_actions(report, actions).collect::<Vec<_>>()
    };
    let complete = offer(&report);
    assert!(complete.iter().any(|action| matches!(
        &action.data,
        CodeActionData::OrganizeImports { remove, .. } if remove.len() == 1
    )));
    assert!(
        complete
            .iter()
            .any(|action| matches!(action.data, CodeActionData::RemoveImport { .. }))
    );
    assert!(
        complete
            .iter()
            .any(|action| matches!(action.data, CodeActionData::FixAll { .. }))
    );

    let partial = FileReport {
        partial: true,
        ..report.clone()
    };
    assert!(offer(&partial).is_empty());
    for action in complete
        .iter()
        .filter(|action| needs_complete_report(&action.data))
    {
        for offered_text in [text, "class A {}"] {
            let data = ResolveData::new(
                &Uri::from("file:///A.java"),
                &ContentHash::of(offered_text),
                ResolveItem::Action {
                    title: action.title.clone(),
                    code_action: action.data.clone(),
                    anchor: action.diagnostic.map(|_| ActionAnchor {
                        code: DiagnosticKind::UnusedImport.code().into(),
                        args: Vec::new(),
                        ordinal: 0,
                        count: 1,
                    }),
                },
            );
            assert_eq!(
                current_action(
                    CodeActionRegistry::default(),
                    db.db(),
                    file,
                    &data,
                    || report.clone(),
                    &layout
                ),
                Some(action.data.clone())
            );
            assert!(
                current_action(
                    CodeActionRegistry::default(),
                    db.db(),
                    file,
                    &data,
                    || partial.clone(),
                    &layout
                )
                .is_none(),
                "{} from {offered_text:?}",
                action.title
            );
        }
    }
}

/// REQ-9872: a refactoring's edit is marked for a client that reads edit
/// metadata, and no other edit is.
#[test]
fn only_a_refactoring_is_marked_and_only_where_supported() {
    assert_eq!(
        edit_metadata(true, true),
        Some(WorkspaceEditMetadata {
            is_refactoring: Some(true)
        })
    );
    assert_eq!(edit_metadata(true, false), None);
    assert_eq!(edit_metadata(false, true), None);
}

/// `refactor` asks for every refactoring kind and no other.
#[test]
fn refactor_names_every_refactoring() {
    let only = ["refactor".to_owned()];
    for kind in [
        CodeActionKind::Extract,
        CodeActionKind::Inline,
        CodeActionKind::Rewrite,
        CodeActionKind::Move,
    ] {
        assert!(wanted(Some(&only), kind), "{kind:?}");
    }
    assert!(!wanted(Some(&only), CodeActionKind::QuickFix));
    assert!(!wanted(
        Some(&["refactor.extract".to_owned()]),
        CodeActionKind::Move
    ));
}

#[test]
fn explain_describes_each_offered_kind_and_rejects_unknown_names() {
    let registry = CodeActionRegistry::default();
    for kind in registry.offered_kinds() {
        let text = vlie_lsp::actions::explain(registry, kind.as_str());
        assert!(
            text.is_some_and(|s| !s.is_empty()),
            "missing explanation for {}",
            kind.as_str()
        );
    }
    assert!(vlie_lsp::actions::explain(registry, "unknown.kind").is_none());
}

#[tokio::test]
async fn code_action_filtering_diagnostics_organize_imports_and_resolve_work_across_modes() {
    use async_lsp::AnyRequest;
    use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem, Uri};
    use std::path::Path;
    use std::task::Poll;
    use tower::Service as _;
    use vlie_lsp::router::Router;
    use vlie_lsp::server::ServerState;
    use vlie_salsa::AvailabilityLevel;

    fn action_router(root: &Path, capabilities: serde_json::Value) -> Router<ServerState> {
        let client = vlie_lsp_tests::state::closed_client();
        client.filter().set_client(capabilities);
        let mut router = vlie_lsp::router(client);
        vlie_lsp_tests::state::seed_in_memory_workspace(
            router.state_mut(),
            root,
            &[
                ("pkg/Alpha.java", "package pkg;\npublic class Alpha {}\n"),
                ("pkg/Zeta.java", "package pkg;\npublic class Zeta {}\n"),
                ("pkg/Unused.java", "package pkg;\npublic class Unused {}\n"),
            ],
            AvailabilityLevel::FullSemantic,
        );
        router
    }

    fn open(router: &mut Router<ServerState>, path: &Path, kt: bool, text: &str) -> String {
        vlie_lsp_tests::state::register_in_memory_file(router.state_mut(), path, text);
        let file_uri = vlie_lsp::uri::from_path(path);
        let language_id = if kt {
            LanguageKind::Custom("kotlin".into())
        } else {
            LanguageKind::Java
        };
        router.state_mut().did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: file_uri.clone(),
                language_id,
                version: 1,
                text: text.to_owned(),
            },
        });
        file_uri.0
    }

    async fn call_res(
        router: &mut Router<ServerState>,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, async_lsp::ResponseError> {
        let req: AnyRequest =
            serde_json::from_value(json!({"id": 1, "method": method, "params": params})).unwrap();
        std::future::poll_fn(|cx| match router.poll_ready(cx) {
            Poll::Ready(ready) => Poll::Ready(ready),
            Poll::Pending => Poll::Pending,
        })
        .await
        .unwrap();
        router.call(req).await
    }

    let root = Path::new("/virtual/actions-workspace");
    let app = root.join("app");

    // 1. Lazy resolve mode (`Delivery::Resolve`): `only` filtering, automatic source suppression,
    //    diagnostics matching, `organizeImports` on Java & Kotlin, and `codeAction/resolve`.
    let resolve_caps = json!({
        "workspace": {"workspaceEdit": {"documentChanges": true}},
        "textDocument": {
            "codeAction": {
                "dataSupport": true,
                "isPreferredSupport": true,
                "resolveSupport": {"properties": ["edit"]},
                "codeActionLiteralSupport": {
                    "codeActionKind": {
                        "valueSet": ["quickfix", "source", "source.organizeImports", "refactor"]
                    }
                }
            }
        }
    });
    let mut router = action_router(root, resolve_caps);

    let java_src = concat!(
        "package app;\n",
        "import pkg.Unused;\n",
        "import pkg.Zeta;\n",
        "import pkg.Alpha;\n",
        "public class Use {\n",
        "    Alpha a;\n",
        "    Zeta z;\n",
        "}\n",
    );
    let java_path = app.join("Use.java");
    let java_uri = open(&mut router, &java_path, false, java_src);

    let line1_range = json!({
        "start": {"line": 1, "character": 0},
        "end": {"line": 1, "character": 18},
    });
    let line5_range = json!({
        "start": {"line": 5, "character": 0},
        "end": {"line": 5, "character": 10},
    });

    // Automatic trigger with no `only` withholds `source.*` actions (REQ-9940), while keeping
    // the quickfix matched to the unused-import diagnostic on line 1.
    let auto_actions = call_res(
        &mut router,
        "textDocument/codeAction",
        json!({
            "textDocument": {"uri": java_uri},
            "range": line1_range,
            "context": {"diagnostics": [], "triggerKind": 2},
        }),
    )
    .await
    .unwrap();
    let auto_list = auto_actions.as_array().unwrap();
    assert!(
        auto_list
            .iter()
            .all(|a| !a["kind"].as_str().unwrap_or_default().starts_with("source")),
        "automatic trigger must suppress source actions: {auto_actions}"
    );
    let quickfix = auto_list
        .iter()
        .find(|a| a["kind"] == "quickfix")
        .unwrap_or_else(|| panic!("expected unused-import quickfix: {auto_actions}"));
    assert!(
        quickfix.get("edit").is_none(),
        "resolve delivery defers edit computation: {quickfix}"
    );
    assert!(
        quickfix["diagnostics"]
            .as_array()
            .is_some_and(|d| !d.is_empty()),
        "quickfix carries matched server diagnostic: {quickfix}"
    );

    // Asking on line 5 (away from line 1's unused import) with `only: ["quickfix"]` matches no
    // diagnostic in range.
    let out_of_range = call_res(
        &mut router,
        "textDocument/codeAction",
        json!({
            "textDocument": {"uri": java_uri},
            "range": line5_range,
            "context": {"diagnostics": [], "only": ["quickfix"]},
        }),
    )
    .await
    .unwrap();
    assert_eq!(out_of_range, json!([]));

    // Explicit `only: ["source.organizeImports"]` offers Java organize imports lazily and
    // resolves its edit via `codeAction/resolve`.
    let java_org_list = call_res(
        &mut router,
        "textDocument/codeAction",
        json!({
            "textDocument": {"uri": java_uri},
            "range": line5_range,
            "context": {"diagnostics": [], "only": ["source.organizeImports"]},
        }),
    )
    .await
    .unwrap();
    let java_org = java_org_list
        .as_array()
        .and_then(|list| list.first())
        .cloned()
        .unwrap_or_else(|| panic!("missing Java organizeImports: {java_org_list}"));
    assert_eq!(java_org["kind"], "source.organizeImports");
    assert!(java_org.get("edit").is_none());

    let resolved_java = call_res(&mut router, "codeAction/resolve", java_org.clone())
        .await
        .unwrap();
    let edit_str = resolved_java["edit"].to_string();
    assert!(edit_str.contains("import pkg.Alpha;"), "{resolved_java}");
    assert!(!edit_str.contains("Unused"), "{resolved_java}");

    // Kotlin `source.organizeImports` orders imports and removes unused ones on resolve.
    let kt_src = concat!(
        "package app\n",
        "import pkg.Unused\n",
        "import pkg.Zeta\n",
        "import pkg.Alpha\n",
        "class KtUse(val a: Alpha, val z: Zeta)\n",
    );
    let kt_uri = open(&mut router, &app.join("KtUse.kt"), true, kt_src);
    let kt_org_list = call_res(
        &mut router,
        "textDocument/codeAction",
        json!({
            "textDocument": {"uri": kt_uri},
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
            "context": {"diagnostics": [], "only": ["source.organizeImports"]},
        }),
    )
    .await
    .unwrap();
    let kt_org = kt_org_list
        .as_array()
        .and_then(|l| l.first())
        .cloned()
        .unwrap();
    let resolved_kt = call_res(&mut router, "codeAction/resolve", kt_org)
        .await
        .unwrap();
    let kt_edit_str = resolved_kt["edit"].to_string();
    assert!(kt_edit_str.contains("import pkg.Alpha"), "{resolved_kt}");
    assert!(!kt_edit_str.contains("Unused"), "{resolved_kt}");

    // 2. Stale content hash after organizing imports refuses `codeAction/resolve` with
    //    `CONTENT_MODIFIED`; missing `data` passes through without computing an edit; deleted
    //    document fails with `INVALID_PARAMS`.
    open(
        &mut router,
        &java_path,
        false,
        concat!(
            "package app;\nimport pkg.Alpha;\nimport pkg.Zeta;\n",
            "public class Use { Alpha a; Zeta z; }\n",
        ),
    );
    let stale_err = call_res(&mut router, "codeAction/resolve", java_org)
        .await
        .unwrap_err();
    assert_eq!(stale_err.code, ErrorCode::CONTENT_MODIFIED);

    let no_data = json!({"title": "Bare", "kind": "quickfix"});
    let passthrough = call_res(&mut router, "codeAction/resolve", no_data.clone())
        .await
        .unwrap();
    assert_eq!(passthrough, no_data);

    let gone_data = ResolveData::new(
        &Uri("file:///missing/Gone.java".into()),
        &vlie_core::ContentHash::of(""),
        ResolveItem::Action {
            title: "Import".into(),
            code_action: CodeActionData::AddImport {
                fqn: "pkg.Alpha".into(),
            },
            anchor: None,
        },
    )
    .to_value()
    .unwrap();
    let gone_err = call_res(
        &mut router,
        "codeAction/resolve",
        json!({"title": "Import", "kind": "quickfix", "data": gone_data}),
    )
    .await
    .unwrap_err();
    assert_eq!(gone_err.code, ErrorCode::INVALID_PARAMS);

    // Missing and read-only library URIs return `null` or empty `[]` on `textDocument/codeAction`.
    let missing_actions = call_res(
        &mut router,
        "textDocument/codeAction",
        json!({
            "textDocument": {"uri": "file:///missing/Gone.java"},
            "range": line1_range,
            "context": {"diagnostics": []},
        }),
    )
    .await
    .unwrap();
    assert!(missing_actions.is_null(), "{missing_actions}");

    // 3. Capability fallback: when `codeActionLiteralSupport` is off and `workspace.applyEdit`
    //    is true, `textDocument/codeAction` falls back to `Command` items (`vlie.applyCodeAction`).
    let cmd_caps = json!({"workspace": {"applyEdit": true}});
    let mut cmd_router = action_router(root, cmd_caps);
    let cmd_uri = open(&mut cmd_router, &app.join("Cmd.java"), false, java_src);
    let cmd_actions = call_res(
        &mut cmd_router,
        "textDocument/codeAction",
        json!({
            "textDocument": {"uri": cmd_uri},
            "range": line1_range,
            "context": {"diagnostics": [], "only": ["source.organizeImports"]},
        }),
    )
    .await
    .unwrap();
    let cmd_list = cmd_actions.as_array().unwrap();
    assert_eq!(cmd_list.len(), 1, "{cmd_actions}");
    assert_eq!(
        cmd_list[0]["command"], "vlie.applyCodeAction",
        "{cmd_actions}"
    );
    assert!(
        cmd_list[0].get("kind").is_none(),
        "converted to Command: {cmd_actions}"
    );

    // When neither `applyEdit` nor `codeActionLiteralSupport` is declared, returns empty `[]`.
    let mut none_router = action_router(root, json!({}));
    let none_uri = open(&mut none_router, &app.join("None.java"), false, java_src);
    let none_actions = call_res(
        &mut none_router,
        "textDocument/codeAction",
        json!({
            "textDocument": {"uri": none_uri},
            "range": line1_range,
            "context": {"diagnostics": []},
        }),
    )
    .await
    .unwrap();
    assert_eq!(none_actions, json!([]));
}
