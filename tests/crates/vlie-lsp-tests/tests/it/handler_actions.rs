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
    use vlie_test_mocks::TestDb;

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
