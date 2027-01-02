// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use proptest::prelude::*;
use smol_str::SmolStr;
use text_size::{TextRange, TextSize};
use vlie_core::FileId;
use vlie_diagnostics::*;
use vlie_syntax_kind::SyntaxKind;

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(start.into(), end.into())
}

/// REQ-3423: an argument's own text is never substituted again, so
/// a name containing `{1}` renders as written.
#[test]
fn message_substitutes_each_placeholder_once() {
    let d = Diagnostic::with_args(
        DiagnosticKind::InaccessibleMember,
        range(0, 1),
        ["a{1}b".into(), "private".into(), "Owner".into()],
    );
    assert!(
        d.message()
            .starts_with("'a{1}b' has private access in 'Owner'"),
        "{}",
        d.message()
    );
}

/// A check may emit only the codes it declares.
#[test]
fn a_check_emitting_its_declared_codes_passes() {
    let emitted = [Diagnostic::new(
        DiagnosticKind::JUnexpectedChar,
        range(0, 1),
    )];
    debug_assert_declared_codes("check", &[DiagnosticKind::JUnexpectedChar], &emitted);
}

/// A check emitting a code its `codes()` leave out fails a debug build.
#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "which its codes() leave out")
)]
fn a_check_emitting_an_undeclared_code_panics() {
    let emitted = [Diagnostic::new(
        DiagnosticKind::KReturnNotAllowed,
        range(0, 1),
    )];
    debug_assert_declared_codes("check", &[DiagnosticKind::JUnexpectedChar], &emitted);
}

/// A diagnostic carries the rewrite its quickfix code action applies without making it
/// part of the message.
#[test]
fn a_replacement_is_carried_beside_the_message() {
    let range = range(4, 9);
    let diagnostic = Diagnostic::with_args(
        DiagnosticKind::TemporaryObjectOnStringParse,
        range,
        ["Integer".into(), "intValue".into()],
    );
    assert_eq!(diagnostic.replacement(), None);
    let replacement = TextReplacement {
        range,
        text: "Integer.parseInt(s)".into(),
        title: "Call 'Integer.parseInt'".into(),
        names: Box::default(),
    };
    let fixed = diagnostic.clone().with_replacement(replacement.clone());
    assert_eq!(fixed.replacement(), Some(&replacement));
    assert_eq!(fixed.message(), diagnostic.message());
}

/// `{i}` in a template is the argument `i`; what is no such placeholder, or
/// has no argument, stays as written.
#[test]
fn only_a_numbered_placeholder_with_an_argument_is_filled() {
    // '{0}' in '{1}' is deprecated.
    let kind = DiagnosticKind::DeprecatedApiUse;
    let message = |args: &[&str]| {
        let args = args.iter().map(|&arg| SmolStr::from(arg));
        Diagnostic::with_args(kind, range(0, 1), args)
            .message()
            .into_owned()
    };
    let rest = kind.message().split_once("'{1}'").unwrap().1;
    assert_eq!(message(&["a", "B"]), format!("'a' in 'B'{rest}"));
    assert_eq!(message(&["a"]), format!("'a' in '{{1}}'{rest}"));
    assert_eq!(message(&["a", "B", "unused"]), format!("'a' in 'B'{rest}"));
    assert_eq!(message(&["", "{0}"]), format!("'' in '{{0}}'{rest}"));
    assert_eq!(message(&[]), kind.message());
}

/// Every template whose text holds braces that are no placeholder keeps them.
#[test]
fn a_brace_in_a_template_stays() {
    let arg = || SmolStr::from("x");
    let mut braces = 0;
    for &kind in DiagnosticKind::ALL {
        let template = kind.message();
        let message = Diagnostic::with_args(kind, range(0, 1), (0..10).map(|_| arg())).message();
        let mut expected = template.to_owned();
        for i in 0..10 {
            expected = expected.replace(&format!("{{{i}}}"), "x");
        }
        assert_eq!(message, expected, "{}", kind.code());
        braces += usize::from(expected.contains('{'));
    }
    assert!(braces > 0, "no template holds a brace of its own");
}

#[test]
fn a_constructor_sets_the_place_and_the_arguments_alone() {
    let kind = DiagnosticKind::TypeMismatch;
    let args = || ["a".into(), "b".into()];
    for (diagnostic, range, args) in [
        (Diagnostic::new(kind, range(2, 5)), range(2, 5), 0),
        (
            Diagnostic::with_args(kind, range(2, 5), args()),
            range(2, 5),
            2,
        ),
        (Diagnostic::at_point(kind, 7.into()), range(7, 7), 0),
        (Diagnostic::of_compilation(kind, args()), range(0, 0), 2),
    ] {
        assert_eq!(diagnostic.kind, kind);
        assert_eq!(diagnostic.code(), "J08001");
        assert_eq!(diagnostic.range, range);
        assert_eq!(diagnostic.args.len(), args);
        assert_eq!(diagnostic.context, None);
        // Without a context each fact is that of the range and the code.
        assert_eq!(diagnostic.suppression_offset(), range.start());
        assert_eq!(diagnostic.reported_at(), range.start());
        assert_eq!(diagnostic.checked_at(), None);
        assert_eq!(diagnostic.javac_stage(), kind.javac_stage());
        assert!(!diagnostic.before_attribution());
        assert_eq!(diagnostic.related(), []);
        assert_eq!(diagnostic.replacement(), None);
    }
}

/// A diagnostic about text points at some: only a point has an empty range.
#[test]
#[cfg_attr(debug_assertions, should_panic(expected = "J08001 has an empty range"))]
fn a_diagnostic_with_no_text_panics() {
    let _ = Diagnostic::new(DiagnosticKind::TypeMismatch, range(3, 3));
}

#[test]
#[cfg_attr(debug_assertions, should_panic(expected = "J08001 has an empty range"))]
fn a_diagnostic_with_arguments_and_no_text_panics() {
    let _ = Diagnostic::with_args(DiagnosticKind::TypeMismatch, range(3, 3), ["a".into()]);
}

/// Each builder adds its own fact and keeps those before it.
#[test]
fn the_builders_add_up() {
    let file = FileId::new(3);
    let bare = Diagnostic::new(DiagnosticKind::TypeMismatch, range(2, 5));
    let built = bare
        .clone()
        .with_expected_tokens([SyntaxKind::SEMICOLON, SyntaxKind::COMMA])
        .with_related(file, range(0, 1), "first")
        .with_related(file, range(1, 2), "second")
        .with_suppression_at(9.into())
        .with_javac_stage(JavacStage::Flow)
        .with_reported_at(3.into())
        .with_checked_at(8.into())
        .with_before_attribution();
    assert_eq!(built.suppression_offset(), TextSize::from(9));
    assert_eq!(built.javac_stage(), Some(JavacStage::Flow));
    assert_eq!(built.reported_at(), TextSize::from(3));
    assert_eq!(built.checked_at(), Some(TextSize::from(8)));
    assert!(built.before_attribution());
    let related: Vec<_> = built
        .related()
        .iter()
        .map(|r| (r.file, r.range, r.message.as_str()))
        .collect();
    assert_eq!(
        related,
        [(file, range(0, 1), "first"), (file, range(1, 2), "second")]
    );
    let context = built.context.as_ref().unwrap();
    assert_eq!(
        *context.expected_tokens,
        [SyntaxKind::SEMICOLON, SyntaxKind::COMMA]
    );
    assert_eq!(built.message(), bare.message());
    assert_ne!(built, bare);
}

/// A fact that equals the default isn't recorded, so the two ways to state it
/// compare equal and the common diagnostic stays small.
#[test]
fn a_builder_records_no_default() {
    let parser = Diagnostic::new(DiagnosticKind::JIntegerOverflow, range(2, 5));
    assert_eq!(parser.javac_stage(), Some(JavacStage::Parser));
    let same = parser
        .clone()
        .with_javac_stage(JavacStage::Parser)
        .with_reported_at(2.into());
    assert_eq!(same, parser);
    let other = parser.clone().with_javac_stage(JavacStage::Syntax);
    assert_eq!(other.javac_stage(), Some(JavacStage::Syntax));
    assert_ne!(other, parser);
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(1),
        ..ProptestConfig::with_cases(256)
    })]

    /// The message is the template's text with the arguments between it,
    /// whatever braces the arguments hold.
    #[test]
    fn prop_arguments_appear_as_written(
        kind in prop::sample::select(DiagnosticKind::ALL),
        args in prop::collection::vec(
            prop::collection::vec(
                prop::sample::select(vec!["{0}", "{1}", "{2}", "{", "}", "a"]),
                0..4,
            )
            .prop_map(|parts| parts.concat()),
            1..5,
        ),
    ) {
        let message = Diagnostic::with_args(
            kind,
            range(0, 1),
            args.iter().map(SmolStr::from),
        ).message().into_owned();
        // Text and placeholders of the template in turn.
        let mut rest = kind.message();
        let mut expected = String::new();
        while !rest.is_empty() {
            let filled = args.iter().enumerate().find_map(|(i, arg)| {
                Some((arg, rest.strip_prefix(&format!("{{{i}}}"))?))
            });
            if let Some((arg, after)) = filled {
                expected.push_str(arg);
                rest = after;
            } else {
                let next = rest.chars().next().unwrap();
                expected.push(next);
                rest = &rest[next.len_utf8()..];
            }
        }
        prop_assert_eq!(message, expected);
    }
}
