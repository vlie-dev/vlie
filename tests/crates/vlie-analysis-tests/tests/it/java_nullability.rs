// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_gold::GoldWriter;

/// The same Java declaration and Kotlin use as the recorded bytecode gold,
/// with the Java API loaded from source and the annotations from its library.
#[test]
fn explicit_unknown_nullability_overrides_source_parameter_defaults() {
    const FIXTURE: &str = "NullForNonNullType_jsr305-unknown-default.kt";
    let source = include_str!(
        "../../../../../tests/diagnostics/kotlin/12-nullability/NullForNonNullType_jsr305-unknown-default.kt"
    )
    .replace("file: classpath/lib/binary/Api.java", "file: binary/Api.java");
    let writer = GoldWriter::new(&source, FIXTURE, Language::Kotlin);
    let file = writer.primary_file();
    let use_text = &writer.files().last().unwrap().content;
    let start = use_text.find("bin.strict(null)").unwrap() + "bin.strict(".len();
    let diagnostics = vlie_analysis::all_diagnostics(writer.test_db().db(), file);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic.kind, DiagnosticKind::KNullForNonNullType);
    assert_eq!(usize::from(diagnostic.range.start()), start);
    assert_eq!(usize::from(diagnostic.range.end()), start + "null".len());
}
