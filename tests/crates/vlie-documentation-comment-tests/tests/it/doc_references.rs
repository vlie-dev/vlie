// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_documentation_comment::{DocNode, parse};

#[test]
fn tokens_in_long_unicode_reference_keep_character_offsets() {
    let written = "é.".repeat(4096) + "名";
    let source = format!("/** {{@link {written}/C}} */");
    let doc = parse(&source).unwrap();
    assert!(doc.problems.is_empty(), "{:?}", doc.problems);
    let [DocNode::InlineTag(tag)] = doc.main_description.as_slice() else {
        panic!("expected tag");
    };
    let reference = tag.reference.as_ref().unwrap();
    assert_eq!(reference.module.as_deref(), Some(written.as_str()));
    let range = reference.module_range.unwrap();
    assert_eq!(
        &source[usize::from(range.start())..usize::from(range.end())],
        written
    );
    assert_eq!(reference.type_text.as_deref(), Some("C"));
}

#[test]
fn module_name_errors_report_character_offsets() {
    for (name, kind, offset) in [
        ("", DiagnosticKind::DocRefSyntaxError, 0),
        ("é.", DiagnosticKind::DocRefSyntaxError, 2),
        (".é", DiagnosticKind::DocRefUnexpectedInput, 0),
        ("é..x", DiagnosticKind::DocRefUnexpectedInput, 1),
        ("é.class", DiagnosticKind::DocRefUnexpectedInput, 2),
    ] {
        let source = format!("/** {{@link {name}/C}} */");
        let parsed = parse(&source).unwrap();
        assert_eq!(parsed.problems.len(), 1, "{source}: {:?}", parsed.problems);
        assert_eq!(parsed.problems[0].kind, kind, "{source}");
        let byte = name.chars().take(offset).map(char::len_utf8).sum::<usize>();
        assert_eq!(
            usize::from(parsed.problems[0].range.start()),
            "/** {@link ".len() + byte,
            "{source}"
        );
    }
}

#[test]
fn reference_modes_and_parameter_errors_preserve_diagnostics() {
    use DiagnosticKind::*;
    for (tag, kind) in [
        ("{@value C##section}", DocRefUnexpectedInput),
        ("@throws C(int)", DocRefUnexpectedInput),
        ("{@link C#class}", DocRefUnexpectedInput),
        ("{@link C#this}", DocRefSyntaxError),
        ("{@link C#method(int x extra)}", DocRefUnexpectedInput),
        ("{@link C#method(int[)}", DocRefSyntaxError),
        ("{@link C#method(@A int)}", DocRefAnnotationsNotAllowed),
        ("{@link C#method(int)extra}", DocRefBadParens),
        ("{@link C#method(int}", DocUnterminatedSignature),
        ("{@link C#}", DocRefSyntaxError),
    ] {
        let doc = parse(&format!("/** {tag} */")).unwrap();
        assert_eq!(
            doc.problems.iter().map(|p| p.kind).collect::<Vec<_>>(),
            [kind],
            "{tag}"
        );
    }
    let doc = parse("/** {@value MAX} */").unwrap();
    assert!(doc.problems.is_empty());
    let [DocNode::InlineTag(tag)] = doc.main_description.as_slice() else {
        panic!("expected tag");
    };
    assert_eq!(
        tag.reference.as_ref().unwrap().member.as_deref(),
        Some("MAX")
    );
}

#[test]
fn parameter_and_qualifier_combinations_retain_component_ranges() {
    for qualifier in ["C", "pkg.C", "m/pkg.C", "é.名/C"] {
        for (parameters, expected_types, expected_names) in [
            ("", &[][..], &[][..]),
            ("int", &["int"][..], &[None][..]),
            (
                "int i, String[] values",
                &["int", "String[]"][..],
                &[Some("i"), Some("values")][..],
            ),
            (
                "java.util.List<String> a, Object... rest",
                &["java.util.List<String>", "Object..."][..],
                &[Some("a"), Some("rest")][..],
            ),
        ] {
            let source = format!("/** {{@link {qualifier}#m({parameters})}} */");
            let comment = parse(&source).unwrap();
            assert!(
                comment.problems.is_empty(),
                "{source}: {:?}",
                comment.problems
            );
            let [DocNode::InlineTag(tag)] = comment.main_description.as_slice() else {
                panic!("expected tag");
            };
            let reference = tag.reference.as_ref().unwrap();
            assert_eq!(reference.member.as_deref(), Some("m"));
            let slice = |range: rowan::TextRange| {
                &source[usize::from(range.start())..usize::from(range.end())]
            };
            assert_eq!(slice(reference.member_range.unwrap()), "m");
            let params = reference.params.as_ref().unwrap();
            assert_eq!(params.len(), expected_types.len());
            for ((param, expected_type), expected_name) in
                params.iter().zip(expected_types).zip(expected_names)
            {
                assert_eq!(param.type_text.as_str(), *expected_type);
                assert_eq!(slice(param.type_range), *expected_type);
                assert_eq!(param.name.as_deref(), *expected_name);
                assert_eq!(param.name_range.map(slice), *expected_name);
            }
        }
    }
}
