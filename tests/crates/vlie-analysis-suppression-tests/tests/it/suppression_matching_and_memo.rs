// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_analysis_suppression::suppression::{
    Suppression, SuppressionSource, is_suppressed, set_memo_capacity, silenced_at, suppressions,
};
use vlie_core::Language;
use vlie_diagnostics::{Counterpart, Diagnostic, DiagnosticKind, Severity, SuppressionTool};
use vlie_salsa::TestDb;

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(TextSize::from(start), TextSize::from(end))
}

fn suppression(start: u32, end: u32, source: SuppressionSource, names: &[&str]) -> Suppression {
    Suppression {
        scope: range(start, end),
        names: names.iter().copied().map(SmolStr::new).collect(),
        source,
    }
}

fn silences(
    source: SuppressionSource,
    names: &[&str],
    kind: DiagnosticKind,
    base: Severity,
) -> bool {
    suppression(0, 10, source, names).silences(kind, base)
}

fn names_of(suppression: &Suppression) -> Vec<&str> {
    suppression.names.iter().map(SmolStr::as_str).collect()
}

#[test]
fn java_source_silences_codes_lint_categories_aliases_doclint_and_all() {
    use DiagnosticKind as DK;
    use SuppressionSource::Java;

    assert!(silences(
        Java,
        &["rawtypes"],
        DK::RawTypeUse,
        Severity::Warning
    ));
    assert!(!silences(
        Java,
        &["rawtypes"],
        DK::UncheckedCast,
        Severity::Warning
    ));
    assert!(silences(
        Java,
        &["J09010"],
        DK::RawTypeUse,
        Severity::Warning
    ));

    // `synchronization` is an alias for javac's `identity` lint category.
    assert!(silences(
        Java,
        &["identity"],
        DK::SynchronizedOnValueBasedClass,
        Severity::Warning
    ));
    assert!(silences(
        Java,
        &["synchronization"],
        DK::SynchronizedOnValueBasedClass,
        Severity::Warning
    ));

    // `text-blocks` and `always` lint categories are excluded, while Vlie codes still work.
    assert!(!silences(
        Java,
        &["text-blocks"],
        DK::TrailingWhitespaceInTextBlock,
        Severity::Warning
    ));
    assert!(silences(
        Java,
        &["J00031"],
        DK::TrailingWhitespaceInTextBlock,
        Severity::Warning
    ));
    assert!(!silences(
        Java,
        &["always"],
        DK::UnreachableCatch,
        Severity::Warning
    ));
    assert!(silences(
        Java,
        &["J23006"],
        DK::UnreachableCatch,
        Severity::Warning
    ));

    // Doclint groups silence warnings only; `-Xdoclint` codes are configurable even at Error.
    for name in ["doclint", "doclint:missing", "doclint:syntax,missing"] {
        assert!(silences(
            Java,
            &[name],
            DK::DocMissingComment,
            Severity::Warning
        ));
    }
    assert!(!silences(
        Java,
        &["doclint:reference"],
        DK::DocMissingComment,
        Severity::Warning
    ));
    assert!(silences(
        Java,
        &["J28001"],
        DK::DocBadEntity,
        Severity::Error
    ));
    assert!(!silences(
        Java,
        &["doclint:syntax"],
        DK::DocBadEntity,
        Severity::Error
    ));
    assert!(silences(
        Java,
        &["doclint:syntax"],
        DK::DocBadEntity,
        Severity::Warning
    ));

    // `"all"` silences configurable `vlie_only` checks and leaves javac warnings visible.
    assert!(silences(
        Java,
        &["all"],
        DK::UnusedImport,
        Severity::Information
    ));
    assert!(silences(
        Java,
        &["all"],
        DK::UnusedLocalVariable,
        Severity::Warning
    ));
    assert!(!silences(Java, &["all"], DK::RawTypeUse, Severity::Warning));
    assert!(!silences(
        Java,
        &["all"],
        DK::DeprecatedApiUse,
        Severity::Warning
    ));

    // Declared foreign-tool names in `@SuppressWarnings`.
    for (name, kind) in [
        ("UnusedVariable", DK::UnusedLocalVariable),
        ("PMD", DK::UnusedLocalVariable),
        ("PMD.UnusedLocalVariable", DK::UnusedLocalVariable),
        ("DLS_DEAD_LOCAL_STORE", DK::DeadStore),
        ("DLS", DK::DeadStore),
        ("java:S1481", DK::UnusedLocalVariable),
        ("squid:S1481", DK::UnusedLocalVariable),
        ("static-access", DK::StaticAccessThroughInstance),
    ] {
        assert!(
            silences(Java, &[name], kind, Severity::Warning),
            "expected Java @SuppressWarnings({name:?}) to silence {kind:?}",
        );
    }

    // Multi-name suppression matches if any entry matches; empty Java names silence nothing.
    assert!(silences(
        Java,
        &["unrelated", "rawtypes"],
        DK::RawTypeUse,
        Severity::Warning
    ));
    assert!(!silences(Java, &[], DK::RawTypeUse, Severity::Warning));
    assert!(!silences(
        Java,
        &[],
        DK::UnusedImport,
        Severity::Information
    ));
}

#[test]
fn kotlin_source_silences_kotlinc_names_case_insensitively_severity_names_and_errors() {
    use DiagnosticKind as DK;
    use SuppressionSource::Kotlin;

    for name in [
        "UNUSED_VARIABLE",
        "unused_variable",
        "Unused_Variable",
        "K29001",
    ] {
        assert!(silences(
            Kotlin,
            &[name],
            DK::KUnusedVariable,
            Severity::Warning
        ));
    }
    assert!(!silences(
        Kotlin,
        &["k29001"],
        DK::KUnusedVariable,
        Severity::Warning
    ));

    // Case-sensitive kotlinc severity names `"warnings"` and `"infos"`.
    assert!(silences(
        Kotlin,
        &["warnings"],
        DK::KUnusedVariable,
        Severity::Warning
    ));
    assert!(silences(
        Kotlin,
        &["warnings"],
        DK::KDivisionByZero,
        Severity::Warning
    ));
    assert!(!silences(
        Kotlin,
        &["warnings"],
        DK::KUnusedVariable,
        Severity::Information
    ));
    assert!(!silences(
        Kotlin,
        &["WARNINGS"],
        DK::KUnusedVariable,
        Severity::Warning
    ));
    assert!(silences(
        Kotlin,
        &["infos"],
        DK::KUnusedVariable,
        Severity::Information
    ));
    assert!(!silences(
        Kotlin,
        &["infos"],
        DK::KUnusedVariable,
        Severity::Warning
    ));
    assert!(!silences(
        Kotlin,
        &["warnings"],
        DK::KUnusedImport,
        Severity::Warning
    ));
    assert!(!silences(
        Kotlin,
        &["infos"],
        DK::KUnusedImport,
        Severity::Information
    ));

    // `"all"` silences configurable `vlie_only` checks only, never kotlinc warnings.
    assert!(silences(
        Kotlin,
        &["all"],
        DK::KUnusedImport,
        Severity::Information
    ));
    assert!(silences(
        Kotlin,
        &["all"],
        DK::KPlatformTypeCoercion,
        Severity::Warning
    ));
    assert!(!silences(
        Kotlin,
        &["all"],
        DK::KUnusedVariable,
        Severity::Warning
    ));

    for name in [
        "detekt:style:UnusedImport",
        "UnusedImport",
        "detekt:UnusedImport",
        "detekt.UnusedImport",
        "ktlint:standard:no-unused-imports",
        "UNUSED_IMPORT",
        "diktat",
        "kotlin:S1128",
        "unused",
    ] {
        assert!(
            silences(Kotlin, &[name], DK::KUnusedImport, Severity::Information),
            "expected Kotlin @Suppress({name:?}) to silence KUnusedImport",
        );
    }
    assert!(!silences(
        Kotlin,
        &["detekt:naming:UnusedImport"],
        DK::KUnusedImport,
        Severity::Information,
    ));

    for name in [
        "nullness",
        "nullness:assignment",
        "NullAway",
        "UnknownNullness",
    ] {
        assert!(silences(
            Kotlin,
            &[name],
            DK::KPlatformTypeCoercion,
            Severity::Warning
        ));
    }

    // Kotlinc suppressible front-end errors answer to their kotlinc names alone.
    for (kind, kotlinc_name, lower_name) in [
        (
            DK::KInvisibleReference,
            "INVISIBLE_REFERENCE",
            "invisible_reference",
        ),
        (DK::KInvisibleSetter, "INVISIBLE_SETTER", "invisible_setter"),
        (
            DK::KInaccessibleType,
            "INVISIBLE_REFERENCE",
            "invisible_reference",
        ),
        (
            DK::KAbstractMemberNotImplemented,
            "ABSTRACT_MEMBER_NOT_IMPLEMENTED",
            "abstract_member_not_implemented",
        ),
        (
            DK::KOptInUsageError,
            "OPT_IN_USAGE_ERROR",
            "opt_in_usage_error",
        ),
    ] {
        assert!(silences(Kotlin, &[kotlinc_name], kind, Severity::Error));
        assert!(silences(Kotlin, &[lower_name], kind, Severity::Error));
        assert!(!silences(Kotlin, &[kind.code()], kind, Severity::Error));
        assert!(!silences(Kotlin, &["all"], kind, Severity::Error));
        assert!(!silences(Kotlin, &["warnings"], kind, Severity::Error));
    }

    // Ordinary Kotlin compiler errors cannot be silenced even by their kotlinc name.
    assert!(!silences(
        Kotlin,
        &["TYPE_MISMATCH"],
        DK::KTypeMismatch,
        Severity::Error
    ));
    assert!(!silences(
        Kotlin,
        &["UNRESOLVED_REFERENCE"],
        DK::KUnresolvedReference,
        Severity::Error
    ));
}

#[test]
fn comment_and_android_lint_sources_enforce_their_vocabularies() {
    use DiagnosticKind as DK;
    use SuppressionSource::{AndroidLint, Comment};

    for (name, kind, base) in [
        ("J50001", DK::UnusedImport, Severity::Information),
        ("J09010", DK::RawTypeUse, Severity::Warning),
        ("unused", DK::UnusedImport, Severity::Information),
        ("nullness", DK::KPlatformTypeCoercion, Severity::Warning),
        (
            "UnknownNullness",
            DK::KPlatformTypeCoercion,
            Severity::Warning,
        ),
    ] {
        assert!(silences(Comment, &[name], kind, base));
    }
    for (name, kind, base) in [
        ("rawtypes", DK::RawTypeUse, Severity::Warning),
        ("UNUSED_VARIABLE", DK::KUnusedVariable, Severity::Warning),
        ("all", DK::UnusedImport, Severity::Information),
        (
            "UnusedLocalVariable",
            DK::UnusedLocalVariable,
            Severity::Warning,
        ),
        ("java:S1481", DK::UnusedLocalVariable, Severity::Warning),
        (
            "static-access",
            DK::StaticAccessThroughInstance,
            Severity::Warning,
        ),
        (
            "detekt:style:UnusedImport",
            DK::KUnusedImport,
            Severity::Information,
        ),
    ] {
        assert!(!silences(Comment, &[name], kind, base));
    }
    assert!(!silences(
        Comment,
        &[],
        DK::UnusedImport,
        Severity::Information
    ));

    for (name, kind, base) in [
        ("K46001", DK::KPlatformTypeCoercion, Severity::Warning),
        (
            "UnknownNullness",
            DK::KPlatformTypeCoercion,
            Severity::Warning,
        ),
        ("J50001", DK::UnusedImport, Severity::Information),
    ] {
        assert!(silences(AndroidLint, &[name], kind, base));
    }
    for (name, kind, base) in [
        ("nullness", DK::KPlatformTypeCoercion, Severity::Warning),
        ("NullAway", DK::KPlatformTypeCoercion, Severity::Warning),
        ("all", DK::KPlatformTypeCoercion, Severity::Warning),
        ("rawtypes", DK::RawTypeUse, Severity::Warning),
    ] {
        assert!(!silences(AndroidLint, &[name], kind, base));
    }
    assert!(!silences(
        AndroidLint,
        &[],
        DK::KPlatformTypeCoercion,
        Severity::Warning
    ));
}

#[test]
fn marker_sources_cover_every_tool_wildcard_and_named_rules() {
    use DiagnosticKind as DK;
    use SuppressionSource::Marker;
    use SuppressionTool as Tool;

    // PMD marker: wildcard matches PMD-declared vlie_only checks; named accepts `PMD.<Rule>`.
    assert!(silences(
        Marker(Tool::Pmd),
        &[],
        DK::UnusedImport,
        Severity::Information
    ));
    assert!(silences(
        Marker(Tool::Pmd),
        &[],
        DK::UnusedLocalVariable,
        Severity::Warning
    ));
    assert!(silences(
        Marker(Tool::Pmd),
        &[],
        DK::DeadStore,
        Severity::Warning
    ));
    assert!(!silences(
        Marker(Tool::Pmd),
        &[],
        DK::OptionalAsFieldOrParameterType,
        Severity::Warning
    ));
    assert!(!silences(
        Marker(Tool::Pmd),
        &[],
        DK::RawTypeUse,
        Severity::Warning
    ));
    assert!(silences(
        Marker(Tool::Pmd),
        &["UnusedLocalVariable"],
        DK::UnusedLocalVariable,
        Severity::Warning
    ));
    assert!(!silences(
        Marker(Tool::Pmd),
        &["UnusedLocalVariable"],
        DK::DeadStore,
        Severity::Warning
    ));
    assert!(silences(
        Marker(Tool::Pmd),
        &["PMD.UnusedLocalVariable"],
        DK::UnusedLocalVariable,
        Severity::Warning
    ));

    // Sonar marker: wildcard matches Sonar-declared vlie_only checks; named supports `squid:` alias.
    assert!(silences(
        Marker(Tool::Sonar),
        &[],
        DK::UnusedImport,
        Severity::Information
    ));
    assert!(silences(
        Marker(Tool::Sonar),
        &[],
        DK::KUnusedImport,
        Severity::Information
    ));
    assert!(silences(
        Marker(Tool::Sonar),
        &[],
        DK::UnusedLocalVariable,
        Severity::Warning
    ));
    assert!(!silences(
        Marker(Tool::Sonar),
        &[],
        DK::ManualPrimitiveHashCode,
        Severity::Warning
    ));
    assert!(silences(
        Marker(Tool::Sonar),
        &["java:S1481"],
        DK::UnusedLocalVariable,
        Severity::Warning
    ));
    assert!(!silences(
        Marker(Tool::Sonar),
        &["java:S1481"],
        DK::UnusedImport,
        Severity::Information
    ));
    assert!(silences(
        Marker(Tool::Sonar),
        &["squid:S1481"],
        DK::UnusedLocalVariable,
        Severity::Warning
    ));

    // Checkstyle marker: wildcard and named.
    assert!(silences(
        Marker(Tool::Checkstyle),
        &[],
        DK::UnusedImport,
        Severity::Information
    ));
    assert!(!silences(
        Marker(Tool::Checkstyle),
        &[],
        DK::DeadStore,
        Severity::Warning
    ));
    assert!(silences(
        Marker(Tool::Checkstyle),
        &["UnusedImports"],
        DK::UnusedImport,
        Severity::Information
    ));
    assert!(!silences(
        Marker(Tool::Checkstyle),
        &["DifferentCheck"],
        DK::UnusedImport,
        Severity::Information
    ));

    // Vlie marker: wildcard matches EVERY configurable `vlie_only` check, even with no declared names.
    assert!(silences(
        Marker(Tool::Vlie),
        &[],
        DK::ExtensionFailed,
        Severity::Warning
    ));
    assert!(silences(
        Marker(Tool::Vlie),
        &[],
        DK::UnusedImport,
        Severity::Information
    ));
    assert!(silences(
        Marker(Tool::Vlie),
        &[],
        DK::KPlatformTypeCoercion,
        Severity::Warning
    ));
    assert!(!silences(
        Marker(Tool::Vlie),
        &[],
        DK::RawTypeUse,
        Severity::Warning
    ));
    assert!(!silences(
        Marker(Tool::Vlie),
        &[],
        DK::KUnusedVariable,
        Severity::Warning
    ));
    assert!(!silences(
        Marker(Tool::Vlie),
        &[],
        DK::JInternalError,
        Severity::Error
    ));
    assert!(!silences(
        Marker(Tool::Vlie),
        &[],
        DK::ProjectModelStale,
        Severity::Information
    ));
    assert!(silences(
        Marker(Tool::Vlie),
        &["J50001"],
        DK::UnusedImport,
        Severity::Information
    ));
    assert!(silences(
        Marker(Tool::Vlie),
        &["UnknownNullness"],
        DK::KPlatformTypeCoercion,
        Severity::Warning
    ));
    assert!(!silences(
        Marker(Tool::Vlie),
        &["J09010"],
        DK::RawTypeUse,
        Severity::Warning
    ));

    // Semgrep & DeepSource markers match exactly the configurable `vlie_only` kinds declaring them.
    for tool in [Tool::Semgrep, Tool::DeepSource] {
        let wildcard = suppression(0, 10, Marker(tool), &[]);
        let unknown = suppression(0, 10, Marker(tool), &["nonexistent-rule-id"]);
        for &kind in DK::ALL {
            let expected = kind.configurable_at(Severity::Warning)
                && kind.counterpart() == Counterpart::VlieOnly
                && kind.suppression_names().iter().any(|n| n.tool == tool);
            assert_eq!(
                wildcard.silences(kind, Severity::Warning),
                expected,
                "wildcard {tool:?} mismatch for {kind:?}",
            );
            assert!(!unknown.silences(kind, Severity::Warning));
        }
    }
}

#[test]
fn severity_gates_compiler_errors_gated_diagnostics_and_internal_codes() {
    use DiagnosticKind as DK;
    use SuppressionSource as Src;

    for (src, names) in [
        (Src::Java, &["J08001", "all"][..]),
        (Src::Kotlin, &["J08001", "all"][..]),
        (Src::Comment, &["J08001"][..]),
        (Src::AndroidLint, &["J08001"][..]),
        (Src::Marker(SuppressionTool::Vlie), &[][..]),
    ] {
        assert!(!silences(src, names, DK::TypeMismatch, Severity::Error));
    }

    // Feature-gated `KWrappedLhsInAssignment`: suppressible at Warning, fixed at Error.
    for (src, name) in [
        (Src::Kotlin, "WRAPPED_LHS_IN_ASSIGNMENT_WARNING"),
        (Src::Kotlin, "K01066"),
        (Src::Kotlin, "warnings"),
        (Src::Comment, "K01066"),
    ] {
        assert!(silences(
            src,
            &[name],
            DK::KWrappedLhsInAssignment,
            Severity::Warning
        ));
        assert!(!silences(
            src,
            &[name],
            DK::KWrappedLhsInAssignment,
            Severity::Error
        ));
    }

    // Internal and `ProjectModelStale` diagnostics are never suppressible at any severity.
    for kind in [
        DK::JInternalError,
        DK::KInternalError,
        DK::JInternalLimit,
        DK::ProjectModelStale,
    ] {
        for base in [Severity::Error, Severity::Warning, Severity::Information] {
            for (src, names) in [
                (Src::Java, &[kind.code(), "all"][..]),
                (Src::Kotlin, &[kind.code(), "all"][..]),
                (Src::Comment, &[kind.code()][..]),
                (Src::AndroidLint, &[kind.code()][..]),
                (Src::Marker(SuppressionTool::Vlie), &[][..]),
            ] {
                assert!(!silences(src, names, kind, base));
            }
        }
    }

    // Configurable `vlie_only` diagnostics remain suppressible even at `Severity::Error`.
    assert!(silences(
        Src::Java,
        &["all"],
        DK::UnusedImport,
        Severity::Error
    ));
    assert!(silences(
        Src::Marker(SuppressionTool::Vlie),
        &[],
        DK::UnusedImport,
        Severity::Error
    ));
}

#[test]
fn is_suppressed_and_silenced_at_respect_suppression_offset_and_half_open_bounds() {
    let single = [suppression(10, 20, SuppressionSource::Java, &["rawtypes"])];

    for (offset, expected) in [(9, false), (10, true), (19, true), (20, false)] {
        assert_eq!(
            silenced_at(
                &single,
                DiagnosticKind::RawTypeUse,
                TextSize::from(offset),
                Severity::Warning,
            ),
            expected,
            "offset {offset} boundary mismatch",
        );
    }

    // Empty scope covers no offset, not even its own start/end.
    let empty_scope = [suppression(15, 15, SuppressionSource::Java, &["rawtypes"])];
    assert!(!silenced_at(
        &empty_scope,
        DiagnosticKind::RawTypeUse,
        TextSize::from(15),
        Severity::Warning,
    ));

    // Overlapping scopes: each matches only its own diagnostic kind.
    let overlapping = [
        suppression(0, 100, SuppressionSource::Java, &["unchecked"]),
        suppression(20, 40, SuppressionSource::Java, &["rawtypes"]),
    ];
    assert!(silenced_at(
        &overlapping,
        DiagnosticKind::UncheckedCast,
        25.into(),
        Severity::Warning
    ));
    assert!(silenced_at(
        &overlapping,
        DiagnosticKind::RawTypeUse,
        25.into(),
        Severity::Warning
    ));
    assert!(silenced_at(
        &overlapping,
        DiagnosticKind::UncheckedCast,
        50.into(),
        Severity::Warning
    ));
    assert!(!silenced_at(
        &overlapping,
        DiagnosticKind::RawTypeUse,
        50.into(),
        Severity::Warning
    ));
    assert!(!silenced_at(
        &overlapping,
        DiagnosticKind::UncheckedCast,
        100.into(),
        Severity::Warning
    ));

    // `is_suppressed` defaults to `diagnostic.range.start()`.
    let starts_in = Diagnostic::new(DiagnosticKind::RawTypeUse, range(10, 15));
    let starts_before = Diagnostic::new(DiagnosticKind::RawTypeUse, range(9, 15));
    let starts_at_end = Diagnostic::new(DiagnosticKind::RawTypeUse, range(20, 25));
    assert!(is_suppressed(&single, &starts_in, Severity::Warning));
    assert!(!is_suppressed(&single, &starts_before, Severity::Warning));
    assert!(!is_suppressed(&single, &starts_at_end, Severity::Warning));

    // `Diagnostic::with_suppression_at` overrides the diagnostic's own range start.
    let redirected_in =
        Diagnostic::new(DiagnosticKind::RawTypeUse, range(50, 55)).with_suppression_at(12.into());
    let redirected_out =
        Diagnostic::new(DiagnosticKind::RawTypeUse, range(12, 18)).with_suppression_at(50.into());
    assert!(is_suppressed(&single, &redirected_in, Severity::Warning));
    assert!(!is_suppressed(&single, &redirected_out, Severity::Warning));

    // Point diagnostics use their point offset.
    let point_in = Diagnostic::at_point(DiagnosticKind::RawTypeUse, TextSize::from(10));
    let point_out = Diagnostic::at_point(DiagnosticKind::RawTypeUse, TextSize::from(20));
    assert!(is_suppressed(&single, &point_in, Severity::Warning));
    assert!(!is_suppressed(&single, &point_out, Severity::Warning));
}

#[test]
fn source_ordering_places_annotations_before_comments_and_preserves_order_within_each() {
    let java_source = concat!(
        "// NOPMD: FirstComment\n",
        "class Ordering {\n",
        "    @SuppressWarnings(\"first_anno\")\n",
        "    void m1() {}\n",
        "    // noinspection SecondComment\n",
        "    @Deprecated\n",
        "    void m2() {}\n",
        "    // CHECKSTYLE:OFF\n",
        "    int x;\n",
        "    // CHECKSTYLE:ON\n",
        "}\n",
    );
    let (java_db, java_file) = TestDb::single_java(java_source);
    let java_found = suppressions(java_db.db(), java_file);
    assert_eq!(java_found.len(), 5);
    assert_eq!(java_found[0].source, SuppressionSource::Java);
    assert_eq!(names_of(&java_found[0]), vec!["first_anno"]);
    assert_eq!(java_found[1].source, SuppressionSource::Java);
    assert_eq!(names_of(&java_found[1]), vec!["deprecation"]);
    assert_eq!(
        java_found[2].source,
        SuppressionSource::Marker(SuppressionTool::Pmd),
    );
    assert_eq!(java_found[3].source, SuppressionSource::Comment);
    assert_eq!(
        java_found[4].source,
        SuppressionSource::Marker(SuppressionTool::Checkstyle),
    );

    let kt_source = concat!(
        "// NOSONAR: FirstKtComment\n",
        "@file:Suppress(\"FILE_ANNO\")\n",
        "// noinspection SecondKtComment\n",
        "@Suppress(\"FUN_ANNO\")\n",
        "fun f() {}\n",
        "@SuppressLint(\"UnknownNullness\")\n",
        "fun g() {} // vlie:ignore ThirdKtComment\n",
    );
    let (kt_db, kt_file) = TestDb::single_kotlin(kt_source);
    let kt_found = suppressions(kt_db.db(), kt_file);
    assert_eq!(kt_found.len(), 6);
    assert_eq!(kt_found[0].source, SuppressionSource::Kotlin);
    assert_eq!(names_of(&kt_found[0]), vec!["FILE_ANNO"]);
    assert_eq!(kt_found[1].source, SuppressionSource::Kotlin);
    assert_eq!(names_of(&kt_found[1]), vec!["FUN_ANNO"]);
    assert_eq!(kt_found[2].source, SuppressionSource::AndroidLint);
    assert_eq!(
        kt_found[3].source,
        SuppressionSource::Marker(SuppressionTool::Sonar),
    );
    assert_eq!(kt_found[4].source, SuppressionSource::Comment);
    assert_eq!(
        kt_found[5].source,
        SuppressionSource::Marker(SuppressionTool::Vlie),
    );
}

#[test]
fn salsa_memoization_incremental_invalidation_and_memo_capacity() {
    let mut db = TestDb::new();
    let (java_file, _) =
        db.add_java("class A {\n    @SuppressWarnings(\"rawtypes\")\n    void m() {}\n}\n");
    let (unrelated_file, _) = db.add_java("class Unrelated { int x = 1; }\n");
    let (kt_file, _) = db.add_kotlin("@Suppress(\"UNUSED\")\nfun f() {}\n");
    let (xml_file, _) = db.add_file_at(
        "res/layout/main.xml",
        "<View tools:ignore=\"UnknownNullness\" />",
        Language::Java,
    );
    db.seal_workspace();

    // Repeated query returns the same memoized `Arc`.
    let first = suppressions(db.db(), java_file);
    let second = suppressions(db.db(), java_file);
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(first.len(), 1);
    assert_eq!(names_of(&first[0]), vec!["rawtypes"]);

    // Editing an unrelated file leaves `java_file`'s suppressions intact.
    db.set_file_text(unrelated_file, "class Unrelated { int y = 2; }\n");
    assert_eq!(suppressions(db.db(), java_file), first);

    // Editing the Java file shifts offsets and adds new suppressions cleanly.
    let updated_java = concat!(
        "class A {\n",
        "    int lead = 0;\n",
        "    @SuppressWarnings(\"unchecked\")\n",
        "    void m() {}\n",
        "    int z; // NOPMD: RuleX\n",
        "}\n",
    );
    db.set_file_text(java_file, updated_java);
    let updated_java_sup = suppressions(db.db(), java_file);
    assert_eq!(updated_java_sup.len(), 2);
    assert_eq!(names_of(&updated_java_sup[0]), vec!["unchecked"]);
    assert!(usize::from(updated_java_sup[0].scope.start()) > usize::from(first[0].scope.start()));
    assert_eq!(
        updated_java_sup[1].source,
        SuppressionSource::Marker(SuppressionTool::Pmd),
    );
    assert_eq!(names_of(&updated_java_sup[1]), vec!["RuleX"]);

    // Editing the Kotlin file updates its suppression names cleanly.
    let kt_before = suppressions(db.db(), kt_file);
    assert_eq!(names_of(&kt_before[0]), vec!["UNUSED"]);
    db.set_file_text(kt_file, "@Suppress(\"UNCHECKED_CAST\")\nfun f() {}\n");
    let kt_after = suppressions(db.db(), kt_file);
    assert_eq!(names_of(&kt_after[0]), vec!["UNCHECKED_CAST"]);

    // Editing the XML file recomputes cleanly and updates `silenced_at`.
    let xml_before = suppressions(db.db(), xml_file);
    assert!(silenced_at(
        &xml_before,
        DiagnosticKind::KPlatformTypeCoercion,
        TextSize::from(5),
        Severity::Warning,
    ));
    db.set_file_text(xml_file, "<View tools:ignore=\"NewApi\" />");
    let xml_after = suppressions(db.db(), xml_file);
    assert_eq!(names_of(&xml_after[0]), vec!["NewApi"]);
    assert!(!silenced_at(
        &xml_after,
        DiagnosticKind::KPlatformTypeCoercion,
        TextSize::from(5),
        Severity::Warning,
    ));

    // Shrinking the LRU memo capacity to 1 and cycling across all 3 files stays exact.
    set_memo_capacity(db.db_mut(), 1);
    for _ in 0..2 {
        assert_eq!(suppressions(db.db(), java_file), updated_java_sup);
        assert_eq!(suppressions(db.db(), kt_file), kt_after);
        assert_eq!(suppressions(db.db(), xml_file), xml_after);
    }
}
