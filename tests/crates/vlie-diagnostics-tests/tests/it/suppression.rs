// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use vlie_diagnostics::*;

use crate::mm;

/// REQ-1267, REQ-3412: a configurable diagnostic answers to its code, and a
/// compiler error to nothing, because silencing it would let code that can't
/// build pass.
#[test]
fn suppression_matches_configurable_codes_only() {
    let warning = DiagnosticKind::KRedundantProjection;
    assert!(warning.suppressed_by_comment("K09018", warning.default_severity()));
    assert!(!warning.suppressed_by_comment("K09019", warning.default_severity()));
    let error = DiagnosticKind::TypeMismatch;
    assert!(!error.suppressed_by_comment("J08001", error.default_severity()));
    assert!(!error.suppressed_by_lint_or_code("J08001", error.default_severity()));
}

/// REQ-1268, REQ-3434: a comment names codes alone, because javac reads no
/// comment, and an annotation also names javac lint categories.
#[test]
fn only_an_annotation_suppresses_by_lint_category() {
    let removal = DiagnosticKind::ForRemovalApiUse;
    let base = removal.default_severity();
    assert!(removal.suppressed_by_lint_or_code("removal", base));
    assert!(!removal.suppressed_by_comment("removal", base));
    assert!(removal.suppressed_by_comment(removal.code(), base));
}

#[test]
fn java_annotation_suppression_respects_lint_alias_and_exceptions() {
    let identity = DiagnosticKind::SynchronizedOnValueBasedClass;
    for name in ["identity", "synchronization"] {
        assert!(identity.suppressed_by_lint_or_code(name, identity.default_severity()));
    }

    for (kind, category) in [
        (
            DiagnosticKind::InconsistentTextBlockIndentation,
            "text-blocks",
        ),
        (DiagnosticKind::InternalProprietaryApiUse, "always"),
        // An option of javac's own is no name its annotation takes.
        (DiagnosticKind::RedundantDiamondArguments, "-XDfind=diamond"),
    ] {
        let base = kind.default_severity();
        assert!(!kind.suppressed_by_lint_or_code(category, base));
        assert!(kind.suppressed_by_lint_or_code(kind.code(), base));
    }
}

#[test]
fn kotlin_annotation_suppression_uses_descriptor_names_and_codes() {
    let warning = DiagnosticKind::KRedundantProjection;
    let base = warning.default_severity();
    assert!(warning.suppressed_by_kotlinc_or_code("REDUNDANT_PROJECTION", base));
    assert!(warning.suppressed_by_kotlinc_or_code("redundant_projection", base));
    assert!(warning.suppressed_by_kotlinc_or_code("Redundant_Projection", base));
    assert!(warning.suppressed_by_kotlinc_or_code("K09018", base));
    assert!(!warning.suppressed_by_kotlinc_or_code("k09018", base));
    assert!(!warning.suppressed_by_kotlinc_or_code("UNUSED_VARIABLE", base));
    assert!(!warning.suppressed_by_lint_or_code("REDUNDANT_PROJECTION", base));

    assert!(warning.suppressed_by_kotlinc_or_code("warnings", Severity::Warning));
    assert!(!warning.suppressed_by_kotlinc_or_code("WARNINGS", Severity::Warning));
    assert!(!warning.suppressed_by_kotlinc_or_code("infos", Severity::Warning));
    assert!(warning.suppressed_by_kotlinc_or_code("infos", Severity::Information));
    assert!(!warning.suppressed_by_kotlinc_or_code("warnings", Severity::Information));

    let java = DiagnosticKind::ForRemovalApiUse;
    assert!(!java.suppressed_by_kotlinc_or_code("removal", java.default_severity()));

    let advisory = DiagnosticKind::KPlatformTypeCoercion;
    let base = advisory.default_severity();
    assert!(advisory.suppressed_by_kotlinc_or_code("K46001", base));
    assert!(!advisory.suppressed_by_kotlinc_or_code("warnings", base));
    assert!(!advisory.suppressed_by_kotlinc_or_code("k46001", base));
    assert!(!advisory.suppressed_by_kotlinc_or_code("PLATFORM_TYPE_COERCION", base));

    let internal = DiagnosticKind::KInternalError;
    assert!(!internal.suppressed_by_kotlinc_or_code(internal.code(), internal.default_severity()));
}

#[test]
fn kotlin_counterpart_names_suppress_configurable_and_invisible_access() {
    for &kind in DiagnosticKind::ALL {
        let Counterpart::Kotlinc(names) = kind.counterpart() else {
            continue;
        };
        let base = kind.default_severity();
        let kotlinc_suppressible_error = matches!(
            kind,
            DiagnosticKind::KInvisibleReference
                | DiagnosticKind::KInvisibleSetter
                | DiagnosticKind::KInaccessibleType
                | DiagnosticKind::KAbstractMemberNotImplemented
                | DiagnosticKind::KOptInUsageError
        );
        for &name in names {
            assert_eq!(
                kind.suppressed_by_kotlinc_or_code(name, base),
                kotlinc_suppressible_error || kind.configurable_at(base),
                "{} ({name})",
                kind.code()
            );
        }
    }

    let gated = DiagnosticKind::KWrappedLhsInAssignment;
    for name in [
        gated.code(),
        "WRAPPED_LHS_IN_ASSIGNMENT_WARNING",
        "WRAPPED_LHS_IN_ASSIGNMENT_ERROR",
    ] {
        assert!(gated.suppressed_by_kotlinc_or_code(name, gated.level(|_| false)));
        assert!(!gated.suppressed_by_kotlinc_or_code(name, gated.level(|_| true)));
    }
}

#[test]
fn an_invisible_access_error_is_suppressed_by_its_kotlinc_name_alone() {
    for (kind, name) in [
        (DiagnosticKind::KInvisibleReference, "INVISIBLE_REFERENCE"),
        (DiagnosticKind::KInvisibleSetter, "INVISIBLE_SETTER"),
        (DiagnosticKind::KInaccessibleType, "INVISIBLE_REFERENCE"),
        (
            DiagnosticKind::KAbstractMemberNotImplemented,
            "ABSTRACT_MEMBER_NOT_IMPLEMENTED",
        ),
        (DiagnosticKind::KOptInUsageError, "OPT_IN_USAGE_ERROR"),
    ] {
        let base = kind.default_severity();
        assert!(kind.suppressed_by_kotlinc_or_code(name, base));
        assert!(kind.suppressed_by_kotlinc_or_code(&name.to_ascii_lowercase(), base));
        for other in [kind.code(), "all", "INVISIBLE_MEMBER"] {
            assert!(!kind.suppressed_by_kotlinc_or_code(other, base), "{other}");
        }
        assert!(!kind.configurable_at(base));
        assert!(!kind.suppressed_by_lint_or_code(name, base));
    }
}

/// REQ-3415, REQ-7140: every declared suppression name is valid, does not
/// collide with a Vlie code, any javac lint category, or any kotlinc name of a
/// different kind, and silences its declaring kind where it is configurable. Every advisory in themes 40–83 declares a preferred `Vlie` name.
#[test]
fn declared_suppression_names_are_valid_and_disjoint_and_silence_their_kind() {
    let all_codes: BTreeMap<&str, DiagnosticKind> =
        DiagnosticKind::ALL.iter().map(|&k| (k.code(), k)).collect();
    let mut javac_lints: BTreeMap<&str, Vec<DiagnosticKind>> = BTreeMap::new();
    let mut kotlinc_names: BTreeMap<String, Vec<DiagnosticKind>> = BTreeMap::new();

    for &kind in DiagnosticKind::ALL {
        if let Some(lint) = kind.javac_lint() {
            javac_lints.entry(lint).or_default().push(kind);
            if lint == "identity" {
                javac_lints.entry("synchronization").or_default().push(kind);
            }
        }
        if let Counterpart::Kotlinc(names) = kind.counterpart() {
            for &name in names {
                kotlinc_names
                    .entry(name.to_ascii_lowercase())
                    .or_default()
                    .push(kind);
            }
        }
    }

    let mut total_declared = 0usize;

    for &kind in DiagnosticKind::ALL {
        if mm(&kind.category()).is_some_and(|mm| mm >= 40) {
            assert!(
                kind.suppression_names()
                    .iter()
                    .any(|entry| entry.tool == SuppressionTool::Vlie),
                "advisory {} must declare a Vlie suppression name",
                kind.code()
            );
        }

        for entry in kind.suppression_names() {
            total_declared += 1;
            let name = entry.name;
            assert!(
                !name.is_empty()
                    && name.is_ascii()
                    && !name.chars().any(|c| c.is_whitespace() || c == ','),
                "{} declares invalid suppression name {name:?}",
                kind.code()
            );
            if entry.tool == SuppressionTool::Sonar {
                assert!(
                    name.starts_with("java:")
                        || name.starts_with("kotlin:")
                        || name.starts_with("squid:")
                        || name.starts_with("javasecurity:")
                        || name.starts_with("javabugs:"),
                    "{} declares unexpected Sonar key {name:?}",
                    kind.code()
                );
            }
            let mut tokens = vec![name.to_string()];
            if entry.tool == SuppressionTool::Detekt {
                let rule = expected_detekt_rule_name(name).unwrap_or_else(|| {
                    panic!(
                        "{} detekt name {name:?} must use canonical detekt:<ruleset>:<RuleName>",
                        kind.code()
                    )
                });
                tokens.push(rule.to_string());
                tokens.push(format!("detekt:{rule}"));
                tokens.push(format!("detekt.{rule}"));
            }
            for token in &tokens {
                assert!(
                    !all_codes.contains_key(token.as_str()),
                    "{} declares suppression token {token:?}, which equals a Vlie code",
                    kind.code()
                );
                if let Some(lint_kinds) = javac_lints.get(token.as_str()) {
                    assert!(
                        lint_kinds.iter().all(|&other| other == kind),
                        "{} declares suppression token {token:?}, which collides with javac lint category of {:?}",
                        kind.code(),
                        lint_kinds
                    );
                }
                if let Some(kt_kinds) = kotlinc_names.get(&token.to_ascii_lowercase()) {
                    assert!(
                        kt_kinds.iter().all(|&other| other == kind),
                        "{} declares suppression token {token:?}, which collides with kotlinc name of {:?}",
                        kind.code(),
                        kt_kinds
                    );
                }
                let base = kind.default_severity();
                let silenced = match kind.language() {
                    vlie_core::Language::Kotlin => kind.suppressed_by_kotlinc_or_code(token, base),
                    _ => kind.suppressed_by_lint_or_code(token, base),
                };
                assert!(
                    silenced && kind.configurable_at(base),
                    "{token:?} must silence {}",
                    kind.code()
                );
            }
        }
    }

    assert!(
        total_declared > 0,
        "at least the existing advisories must declare suppression names"
    );
}

/// REQ-3412: a non-configurable diagnostic (including a feature-gated
/// diagnostic at its error level) stays visible under every declared name,
/// every tool form, and `"all"`.
#[test]
fn non_configurable_diagnostics_ignore_all_suppression_names() {
    let mut all_probe_names: BTreeSet<String> = BTreeSet::from([
        "all".to_string(),
        "PMD".to_string(),
        "diktat".to_string(),
        "nullness:assignment".to_string(),
    ]);
    for &kind in DiagnosticKind::ALL {
        for entry in kind.suppression_names() {
            all_probe_names.insert(entry.name.to_string());
            match entry.tool {
                SuppressionTool::Pmd => {
                    all_probe_names.insert(format!("PMD.{}", entry.name));
                }
                SuppressionTool::Sonar => {
                    if let Some(id) = entry.name.strip_prefix("java:") {
                        all_probe_names.insert(format!("squid:{id}"));
                    }
                }
                SuppressionTool::Detekt => {
                    if let Some(rule) = expected_detekt_rule_name(entry.name) {
                        all_probe_names.insert(rule.to_string());
                        all_probe_names.insert(format!("detekt:{rule}"));
                        all_probe_names.insert(format!("detekt.{rule}"));
                    }
                }
                SuppressionTool::CheckerFramework => {
                    all_probe_names.insert(format!("{}:assignment", entry.name));
                }
                _ => {}
            }
        }
    }

    let fixed_cases = [
        (
            DiagnosticKind::TypeMismatch,
            DiagnosticKind::TypeMismatch.default_severity(),
        ),
        (
            DiagnosticKind::ProjectModelStale,
            DiagnosticKind::ProjectModelStale.default_severity(),
        ),
        (
            DiagnosticKind::JInternalError,
            DiagnosticKind::JInternalError.default_severity(),
        ),
        (
            DiagnosticKind::KInternalError,
            DiagnosticKind::KInternalError.default_severity(),
        ),
        (
            DiagnosticKind::KWrappedLhsInAssignment,
            DiagnosticKind::KWrappedLhsInAssignment.level(|_| true),
        ),
    ];

    for (kind, base) in fixed_cases {
        assert!(!kind.configurable_at(base), "{} must be fixed", kind.code());
        let marker_tools = [
            SuppressionTool::Vlie,
            SuppressionTool::Pmd,
            SuppressionTool::Sonar,
            SuppressionTool::Semgrep,
            SuppressionTool::DeepSource,
            SuppressionTool::Checkstyle,
        ];
        for tool in marker_tools {
            assert!(!kind.suppressed_by_marker(tool, None, base));
            assert!(!kind.suppressed_by_marker(tool, Some(kind.code()), base));
        }
        for name in &all_probe_names {
            for tool in marker_tools {
                assert!(!kind.suppressed_by_marker(tool, Some(name), base));
            }
            assert!(
                !kind.suppressed_by_lint_or_code(name, base),
                "{} must ignore {name:?} in Java annotation",
                kind.code()
            );
            assert!(
                !kind.suppressed_by_kotlinc_or_code(name, base),
                "{} must ignore {name:?} in Kotlin annotation",
                kind.code()
            );
            assert!(
                !kind.suppressed_by_comment(name, base),
                "{} must ignore {name:?} in comment",
                kind.code()
            );
            assert!(
                !kind.suppressed_by_android_lint(name, base),
                "{} must ignore {name:?} in AndroidLint",
                kind.code()
            );
        }
    }
}

#[test]
fn marker_suppression_aliases_share_annotation_vocabulary() {
    let kind = DiagnosticKind::UnusedLocalVariable;
    for (tool, bare, alias) in [
        (
            SuppressionTool::Pmd,
            "UnusedLocalVariable",
            "PMD.UnusedLocalVariable",
        ),
        (SuppressionTool::Sonar, "java:S1481", "squid:S1481"),
    ] {
        for name in [bare, alias] {
            assert!(kind.suppressed_by_lint_or_code(name, Severity::Warning));
            assert!(kind.suppressed_by_marker(tool, Some(name), Severity::Warning));
            assert!(!DiagnosticKind::UnusedImport.suppressed_by_marker(
                tool,
                Some(name),
                Severity::Information
            ));
            assert!(!kind.suppressed_by_marker(
                SuppressionTool::Checkstyle,
                Some(name),
                Severity::Warning
            ));
        }
    }
}

fn expected_detekt_rule_name(name: &str) -> Option<&str> {
    let mut parts = name.split(':');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("detekt"), Some(ruleset), Some(rule), None)
            if !ruleset.is_empty() && !rule.is_empty() =>
        {
            Some(rule)
        }
        _ => None,
    }
}

/// REQ-7140, SPC-0240, SPC-0250: declared names, tool-specific forms, case
/// sensitivity, `"all"`, `// noinspection`, and `@SuppressLint`.
#[test]
fn foreign_suppression_vocabularies_and_forms() {
    let unused_local = DiagnosticKind::UnusedLocalVariable;
    let dead_store = DiagnosticKind::DeadStore;
    let platform = DiagnosticKind::KPlatformTypeCoercion;
    let kt_import = DiagnosticKind::KUnusedImport;
    let static_access = DiagnosticKind::StaticAccessThroughInstance;
    let raw_type = DiagnosticKind::RawTypeUse;
    let kt_redundant = DiagnosticKind::KRedundantProjection;

    // Java @SuppressWarnings: Vlie, ErrorProne, PMD, SpotBugs, Sonar (java: & squid:), Eclipse.
    assert!(unused_local.suppressed_by_lint_or_code("unused", Severity::Warning));
    assert!(unused_local.suppressed_by_lint_or_code("UnusedVariable", Severity::Warning));
    assert!(!unused_local.suppressed_by_lint_or_code("unusedvariable", Severity::Warning));
    assert!(unused_local.suppressed_by_lint_or_code("PMD", Severity::Warning));
    assert!(unused_local.suppressed_by_lint_or_code("PMD.UnusedLocalVariable", Severity::Warning));
    assert!(!unused_local.suppressed_by_lint_or_code("PMD.UnusedAssignment", Severity::Warning));
    assert!(unused_local.suppressed_by_lint_or_code("java:S1481", Severity::Warning));
    assert!(unused_local.suppressed_by_lint_or_code("squid:S1481", Severity::Warning));
    assert!(!unused_local.suppressed_by_lint_or_code("java:s1481", Severity::Warning));

    assert!(dead_store.suppressed_by_lint_or_code("DLS_DEAD_LOCAL_STORE", Severity::Warning));
    assert!(dead_store.suppressed_by_lint_or_code("DLS", Severity::Warning));
    assert!(dead_store.suppressed_by_lint_or_code("PMD.UnusedAssignment", Severity::Warning));
    assert!(dead_store.suppressed_by_lint_or_code("squid:S1854", Severity::Warning));

    // Eclipse warning tokens on javac mirrors.
    assert!(static_access.suppressed_by_lint_or_code("static-access", Severity::Warning));
    assert!(static_access.suppressed_by_lint_or_code("static", Severity::Warning));
    assert!(!static_access.suppressed_by_lint_or_code("Static-Access", Severity::Warning));
    assert!(!raw_type.suppressed_by_lint_or_code("static-access", Severity::Warning));
    assert!(
        DiagnosticKind::UnusedTryResource.suppressed_by_lint_or_code("resource", Severity::Warning)
    );
    assert!(!raw_type.suppressed_by_lint_or_code("resource", Severity::Warning));
    assert!(
        DiagnosticKind::InternalProprietaryApiUse
            .suppressed_by_lint_or_code("restriction", Severity::Warning)
    );
    assert!(
        DiagnosticKind::RestrictedMethodUse
            .suppressed_by_lint_or_code("restriction", Severity::Warning)
    );
    assert!(!raw_type.suppressed_by_lint_or_code("restriction", Severity::Warning));

    // Kotlin @Suppress: NullAway, Checker Framework (checker and checker:key),
    // detekt (1.x/2.x, detekt:, detekt., exact detekt:<ruleset>:, rejects invented ruleset),
    // ktlint, diktat, Sonar kotlin:.
    assert!(platform.suppressed_by_kotlinc_or_code("NullAway", Severity::Warning));
    assert!(!platform.suppressed_by_kotlinc_or_code("nullaway", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("nullness", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("nullness:assignment", Severity::Warning));
    assert!(!platform.suppressed_by_kotlinc_or_code("tainting:assignment", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("HasPlatformType", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("detekt:HasPlatformType", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("detekt.HasPlatformType", Severity::Warning));
    assert!(
        platform.suppressed_by_kotlinc_or_code(
            "detekt:potential-bugs:HasPlatformType",
            Severity::Warning
        )
    );
    assert!(
        !platform
            .suppressed_by_kotlinc_or_code("detekt:invented:HasPlatformType", Severity::Warning)
    );
    assert!(!platform.suppressed_by_kotlinc_or_code("PMD", Severity::Warning));

    assert!(kt_import.suppressed_by_kotlinc_or_code("UnusedImport", Severity::Information));
    assert!(kt_import.suppressed_by_kotlinc_or_code("UnusedImports", Severity::Information));
    assert!(
        kt_import.suppressed_by_kotlinc_or_code("detekt:style:UnusedImport", Severity::Information)
    );
    assert!(
        !kt_import
            .suppressed_by_kotlinc_or_code("detekt:invented:UnusedImport", Severity::Information)
    );
    assert!(
        kt_import.suppressed_by_kotlinc_or_code(
            "ktlint:standard:no-unused-imports",
            Severity::Information
        )
    );
    assert!(kt_import.suppressed_by_kotlinc_or_code("UNUSED_IMPORT", Severity::Information));
    assert!(kt_import.suppressed_by_kotlinc_or_code("diktat", Severity::Information));
    assert!(kt_import.suppressed_by_kotlinc_or_code("kotlin:S1128", Severity::Information));
    assert!(!platform.suppressed_by_kotlinc_or_code("diktat", Severity::Warning));

    let kt_unused_var = DiagnosticKind::KUnusedVariable;
    assert!(kt_unused_var.suppressed_by_kotlinc_or_code("UnusedVariable", Severity::Warning));
    assert!(kt_unused_var.suppressed_by_kotlinc_or_code("unused", Severity::Warning));
    assert!(kt_unused_var.suppressed_by_kotlinc_or_code("detekt:style:unused", Severity::Warning));
    assert!(
        kt_unused_var
            .suppressed_by_kotlinc_or_code("detekt:style:UnusedVariable", Severity::Warning)
    );
    assert!(
        !kt_unused_var
            .suppressed_by_kotlinc_or_code("detekt:invented:UnusedVariable", Severity::Warning)
    );
    assert!(
        !kt_unused_var.suppressed_by_kotlinc_or_code("detekt:invented:unused", Severity::Warning)
    );

    // // noinspection: Vlie names, AndroidLint IDs, and codes only.
    assert!(unused_local.suppressed_by_comment("unused", Severity::Warning));
    assert!(unused_local.suppressed_by_comment("J50002", Severity::Warning));
    assert!(!unused_local.suppressed_by_comment("UnusedVariable", Severity::Warning));
    assert!(!unused_local.suppressed_by_comment("PMD.UnusedLocalVariable", Severity::Warning));
    assert!(!unused_local.suppressed_by_comment("all", Severity::Warning));
    assert!(platform.suppressed_by_comment("UnknownNullness", Severity::Warning));
    assert!(platform.suppressed_by_comment("nullness", Severity::Warning));
    assert!(!platform.suppressed_by_comment("NullAway", Severity::Warning));

    // @SuppressLint: AndroidLint IDs and codes only.
    assert!(platform.suppressed_by_android_lint("UnknownNullness", Severity::Warning));
    assert!(platform.suppressed_by_android_lint("K46001", Severity::Warning));
    assert!(!platform.suppressed_by_android_lint("NullAway", Severity::Warning));
    assert!(!raw_type.suppressed_by_android_lint("rawtypes", Severity::Warning));

    // "all": silences configurable vlie_only diagnostics, leaves javac & kotlinc mirrors visible.
    assert!(unused_local.suppressed_by_lint_or_code("all", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("all", Severity::Warning));
    assert!(!unused_local.suppressed_by_lint_or_code("ALL", Severity::Warning));
    assert!(!platform.suppressed_by_kotlinc_or_code("ALL", Severity::Warning));
    assert!(!raw_type.suppressed_by_lint_or_code("all", Severity::Warning));
    assert!(!kt_redundant.suppressed_by_kotlinc_or_code("all", Severity::Warning));
}

/// Every declared vocabulary form applies through the same matching
/// boundary as the catalog, including forms with no current descriptor.
#[test]
fn declared_vocabulary_matches_keyed_names_and_tool_forms() {
    use SuppressionSpelling::{Annotation, Marker};
    use SuppressionTool::*;

    for (tool, declared, accepted, rejected, marker_near_miss) in [
        (
            CheckerFramework,
            "nullness:assignment",
            &["nullness", "nullness:assignment"][..],
            &["nullness:", "nullness:return", "Nullness", "assignment"][..],
            "nullness",
        ),
        (
            Sonar,
            "javasecurity:S123",
            &["javasecurity:S123"],
            &["squid:S123", "java:S123", "javabugs:S123", "S123"],
            "java:S123",
        ),
        (
            Sonar,
            "javabugs:S124",
            &["javabugs:S124"],
            &["squid:S124", "java:S124", "javasecurity:S124", "S124"],
            "squid:S124",
        ),
        (
            Detekt,
            "detekt::UnusedImport",
            &["detekt::UnusedImport"],
            &["UnusedImport", "detekt:UnusedImport", "detekt.UnusedImport"],
            "UnusedImport",
        ),
        (
            Detekt,
            "detekt:style:",
            &["detekt:style:"],
            &["", "detekt:", "detekt."],
            "detekt:",
        ),
        (
            Detekt,
            "detekt:style:UnusedImport:extra",
            &["detekt:style:UnusedImport:extra"],
            &[
                "UnusedImport:extra",
                "detekt:UnusedImport:extra",
                "detekt.UnusedImport:extra",
            ],
            "UnusedImport:extra",
        ),
        (
            Detekt,
            "detekt:UnusedImport",
            &["detekt:UnusedImport"],
            &[
                "UnusedImport",
                "detekt.UnusedImport",
                "detekt:style:UnusedImport",
            ],
            "UnusedImport",
        ),
    ] {
        let names = [SuppressionName {
            tool,
            name: declared,
        }];
        for &name in accepted {
            assert!(Annotation(name).matches(&names), "{declared}: {name}");
        }
        for &name in rejected {
            assert!(!Annotation(name).matches(&names), "{declared}: {name}");
            assert!(
                !Marker {
                    tool,
                    name: Some(name)
                }
                .matches(&names),
                "{declared}: {name}"
            );
        }
        assert!(Marker { tool, name: None }.matches(&names));
        assert!(
            Marker {
                tool,
                name: Some(declared)
            }
            .matches(&names)
        );
        assert!(
            !Marker {
                tool,
                name: Some(marker_near_miss)
            }
            .matches(&names)
        );
        assert!(
            !Marker {
                tool: Vlie,
                name: Some(declared)
            }
            .matches(&names)
        );
    }
}

/// The same declared names select different narrow vocabularies by source.
#[test]
fn inspection_and_android_lint_vocabularies_use_only_their_declared_names() {
    use SuppressionSpelling::{AndroidLint as AndroidEntry, Annotation, Comment, Marker};
    use SuppressionTool::*;
    let names = [
        SuppressionName {
            tool: Vlie,
            name: "Unused",
        },
        SuppressionName {
            tool: AndroidLint,
            name: "AndroidIssue",
        },
        SuppressionName {
            tool: Pmd,
            name: "Rule",
        },
    ];
    assert!(Annotation("PMD.Rule").matches(&names));
    assert!(
        Marker {
            tool: Pmd,
            name: Some("PMD.Rule")
        }
        .matches(&names)
    );
    assert!(Comment("Unused").matches(&names));
    assert!(Comment("AndroidIssue").matches(&names));
    assert!(!Comment("Rule").matches(&names));
    assert!(AndroidEntry("AndroidIssue").matches(&names));
    assert!(!AndroidEntry("Unused").matches(&names));
    assert!(!AndroidEntry("Rule").matches(&names));
    assert!(!Annotation("Unknown").matches(&names));
    assert!(
        !Marker {
            tool: Sonar,
            name: None
        }
        .matches(&names)
    );
}

/// The annotation decision uses the spellings of each declared tool name.
#[test]
fn a_declared_name_takes_its_tool_s_annotation_spellings() {
    use DiagnosticKind::*;

    for (kind, spellings, others) in [
        (
            UnusedLocalVariable,
            &["java:S1481", "squid:S1481"][..],
            &[
                "S1481",
                "squid:",
                "squid:S1482",
                "kotlin:S1481",
                "java:s1481",
            ][..],
        ),
        (
            KUnusedImport,
            &["kotlin:S1128"],
            &["squid:S1128", "java:S1128"],
        ),
        (
            KPlatformTypeCoercion,
            &["nullness", "nullness:assignment"],
            &["nullness:", "tainting:assignment", "nullnes"],
        ),
        (
            UnusedImport,
            &["UnusedImports", "PMD.UnusedImports", "PMD"],
            &["PMD.", "PMD.UnusedImport", "pmd", "PMD:UnusedImports"],
        ),
        (
            KUnusedImport,
            &[
                "detekt:style:UnusedImport",
                "detekt:UnusedImport",
                "detekt.UnusedImport",
                "UnusedImport",
            ],
            &[
                "detekt",
                "style:UnusedImport",
                "detekt:bugs:UnusedImport",
                "detekt.detekt.UnusedImport",
            ],
        ),
        (
            KUnusedImport,
            &["UNUSED_IMPORT", "diktat"],
            &["diktat:UNUSED_IMPORT", "unused_import"],
        ),
        (
            KUnusedImport,
            &["ktlint:standard:no-unused-imports"],
            &["ktlint", "no-unused-imports"],
        ),
        (UnusedTryResource, &["resource"], &["Resource", "eclipse"]),
        (
            OptionalAsFieldOrParameterType,
            &["optional"],
            &["vlie", "Optional"],
        ),
    ] {
        let silenced = |name| match kind.language() {
            vlie_core::Language::Kotlin => {
                kind.suppressed_by_kotlinc_or_code(name, kind.default_severity())
            }
            _ => kind.suppressed_by_lint_or_code(name, kind.default_severity()),
        };
        for spelling in spellings {
            assert!(silenced(spelling), "{kind:?}: {spelling}");
        }
        for other in others.iter().chain(&[""]) {
            assert!(!silenced(other), "{kind:?}: {other}");
        }
    }
}

/// Marker membership is isolated by its tool. Tools without any declaration
/// in the catalog have no effect on a diagnostic.
#[test]
fn a_marker_reaches_the_names_of_its_own_tool() {
    use DiagnosticKind::*;
    use SuppressionTool::*;

    let marked = |kind: DiagnosticKind, tool, name| {
        kind.suppressed_by_marker(tool, name, kind.default_severity())
    };
    assert!(marked(UnusedImport, Checkstyle, None));
    assert!(marked(UnusedImport, Checkstyle, Some("UnusedImports")));
    assert!(!marked(UnusedImport, Checkstyle, Some("unrelated")));
    assert!(!marked(UnusedLocalVariable, Checkstyle, None));
    assert!(!marked(
        UnusedLocalVariable,
        Checkstyle,
        Some("UnusedLocalVariable")
    ));
    assert!(marked(UnusedImport, Pmd, Some("PMD.UnusedImports")));
    assert!(!marked(UnusedImport, Pmd, Some("PMD")));
    assert!(marked(UnusedLocalVariable, Sonar, Some("squid:S1481")));
    assert!(marked(
        KPlatformTypeCoercion,
        CheckerFramework,
        Some("nullness")
    ));
    assert!(!marked(
        KPlatformTypeCoercion,
        CheckerFramework,
        Some("nullness:assignment")
    ));
    for &kind in DiagnosticKind::ALL {
        for tool in [Semgrep, DeepSource] {
            assert!(!marked(kind, tool, None));
        }
        assert!(!marked(kind, Semgrep, Some("example.rule")));
        assert!(!marked(kind, DeepSource, Some("JAVA-E0000")));
    }
}

/// `// vlie:ignore` takes the names of `// noinspection`, and alone every
/// configurable diagnostic no compiler reports.
#[test]
fn a_vlie_marker_takes_the_names_of_a_noinspection_comment() {
    let marked = |kind: DiagnosticKind, name| {
        kind.suppressed_by_marker(SuppressionTool::Vlie, name, kind.default_severity())
    };
    let advice = DiagnosticKind::UnusedLocalVariable;
    for name in [None, Some("J50002"), Some("unused")] {
        assert!(marked(advice, name), "{name:?}");
    }
    for name in ["J50003", "UnusedVariable", "all", ""] {
        assert!(!marked(advice, Some(name)), "{name}");
    }
    // A name Android Lint declares is one of them.
    assert!(marked(
        DiagnosticKind::KPlatformTypeCoercion,
        Some("UnknownNullness")
    ));
    // A compiler's warning stays, by its code too.
    let mirror = DiagnosticKind::StaticAccessThroughInstance;
    assert!(mirror.configurable());
    for name in [None, Some(mirror.code())] {
        assert!(!marked(mirror, name), "{name:?}");
    }
    assert!(!mirror.suppressed_by_marker(
        SuppressionTool::Eclipse,
        Some("static-access"),
        Severity::Warning
    ));
}

/// javac's doclint reads `doclint` and `doclint:<group>,...`, which silence
/// its warnings and not its errors.
#[test]
fn a_doclint_name_silences_the_warnings_of_its_groups() {
    let missing = DiagnosticKind::DocMissingComment;
    let silenced =
        |kind: DiagnosticKind, name| kind.suppressed_by_lint_or_code(name, kind.default_severity());
    for name in ["doclint", "doclint:missing", "doclint:syntax,missing"] {
        assert!(silenced(missing, name), "{name}");
    }
    for name in [
        "doclint:",
        "doclint:syntax",
        "doclint:Missing",
        "missing",
        "-Xdoclint",
    ] {
        assert!(!silenced(missing, name), "{name}");
    }
    let syntax = DiagnosticKind::DocMissingSemicolon;
    assert_eq!(syntax.default_severity(), Severity::Error);
    for name in ["doclint", "doclint:syntax"] {
        assert!(!silenced(syntax, name), "{name}");
    }
    assert!(silenced(syntax, syntax.code()));
    // A warning of no doclint group isn't doclint's.
    assert!(!silenced(DiagnosticKind::RawTypeUse, "doclint"));
}
