// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin_with_version;
use vlie_core::{KotlinVersion, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};

fn kotlin(major: u8, minor: u8) -> TargetVersions {
    TargetVersions {
        kotlin: KotlinVersion::new(major, minor),
        ..TargetVersions::default()
    }
}

#[test]
fn when_guard_fires_below_2_2() {
    let diags = check_kotlin_with_version(
        "fun f(x: Any) = when (x) { is String if x.length > 0 -> 1; else -> 0 }",
        "KWhenGuardVersionCheck",
        kotlin(2, 1),
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KWhenGuardBelowMinVersion);
}

fn kotlin_with(major: u8, minor: u8, args: &[&str]) -> TargetVersions {
    TargetVersions {
        kotlin_features: vlie_core::KotlinFeatures::from_compiler_args(args),
        ..kotlin(major, minor)
    }
}

#[test]
fn when_guard_ok_below_2_2_with_its_opt_in() {
    let diags = check_kotlin_with_version(
        "fun f(x: Any) = when (x) { is String if x.length > 0 -> 1; else -> 0 }",
        "KWhenGuardVersionCheck",
        kotlin_with(2, 1, &["-Xwhen-guards"]),
    );
    assert!(diags.is_empty());
}

#[test]
fn context_parameters_follow_the_feature_switch() {
    let source = "context(logger: Logger) fun f() {}";
    let opted = kotlin_with(2, 2, &["-Xcontext-parameters"]);
    assert!(check_kotlin_with_version(source, "KContextReceiverVersionCheck", opted).is_empty());
    for flag in ["-Xcontext-parameters", "-XXLanguage:+ContextParameters"] {
        let early = kotlin_with(2, 1, &[flag]);
        assert!(
            check_kotlin_with_version(source, "KContextReceiverVersionCheck", early).is_empty()
        );
    }
    let receivers = kotlin_with(2, 3, &["-Xcontext-receivers"]);
    assert_eq!(
        check_kotlin_with_version(source, "KContextReceiverVersionCheck", receivers).len(),
        1
    );
}

#[test]
fn context_receivers_ok_with_their_opt_in() {
    let source = "context(Logger) fun f() {}";
    let opted = kotlin_with(2, 0, &["-Xcontext-receivers"]);
    assert!(check_kotlin_with_version(source, "KContextReceiverVersionCheck", opted).is_empty());
    let other = kotlin_with(2, 3, &["-Xcontext-parameters"]);
    assert_eq!(
        check_kotlin_with_version(source, "KContextReceiverVersionCheck", other).len(),
        1
    );
}

#[test]
fn nested_type_alias_ok_below_2_3_with_its_opt_in() {
    let diags = check_kotlin_with_version(
        "class Box { typealias Id = Int }",
        "KNestedTypeAliasVersionCheck",
        kotlin_with(2, 2, &["-Xnested-type-aliases"]),
    );
    assert!(diags.is_empty());
}

#[test]
fn when_guard_ok_at_2_2() {
    let diags = check_kotlin_with_version(
        "fun f(x: Any) = when (x) { is String if x.length > 0 -> 1; else -> 0 }",
        "KWhenGuardVersionCheck",
        kotlin(2, 2),
    );
    assert!(diags.is_empty());
}

#[test]
fn context_receiver_fires_below_2_4() {
    let diags = check_kotlin_with_version(
        "context(logger: Logger) fun f() {}",
        "KContextReceiverVersionCheck",
        kotlin(2, 3),
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KContextReceiverBelowMinVersion
    );
}

#[test]
fn context_receiver_ok_at_2_4() {
    let diags = check_kotlin_with_version(
        "context(logger: Logger) fun f() {}",
        "KContextReceiverVersionCheck",
        kotlin(2, 4),
    );
    assert!(diags.is_empty());
}

#[test]
fn nested_typealias_in_class_fires_below_2_3() {
    let diags = check_kotlin_with_version(
        "class C { typealias Id = Int }",
        "KNestedTypeAliasVersionCheck",
        kotlin(2, 2),
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KNestedTypeAliasBelowMinVersion
    );
}

#[test]
fn nested_typealias_in_interface_fires_below_2_3() {
    let diags = check_kotlin_with_version(
        "interface I { typealias Id = Int }",
        "KNestedTypeAliasVersionCheck",
        kotlin(2, 2),
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KNestedTypeAliasBelowMinVersion
    );
}

#[test]
fn nested_typealias_ok_at_2_3() {
    let diags = check_kotlin_with_version(
        "class C { typealias Id = Int }",
        "KNestedTypeAliasVersionCheck",
        kotlin(2, 3),
    );
    assert!(diags.is_empty());
}

#[test]
fn top_level_typealias_never_fires_nested_gate() {
    let diags = check_kotlin_with_version(
        "typealias Id = Int",
        "KNestedTypeAliasVersionCheck",
        kotlin(2, 0),
    );
    assert!(diags.is_empty());
}

fn name_based_destructuring_diags(source: &str, versions: TargetVersions) -> Vec<Diagnostic> {
    check_kotlin_with_version(source, "KNameBasedDestructuringVersionCheck", versions)
}

#[test]
fn name_based_destructuring_full_and_bracket_fire_below_2_5() {
    let full = "fun f(p: Pair<Int, Int>) { (val x = first, var y = second) = p }";
    let diags = name_based_destructuring_diags(full, kotlin(2, 4));
    assert_eq!(diags.len(), 2);
    assert!(
        diags
            .iter()
            .all(|d| { d.kind == DiagnosticKind::KNameBasedDestructuringBelowMinVersion })
    );
    assert_eq!(&full[std::ops::Range::<usize>::from(diags[0].range)], "val");
    assert_eq!(&full[std::ops::Range::<usize>::from(diags[1].range)], "var");

    let bracket = "fun f(p: Pair<Int, Int>) { val [x, y] = p }";
    let diags = name_based_destructuring_diags(bracket, kotlin(2, 4));
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KNameBasedDestructuringBelowMinVersion
    );
    assert_eq!(
        &bracket[std::ops::Range::<usize>::from(diags[0].range)],
        "["
    );
}

#[test]
fn name_based_destructuring_fires_in_for_loops_and_lambdas_below_2_5() {
    for (source, expected) in [
        (
            "fun f(xs: List<Pair<Int, Int>>) { for ([a, b] in xs) {} }",
            1,
        ),
        (
            "fun f(xs: List<Pair<Int, Int>>) { for ((val a = first, val b = second) in xs) {} }",
            2,
        ),
        (
            "fun f(xs: List<Pair<Int, Int>>) { xs.forEach { [a, b] -> a + b } }",
            1,
        ),
        (
            "fun f(xs: List<Pair<Int, Int>>) { xs.forEach { (val a = first) -> a } }",
            1,
        ),
    ] {
        let diags = name_based_destructuring_diags(source, kotlin(2, 4));
        assert_eq!(diags.len(), expected, "{source}");
    }
}

#[test]
fn name_based_destructuring_ok_at_2_5_and_with_opt_in() {
    let source = "fun f(p: Pair<Int, Int>) { (val x = first) = p; val [u, v] = p }";
    assert!(name_based_destructuring_diags(source, kotlin(2, 5)).is_empty());
    assert!(name_based_destructuring_diags(source, TargetVersions::default()).is_empty());
    for flag in [
        "-Xname-based-destructuring",
        "-Xname-based-destructuring=only-syntax",
        "-Xname-based-destructuring=name-mismatch",
        "-Xname-based-destructuring=complete",
        "-XXLanguage:+NameBasedDestructuring",
    ] {
        assert!(
            name_based_destructuring_diags(source, kotlin_with(2, 4, &[flag])).is_empty(),
            "{flag}"
        );
    }
}

#[test]
fn short_and_positional_paren_destructuring_stay_ungated() {
    for source in [
        "fun f(p: Pair<Int, Int>) { val (a, b) = p }",
        "fun f(p: Pair<Int, Int>) { val (x = first, y = second) = p }",
        "fun f(xs: List<Pair<Int, Int>>) { for ((a, b) in xs) {} }",
        "fun f(xs: List<Pair<Int, Int>>) { xs.forEach { (a, b) -> a + b } }",
    ] {
        assert!(
            name_based_destructuring_diags(source, kotlin(2, 4)).is_empty(),
            "{source}"
        );
    }
}

#[test]
fn when_guard_version_gate_covers_all_versions_disable_flag_and_guarded_else() {
    let source = "fun f(x: Any) = when (x) { is String if x.isNotEmpty() -> 1; else if x == 0 -> 2; else -> 3 }";
    for version in [KotlinVersion::V2_0, KotlinVersion::V2_1] {
        let diags = check_kotlin_with_version(
            source,
            "KWhenGuardVersionCheck",
            TargetVersions {
                kotlin: version,
                ..Default::default()
            },
        );
        assert_eq!(diags.len(), 2, "{version:?}");
        assert!(
            diags
                .iter()
                .all(|d| d.kind == DiagnosticKind::KWhenGuardBelowMinVersion)
        );
    }
    for flag in ["-Xwhen-guards", "-XXLanguage:+WhenGuards"] {
        assert!(
            check_kotlin_with_version(source, "KWhenGuardVersionCheck", kotlin_with(2, 0, &[flag]))
                .is_empty(),
            "{flag}"
        );
    }
    for version in [
        KotlinVersion::V2_2,
        KotlinVersion::V2_3,
        KotlinVersion::V2_4,
        KotlinVersion::V2_5,
    ] {
        assert!(
            check_kotlin_with_version(
                source,
                "KWhenGuardVersionCheck",
                TargetVersions {
                    kotlin: version,
                    ..Default::default()
                },
            )
            .is_empty(),
            "{version:?}"
        );
    }
    // Explicitly disabling the feature at 2.2+ re-enables the gate.
    assert_eq!(
        check_kotlin_with_version(
            source,
            "KWhenGuardVersionCheck",
            kotlin_with(2, 2, &["-XXLanguage:-WhenGuards"]),
        )
        .len(),
        2
    );
}

#[test]
fn context_receiver_version_gate_covers_properties_classes_and_mixed_lists() {
    let named_cases = [
        "context(logger: Logger) fun f() {}",
        "context(logger: Logger) val x: Int get() = 1",
        "context(a: A, b: B) fun g() {}",
    ];
    for source in named_cases {
        assert_eq!(
            check_kotlin_with_version(source, "KContextReceiverVersionCheck", kotlin(2, 3)).len(),
            1,
            "{source}"
        );
        assert!(
            check_kotlin_with_version(
                source,
                "KContextReceiverVersionCheck",
                kotlin_with(2, 0, &["-Xcontext-parameters"]),
            )
            .is_empty(),
            "{source}"
        );
        assert!(
            check_kotlin_with_version(source, "KContextReceiverVersionCheck", kotlin(2, 4))
                .is_empty(),
            "{source}"
        );
    }

    let unnamed_cases = [
        "context(Logger) fun f() {}",
        "context(Logger) class C",
        "context(A, B) val x: Int get() = 1",
    ];
    for source in unnamed_cases {
        assert_eq!(
            check_kotlin_with_version(source, "KContextReceiverVersionCheck", kotlin(2, 3)).len(),
            1,
            "{source}"
        );
        for flag in ["-Xcontext-receivers", "-XXLanguage:+ContextReceivers"] {
            assert!(
                check_kotlin_with_version(
                    source,
                    "KContextReceiverVersionCheck",
                    kotlin_with(2, 0, &[flag]),
                )
                .is_empty(),
                "{source} {flag}"
            );
        }
        assert!(
            check_kotlin_with_version(source, "KContextReceiverVersionCheck", kotlin(2, 4))
                .is_empty(),
            "{source}"
        );
    }
}

#[test]
fn nested_typealias_version_gate_covers_objects_companions_and_disable_flag() {
    for source in [
        "object O { typealias Id = Int }",
        "class C { companion object { typealias Id = Int } }",
        "class Outer { class Inner { typealias Id = Int } }",
    ] {
        let diags = check_kotlin_with_version(source, "KNestedTypeAliasVersionCheck", kotlin(2, 2));
        assert_eq!(diags.len(), 1, "{source}");
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KNestedTypeAliasBelowMinVersion,
            "{source}"
        );
        assert_eq!(
            source[diags[0].range].trim(),
            "typealias Id = Int",
            "{source}"
        );
        assert!(
            check_kotlin_with_version(
                source,
                "KNestedTypeAliasVersionCheck",
                kotlin_with(2, 0, &["-XXLanguage:+NestedTypeAliases"]),
            )
            .is_empty(),
            "{source}"
        );
        assert!(
            check_kotlin_with_version(source, "KNestedTypeAliasVersionCheck", kotlin(2, 3))
                .is_empty(),
            "{source}"
        );
        assert_eq!(
            check_kotlin_with_version(
                source,
                "KNestedTypeAliasVersionCheck",
                kotlin_with(2, 3, &["-XXLanguage:-NestedTypeAliases"]),
            )
            .len(),
            1,
            "{source}"
        );
    }

    // Local typealiases live inside KT_BLOCK (owned by KLocalTypeAliasNotEnabled), not KT_CLASS_BODY.
    assert!(
        check_kotlin_with_version(
            "fun f() { typealias Local = Int }",
            "KNestedTypeAliasVersionCheck",
            kotlin(2, 0),
        )
        .is_empty()
    );
}

#[test]
fn name_based_destructuring_respects_disable_flag_at_2_5_and_reports_exact_tokens() {
    let source = "fun f(p: P) { (val a = x, var b = y, val c = z) = p; val [u, v] = p }";
    let diags = name_based_destructuring_diags(
        source,
        kotlin_with(2, 5, &["-XXLanguage:-NameBasedDestructuring"]),
    );
    let spans: Vec<_> = diags.iter().map(|d| source[d.range].trim()).collect();
    assert_eq!(spans, ["val", "var", "val", "["]);
}

#[test]
fn version_gates_apply_in_kotlin_scripts() {
    let v2_1 = kotlin(2, 1);
    assert_eq!(
        super::check_kotlin_script_with_version(
            "when (x) { is String if x.isNotEmpty() -> 1; else -> 0 }",
            "KWhenGuardVersionCheck",
            v2_1,
        )
        .len(),
        1
    );
    assert_eq!(
        super::check_kotlin_script_with_version(
            "context(a: A) fun f() {}",
            "KContextReceiverVersionCheck",
            kotlin(2, 3),
        )
        .len(),
        1
    );
    assert_eq!(
        super::check_kotlin_script_with_version(
            "class C { typealias Id = Int }",
            "KNestedTypeAliasVersionCheck",
            kotlin(2, 2),
        )
        .len(),
        1
    );
    assert_eq!(
        super::check_kotlin_script_with_version(
            "val [a, b] = pair",
            "KNameBasedDestructuringVersionCheck",
            kotlin(2, 4),
        )
        .len(),
        1
    );
}

#[test]
fn version_gate_boundary_cases_cover_nested_guards_annotated_destructuring_and_empty_context() {
    // Nested `when` expressions each report their own guards below 2.2.
    let nested_guards = "fun f(x: Any, y: Any) = when (x) { is Int if x > 0 -> when (y) { is String if y.isNotEmpty() -> 1; else -> 2 }; else -> 3 }";
    assert_eq!(
        check_kotlin_with_version(nested_guards, "KWhenGuardVersionCheck", kotlin(2, 1)).len(),
        2
    );

    // Multiple nested typealiases in one class report each declaration below 2.3.
    let multi_alias = "class C { typealias A = Int; typealias B = String }";
    assert_eq!(
        check_kotlin_with_version(multi_alias, "KNestedTypeAliasVersionCheck", kotlin(2, 2)).len(),
        2
    );

    // Empty `context()` and mixed `context(a: A, B)` below 2.4 respect opt-ins accurately.
    assert_eq!(
        check_kotlin_with_version(
            "context() fun f() {}",
            "KContextReceiverVersionCheck",
            kotlin(2, 3)
        )
        .len(),
        1
    );
    assert!(
        check_kotlin_with_version(
            "context() fun f() {}",
            "KContextReceiverVersionCheck",
            kotlin_with(2, 3, &["-Xcontext-receivers"]),
        )
        .is_empty()
    );
    assert!(
        check_kotlin_with_version(
            "context(a: A, B) fun f() {}",
            "KContextReceiverVersionCheck",
            kotlin_with(2, 3, &["-Xcontext-parameters"]),
        )
        .is_empty()
    );

    // Annotated full-form destructuring components and bracket form with trailing comma.
    let annotated = "fun f(p: P) { (@Ann val x = a, @Ann var y = b) = p }";
    let diags = name_based_destructuring_diags(annotated, kotlin(2, 4));
    let spans: Vec<_> = diags.iter().map(|d| annotated[d.range].trim()).collect();
    assert_eq!(spans, ["val", "var"]);

    let trailing = "fun f(p: P) { val [a, b,] = p }";
    let diags = name_based_destructuring_diags(trailing, kotlin(2, 4));
    let spans: Vec<_> = diags.iter().map(|d| trailing[d.range].trim()).collect();
    assert_eq!(spans, ["["]);
}
