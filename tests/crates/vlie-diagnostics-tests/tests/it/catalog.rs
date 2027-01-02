// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use vlie_diagnostics::*;

use crate::mm;

#[test]
fn category_derived_from_code_mm_digits() {
    assert_eq!(
        DiagnosticKind::JUnexpectedChar.category(),
        Category::Lexical
    );
    assert_eq!(
        DiagnosticKind::KUnterminatedString.category(),
        Category::Lexical
    );
    assert_eq!(
        DiagnosticKind::JUndefinedLabel.category(),
        Category::Resolution
    );
    assert_eq!(
        DiagnosticKind::UnresolvedImport.category(),
        Category::ImportsAndPackages
    );
    assert_eq!(
        DiagnosticKind::TypeMismatch.category(),
        Category::TypeCompatibility
    );
}

/// REQ-3417: a descriptor names its compiler counterpart, or says it has none.
#[test]
fn descriptor_names_its_compiler_counterpart() {
    assert_eq!(
        DiagnosticKind::KPlatformTypeCoercion.counterpart(),
        Counterpart::VlieOnly
    );
    assert_eq!(
        DiagnosticKind::KNullableTypeMultiple.counterpart(),
        Counterpart::Kotlinc(&["REDUNDANT_NULLABLE"])
    );
}

/// Every kind maps to a distinct code, so a copy-pasted descriptor shows up as
/// a duplicate code.
#[test]
fn all_kinds_have_distinct_codes() {
    let codes: BTreeSet<&str> = DiagnosticKind::ALL.iter().map(|k| k.code()).collect();
    assert_eq!(
        codes.len(),
        DiagnosticKind::ALL.len(),
        "two descriptors share a code"
    );
}

/// The list is the catalog's denominator, so an empty or truncated one would
/// quietly overstate corpus coverage.
#[test]
fn all_is_populated() {
    assert!(
        DiagnosticKind::ALL.len() > 500,
        "the catalog has hundreds of codes; ALL has {}",
        DiagnosticKind::ALL.len()
    );
}

fn language_of(kind: DiagnosticKind) -> vlie_core::Language {
    match &kind.code()[..1] {
        "J" => vlie_core::Language::Java,
        "K" => vlie_core::Language::Kotlin,
        other => unreachable!("code {} has language letter {other}", kind.code()),
    }
}

/// ADR-0399: a number one language lacks stays unused in it.
#[test]
fn every_descriptor_sits_in_a_theme_of_its_language() {
    // The internal band reports Vlie's own failures and belongs to no theme.
    for &kind in DiagnosticKind::ALL
        .iter()
        .filter(|k| k.category() != Category::Internal)
    {
        assert!(
            kind.category().languages().contains(&language_of(kind)),
            "{} sits in {:?}, which has no {:?} diagnostics",
            kind.code(),
            kind.category(),
            language_of(kind)
        );
    }
}

/// The counterpart decides the theme kind: a compiler mirror sits below
/// theme 40 and a diagnostic no compiler reports sits at 40 or above. The
/// exceptions are the compilation advisories: extension failure and missing
/// classpath or platform configuration (REQ-1448, REQ-7514), and the stale
/// project-model notice (REQ-1132).
#[test]
fn the_counterpart_decides_the_theme_kind() {
    for &kind in DiagnosticKind::ALL
        .iter()
        .filter(|k| k.category() != Category::Internal)
        .filter(|&&k| {
            !matches!(
                k,
                DiagnosticKind::ExtensionFailed
                    | DiagnosticKind::IncompleteClasspath
                    | DiagnosticKind::MissingPlatformLibrary
                    | DiagnosticKind::ProjectModelStale
            )
        })
    {
        let expected = match kind.counterpart() {
            Counterpart::Javac(_) | Counterpart::Kotlinc(_) => false,
            Counterpart::VlieOnly => true,
        };
        assert_eq!(
            mm(&kind.category()).unwrap() >= 40,
            expected,
            "{} has counterpart {:?} but sits in {:?}",
            kind.code(),
            kind.counterpart(),
            kind.category()
        );
    }
}

/// A code has three digits for its number within a theme, so a theme holds at
/// most 999 codes per language.
#[test]
fn theme_sizes_stay_within_bounds() {
    let mut sizes: BTreeMap<(&str, u8), usize> = BTreeMap::new();
    for &kind in DiagnosticKind::ALL
        .iter()
        .filter(|k| k.category() != Category::Internal)
    {
        let mm = mm(&kind.category()).unwrap();
        *sizes.entry((&kind.code()[..1], mm)).or_default() += 1;
    }
    for ((lang, mm), size) in sizes {
        assert!(size <= 999, "{lang}{mm:02} holds {size} codes");
    }
}

/// REQ-9205: a message template states its condition itself, so the codes of
/// distinct conditions stay distinct. A placeholder after a colon would carry
/// the condition as free text, which only a template that forwards the detail
/// of an underlying failure (a class file javac can't read, a rejected
/// compiler option, a generated class file, an annotation-processor service
/// file, a failed extension, an internal failure) may do.
#[test]
fn no_message_template_selects_its_condition_with_free_text() {
    const FORWARDS_FAILURE_DETAIL: [&str; 7] = [
        "J06009", "J33010", "J33047", "J33053", "J33058", "J90001", "K90001",
    ];
    let mut offenders = Vec::new();
    for kind in DiagnosticKind::ALL {
        let template = kind.message();
        let after_colon = (0..10).any(|n| template.contains(&format!(": {{{n}}}")));
        if after_colon && !FORWARDS_FAILURE_DETAIL.contains(&kind.code()) {
            offenders.push(format!("{} {template:?}", kind.code()));
        }
    }
    assert!(
        offenders.is_empty(),
        "these codes carry their condition in a placeholder:\n{}",
        offenders.join("\n")
    );
}

/// REQ-3421: a diagnostic marking code a user can delete fades it, and one
/// about a live construct carries no tag.
#[test]
fn unnecessary_code_is_tagged() {
    assert_eq!(
        DiagnosticKind::UnreachableStatement.tag(),
        Some(DiagnosticTag::Unnecessary)
    );
    assert_eq!(
        DiagnosticKind::KRedundantProjection.tag(),
        Some(DiagnosticTag::Unnecessary)
    );
    assert_eq!(DiagnosticKind::TypeMismatch.tag(), None);
}

#[test]
fn from_code_round_trips_every_builtin_kind() {
    for &kind in DiagnosticKind::ALL {
        assert_eq!(DiagnosticKind::from_code(kind.code()), Some(kind));
    }
    assert_eq!(DiagnosticKind::from_code("EXT001"), None);
    assert_eq!(DiagnosticKind::from_code("my-ext/rule"), None);
    assert_eq!(DiagnosticKind::from_code(""), None);
}

#[test]
fn builtin_param_schemas_have_unique_non_reserved_names() {
    for &kind in DiagnosticKind::ALL {
        let mut seen = BTreeSet::new();
        for spec in kind.params() {
            assert!(
                !spec.name.is_empty(),
                "{} has empty param name",
                kind.code()
            );
            assert_ne!(
                spec.name,
                "level",
                "{} declares reserved param name 'level'",
                kind.code()
            );
            assert!(
                seen.insert(spec.name),
                "{} declares duplicate param {:?}",
                kind.code(),
                spec.name
            );
        }
    }
}

#[test]
fn rule_param_value_accessors() {
    let b = RuleParamValue::Bool(true);
    let i = RuleParamValue::Int(120);
    let s = RuleParamValue::String("^[A-Z]+$".into());
    let l = RuleParamValue::List(vec!["public".into(), "static".into()].into_boxed_slice());

    assert_eq!(b.param_type(), RuleParamType::Bool);
    assert_eq!(b.as_bool(), Some(true));
    assert_eq!(b.as_int(), None);

    assert_eq!(i.param_type(), RuleParamType::Int);
    assert_eq!(i.as_int(), Some(120));
    assert_eq!(i.as_str(), None);

    assert_eq!(s.param_type(), RuleParamType::String);
    assert_eq!(s.as_str(), Some("^[A-Z]+$"));
    assert_eq!(s.as_list(), None);

    assert_eq!(l.param_type(), RuleParamType::List);
    assert_eq!(l.as_list().map(|v| v.len()), Some(2));
    assert_eq!(l.as_bool(), None);

    assert_eq!(RuleParamType::Bool.to_string(), "boolean");
    assert_eq!(RuleParamType::Int.to_string(), "integer");
    assert_eq!(RuleParamType::String.to_string(), "string");
    assert_eq!(RuleParamType::List.to_string(), "list of strings");
}

/// A kind's name is its variant identifier, which the descriptor table derives
/// rather than stores.
#[test]
fn name_is_the_variant_identifier() {
    assert_eq!(DiagnosticKind::JUnexpectedChar.name(), "JUnexpectedChar");
    assert_eq!(
        DiagnosticKind::KReturnNotAllowed.name(),
        "KReturnNotAllowed"
    );
}

/// Criterion 1, REQ-3415, REQ-3417: every descriptor states its code, name,
/// message, theme, level, default state, configurability, language and
/// compiler counterpart in its one entry. A counterpart names at least one
/// compiler key, bare of javac's `compiler.err.`/`compiler.warn.` prefixes, or
/// says the compiler has none, and a Java descriptor names only javac keys and
/// a Kotlin one only kotlinc names.
#[test]
fn every_descriptor_states_every_field() {
    let code_shape = |code: &str| {
        code.len() == 6
            && matches!(&code[..1], "J" | "K")
            && code[1..].bytes().all(|b| b.is_ascii_digit())
    };
    for &kind in DiagnosticKind::ALL {
        assert!(
            code_shape(kind.code()),
            "{} is no [JK]NNNNN code",
            kind.code()
        );
        assert!(!kind.name().is_empty(), "{} has no name", kind.code());
        assert!(!kind.message().is_empty(), "{} has no message", kind.code());
        let _theme = kind.category();
        let _level = kind.level_rule();
        let _default = kind.enabled_by_default();
        let _configurable = kind.configurable();
        match (kind.language(), kind.counterpart()) {
            (_, Counterpart::VlieOnly) => {}
            (vlie_core::Language::Java, Counterpart::Javac(keys)) => {
                assert!(!keys.is_empty(), "{} names no javac key", kind.code());
                for key in keys {
                    assert!(
                        !key.is_empty() && !key.starts_with("compiler."),
                        "{} names the javac key {key:?}",
                        kind.code()
                    );
                }
            }
            (vlie_core::Language::Kotlin, Counterpart::Kotlinc(names)) => {
                assert!(!names.is_empty(), "{} names no kotlinc name", kind.code());
                for name in names {
                    assert!(
                        !name.is_empty()
                            && name
                                .bytes()
                                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'),
                        "{} names the kotlinc diagnostic {name:?}",
                        kind.code()
                    );
                }
            }
            (language, counterpart) => panic!(
                "{} is a {language:?} diagnostic with counterpart {counterpart:?}",
                kind.code()
            ),
        }
    }
}

/// REQ-7710: a Kotlin descriptor names K2's diagnostics, never the K1 names
/// K2 retired or folded into others.
#[test]
fn kotlin_counterparts_name_no_retired_k1_diagnostic() {
    const RETIRED: &[&str] = &[
        "IMPORT_FROM_SINGLETON",
        "PACKAGE_OR_CLASSIFIER_REDECLARATION",
        "STAR_PROJECTION_NOT_ALLOWED",
        "CONSTANT_EXPECTED_TYPE_MISMATCH",
        "NON_EXHAUSTIVE_WHEN_STATEMENT",
    ];
    for &kind in DiagnosticKind::ALL {
        if let Counterpart::Kotlinc(names) = kind.counterpart() {
            for name in names {
                assert!(
                    !RETIRED.contains(name) && !name.starts_with("TYPE_INFERENCE_"),
                    "{} names the retired K1 diagnostic {name}",
                    kind.code()
                );
            }
        }
    }
}

#[test]
fn j14006_is_named_record_instance_field() {
    let kind = DiagnosticKind::RecordInstanceField;
    assert_eq!(kind.code(), "J14006");
    assert_eq!(kind.name(), "RecordInstanceField");
    assert_eq!(kind.default_severity(), Severity::Error);
    assert_eq!(
        kind.message(),
        "field declarations in records cannot declare instance fields"
    );
}

/// REQ-3416, REQ-9202: the assigned theme is determined by the code, and
/// a different current theme leaves the same code in place.
#[test]
fn changing_a_theme_preserves_the_assigned_code() {
    for &kind in DiagnosticKind::ALL {
        let digits: u8 = kind.code()[1..3].parse().unwrap();
        let expected = (digits < 90).then_some(digits);
        let assigned = DiagnosticIdentity::assigned(kind.code());
        assert_eq!(mm(&assigned.clone().theme()), expected, "{}", kind.code());
        assert_eq!(
            assigned.clone().theme() == Category::Internal,
            expected.is_none(),
            "{}",
            kind.code()
        );
        let current = kind.identity();
        assert_eq!(current.code(), kind.code());
        assert_eq!(current.theme(), kind.category());
        assert_eq!(DiagnosticKind::from_code(assigned.code()), Some(kind));
        let changed = assigned.with_theme(Category::Design);
        assert_eq!(changed.code(), kind.code());
        assert_eq!(DiagnosticKind::from_code(changed.code()), Some(kind));
        assert_eq!(changed.theme(), Category::Design);
    }
}

/// REQ-3416: the level, the default state and the gate of a diagnostic are
/// fields of their own, so codes of one theme differ in them and a code whose
/// level a feature decides keeps its identity at both levels.
#[test]
fn the_level_of_a_diagnostic_is_no_part_of_its_code() {
    let (warning, hint) = (
        DiagnosticKind::OptionalAsFieldOrParameterType,
        DiagnosticKind::MutableStaticFinalCollection,
    );
    assert_ne!(warning.level_rule(), hint.level_rule());
    assert_eq!(warning.category(), hint.category());
    assert_eq!(warning.code()[..3], hint.code()[..3]);

    let gated = DiagnosticKind::KWrappedLhsInAssignment;
    assert_ne!(gated.level(|_| false), gated.level(|_| true));
    assert_eq!(gated.code(), "K01066");
    assert_eq!(gated.category(), Category::Syntax);
    assert_eq!(DiagnosticKind::from_code("K01066"), Some(gated));
}

/// Two descriptors may share a compiler key, since Vlie's codes are finer. One
/// descriptor that names a key twice is a copying mistake.
#[test]
fn no_descriptor_names_a_compiler_key_twice() {
    for &kind in DiagnosticKind::ALL {
        let keys = match kind.counterpart() {
            Counterpart::VlieOnly => &[],
            Counterpart::Javac(keys) | Counterpart::Kotlinc(keys) => keys,
        };
        let distinct: BTreeSet<_> = keys.iter().collect();
        assert_eq!(distinct.len(), keys.len(), "{}: {keys:?}", kind.code());
        for key in keys {
            let narrowed = key.contains(['(', '[', ')', ']']);
            let closed = (key.contains('(') && key.ends_with(')') && !key.contains(['[', ']']))
                || (key.contains('[') && key.ends_with(']') && !key.contains(['(', ')']));
            assert!(!narrowed || closed, "{}: {key}", kind.code());
        }
    }
}

/// A stage decides what a failed javac parse keeps, so only a Java diagnostic
/// that javac reports names one.
#[test]
fn only_a_javac_diagnostic_names_a_javac_stage() {
    for &kind in DiagnosticKind::ALL {
        if kind.javac_stage().is_some() {
            assert!(
                matches!(kind.counterpart(), Counterpart::Javac(_)),
                "{}",
                kind.code()
            );
        }
    }
    for (kind, stage) in [
        (DiagnosticKind::JIllegalDot, JavacStage::Lexer),
        (DiagnosticKind::JIntegerOverflow, JavacStage::Parser),
        (DiagnosticKind::JNotAStatement, JavacStage::Syntax),
        (DiagnosticKind::JPatternExpected, JavacStage::Attribution),
        (DiagnosticKind::UnreportedCheckedException, JavacStage::Flow),
        (DiagnosticKind::CyclicRequires, JavacStage::Modules),
        (DiagnosticKind::SourceTargetConflict, JavacStage::Options),
    ] {
        assert_eq!(kind.javac_stage(), Some(stage), "{}", kind.code());
    }
    assert_eq!(DiagnosticKind::TypeMismatch.javac_stage(), None);
}

/// REQ-3432: a deprecation warning strikes its code through.
#[test]
fn a_deprecated_use_is_tagged() {
    assert_eq!(
        DiagnosticKind::DeprecatedApiUse.tag(),
        Some(DiagnosticTag::Deprecated)
    );
}
