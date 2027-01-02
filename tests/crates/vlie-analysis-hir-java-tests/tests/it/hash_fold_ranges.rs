// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_hir_java::java::library_calls::hash_fold::declaration_start;

#[test]
fn declaration_start_handles_multibyte_utf8_punctuation_before_int() {
    let source = "class C {\n    int a, b;\n    public int hashCode() {\n        // note —\n        int result = 1;\n        result = 31 * result + a;\n        result = 31 * result + b;\n        return result;\n    }\n}\n";
    let declarator = rowan::TextSize::try_from(source.find("result = 1").unwrap()).unwrap();
    // Multi-byte punctuation before `int` must not panic on a char boundary;
    // the comment preceding the declaration is not a `{`/`;` boundary so
    // `declaration_start` declines to rewrite.
    assert!(declaration_start(source, declarator).is_none());
}

#[test]
fn declaration_start_includes_supported_modifiers_and_rejects_bad_offsets() {
    for (before, expected) in [
        ("{ final int ", Some(2)),
        ("; var ", Some(2)),
        ("} int ", Some(2)),
        ("{ @A int ", None),
        ("/* note */ int ", None),
    ] {
        let source = format!("{before}value = 1;");
        let declarator = rowan::TextSize::try_from(before.len()).unwrap();
        assert_eq!(
            declaration_start(&source, declarator).map(u32::from),
            expected,
            "{source}"
        );
    }
    let source = "{ int value = 1; }";
    assert!(declaration_start(source, rowan::TextSize::from(100)).is_none());
}
