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
