// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_analysis_compilation::external::{CAPTURED_KINDS, captured_kind, file_diagnostics};
use vlie_core::ContentHash;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{ExternalDiagnostic, Producer};

#[test]
fn file_diagnostics_skips_kotlin_files() {
    let source = "class Target\n";
    let (mut db, file) = vlie_salsa::TestDb::single_kotlin(source);
    db.seal_workspace();
    let entry = ExternalDiagnostic {
        key: SmolStr::new("compiler.err.proc.messager"),
        error: true,
        message: SmolStr::new("bad"),
        position: Some(vlie_salsa::ExternalPosition {
            file: file.file_id(db.db()),
            line: 1,
            column: 7,
            offset_utf16: None,
            text_hash: ContentHash::of(source),
        }),
        module: None,
        producer: Producer::BuildJavac { processor: None },
        provenance: SmolStr::new("from javac"),
    };
    let input =
        vlie_salsa::ExternalDiagnostics::new(db.db_mut(), vec![entry].into(), Arc::default());
    db.db_mut().set_external_diagnostics(input);
    assert!(file_diagnostics(db.db(), file).is_empty());
}

#[test]
fn only_a_key_a_running_processor_produces_has_a_captured_code() {
    assert_eq!(
        captured_kind("compiler.err.proc.messager", true),
        Some(DiagnosticKind::ProcessorError)
    );
    assert_eq!(
        captured_kind("compiler.warn.proc.messager", false),
        Some(DiagnosticKind::ProcessorWarning)
    );
    assert_eq!(captured_kind("compiler.err.cant.resolve", true), None);
    for &kind in CAPTURED_KINDS {
        assert!(matches!(
            kind.counterpart(),
            vlie_diagnostics::Counterpart::Javac(_)
        ));
    }
}

fn reported_offset(text: &str, line: u32, column: u32, offset_utf16: Option<u32>) -> Option<usize> {
    let (mut db, file) = vlie_salsa::TestDb::single_java(text);
    db.seal_workspace();
    let entry = ExternalDiagnostic {
        key: "compiler.err.proc.messager".into(),
        error: true,
        message: "bad".into(),
        position: Some(vlie_salsa::ExternalPosition {
            file: file.file_id(db.db()),
            line,
            column,
            offset_utf16,
            text_hash: ContentHash::of(text),
        }),
        module: None,
        producer: Producer::BuildJavac { processor: None },
        provenance: "sync".into(),
    };
    let input = vlie_salsa::ExternalDiagnostics::new(db.db(), vec![entry].into(), Arc::default());
    db.db_mut().set_external_diagnostics(input);
    let diagnostics = file_diagnostics(db.db(), file);
    assert!(diagnostics.len() <= 1);
    diagnostics.first().map(|d| usize::from(d.range.start()))
}

#[test]
fn a_position_is_read_by_its_utf16_index_or_its_line_and_column() {
    let text = "class A {\n\tint é = 1; int x;\n}\n";
    let at = |line, column, offset_utf16| reported_offset(text, line, column, offset_utf16);
    let x = text.find("x;").unwrap();
    // `é` is one UTF-16 unit and two bytes.
    assert_eq!(at(2, 99, Some(x as u32 - 1)), Some(x));
    // javac counts the column after a tab from the next multiple of 8.
    assert_eq!(at(2, 9, None), Some(text.find("int").unwrap()));
    assert_eq!(at(9, 1, None), None);
}

#[test]
fn column_past_line_end_clamps_to_same_line() {
    let text = "line1\nline2\n";
    assert_eq!(reported_offset(text, 1, 99, None), Some("line1".len()));
}
