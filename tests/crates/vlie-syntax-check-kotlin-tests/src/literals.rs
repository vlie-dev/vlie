// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin;

use vlie_diagnostics::DiagnosticKind;

/// Integer verdicts recorded from the reference kotlinc, `true` for
/// `INT_LITERAL_OUT_OF_RANGE`.
#[test]
fn integer_ranges_match_kotlinc() {
    let cases = [
        ("42", false),
        ("99999999999999", false),
        ("9223372036854775807L", false),
        ("9223372036854775808", true),
        ("-9223372036854775808L", true),
        ("0xFFFFFFFF", false),
        ("0x7FFFFFFFFFFFFFFF", false),
        ("0x8000000000000000L", true),
        ("0xFFFFFFFFFFFFFFFF", true),
        ("0b10000000000000000000000000000000", false),
        ("10uL", false),
        ("4294967296u", false),
        ("18446744073709551615u", false),
        ("18446744073709551616u", true),
        ("0xFFFFFFFFFFFFFFFFu", false),
        ("0x10000000000000000uL", true),
    ];
    for (literal, overflows) in cases {
        let diags = check_kotlin(&format!("val x = {literal}"), "KIntegerOverflow");
        let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
        let expected: &[_] = if overflows {
            &[DiagnosticKind::KIntegerOverflow]
        } else {
            &[]
        };
        assert_eq!(kinds, expected, "input: {literal}");
    }
}

#[test]
fn malformed_radix_literals_do_not_also_report_overflow() {
    use rowan::GreenNodeBuilder;
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax::parser::SyntaxNode;
    use vlie_syntax_check_kotlin::all_checks;
    use vlie_syntax_kind::SyntaxKind;

    let check = all_checks()
        .iter()
        .find(|check| check.name() == "KIntegerOverflow")
        .expect("registered integer overflow check");
    for (literal, overflows) in [
        ("0x", false),
        ("0X___", false),
        ("0b", false),
        ("0B___", false),
        ("0b102", false),
        ("0x7FFFFFFFFFFFFFFF", false),
        ("0x8000000000000000", true),
    ] {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(rowan::SyntaxKind(SyntaxKind::KT_LITERAL_EXPR as u16));
        builder.token(rowan::SyntaxKind(SyntaxKind::INT_LITERAL as u16), literal);
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let diagnostics = run_checks(
            &root,
            &ParentMap::build(&root),
            FileId::new(0),
            Language::Kotlin,
            std::slice::from_ref(check),
            TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), usize::from(overflows), "{literal}");
        if overflows {
            assert_eq!(diagnostics[0].kind, DiagnosticKind::KIntegerOverflow);
            assert_eq!(&literal[diagnostics[0].range], literal);
        }
    }
}
