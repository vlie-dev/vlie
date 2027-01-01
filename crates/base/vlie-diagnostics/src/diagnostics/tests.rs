// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

mod params_probe {
    use crate::diagnostics::descriptor::{Counterpart, DiagnosticTag, JavacStage, LevelRule};
    use crate::diagnostics::kind::diagnostics;
    use crate::diagnostics::severity::Severity;

    diagnostics! {
        Plain = "J60998" => vlie_only, "plain", level = Warning, default = off;
        Parameterized = "J60999" => vlie_only, "parameterized", level = Warning, default = off,
            params = ["pattern": String, "max": Int, "strict": Bool, "order": List];
    }
}

#[test]
fn descriptor_declares_typed_parameter_schema() {
    let plain = params_probe::DiagnosticKind::Plain;
    let parameterized = params_probe::DiagnosticKind::Parameterized;
    assert_eq!(params_probe::DiagnosticKind::ALL, &[plain, parameterized]);
    assert_eq!(plain.code(), "J60998");
    assert_eq!(parameterized.code(), "J60999");
    assert_eq!(parameterized.category(), Category::NamingConventions);
    assert_eq!(parameterized.name(), "Parameterized");
    assert_eq!(parameterized.message(), "parameterized");
    assert_eq!(
        parameterized.level_rule(),
        LevelRule::Fixed(Severity::Warning)
    );
    assert_eq!(parameterized.counterpart(), Counterpart::VlieOnly);
    assert!(!parameterized.enabled_by_default());
    assert!(!parameterized.mandatory_javac_warning());
    assert_eq!(parameterized.doclint_group(), None);
    assert_eq!(parameterized.tag(), None);
    assert_eq!(parameterized.javac_lint(), None);
    assert_eq!(parameterized.javac_stage(), None);
    assert!(plain.params().is_empty());
    assert!(parameterized.suppression_names().is_empty());
    assert_eq!(
        parameterized.params(),
        &[
            RuleParamSpec {
                name: "pattern",
                param_type: RuleParamType::String,
            },
            RuleParamSpec {
                name: "max",
                param_type: RuleParamType::Int,
            },
            RuleParamSpec {
                name: "strict",
                param_type: RuleParamType::Bool,
            },
            RuleParamSpec {
                name: "order",
                param_type: RuleParamType::List,
            },
        ]
    );
    assert_eq!(
        params_probe::DiagnosticKind::from_code("J60999"),
        Some(parameterized)
    );
    assert_eq!(params_probe::DiagnosticKind::from_code("J00000"), None);
}


mod error_level {
    use crate::diagnostics::descriptor::{Counterpart, DiagnosticTag, JavacStage, LevelRule};
    use crate::diagnostics::kind::diagnostics;
    use crate::diagnostics::severity::Severity;

    diagnostics! {
        Probe = "J01999" => javac["probe"], "probe";
    }
}

mod warning_level {
    use crate::diagnostics::descriptor::{Counterpart, DiagnosticTag, JavacStage, LevelRule};
    use crate::diagnostics::kind::diagnostics;
    use crate::diagnostics::severity::Severity;

    diagnostics! {
        Probe = "J01999" => javac["probe"], "probe", level = Warning;
    }
}

mod default_off_probe {
    use crate::diagnostics::descriptor::{Counterpart, DiagnosticTag, JavacStage, LevelRule};
    use crate::diagnostics::kind::diagnostics;
    use crate::diagnostics::severity::Severity;

    diagnostics! {
        OffAdvisory = "K46999" => vlie_only, "off advisory", theme = UnusedCode, level = Hint, default = off;
    }
}

/// REQ-3415, REQ-3417: `diagnostics!` supports `default = off` on any
/// descriptor independently of `javac_lint` (advisories and Kotlin warnings).
#[test]
fn non_javac_lint_descriptor_can_declare_default_off() {
    let off = default_off_probe::DiagnosticKind::OffAdvisory;
    assert_eq!(default_off_probe::DiagnosticKind::ALL, &[off]);
    assert_eq!(off.code(), "K46999");
    // REQ-3416. Moving the rule leaves the original theme digits intact.
    assert_eq!(off.category(), Category::UnusedCode);
    assert_eq!(Category::from_mm(46), Some(Category::Nullness));
    assert_eq!(off.name(), "OffAdvisory");
    assert_eq!(off.message(), "off advisory");
    assert_eq!(off.counterpart(), Counterpart::VlieOnly);
    assert_eq!(off.javac_lint(), None);
    assert_eq!(off.level_rule(), LevelRule::Fixed(Severity::Hint));
    assert!(!off.enabled_by_default());
    assert!(!off.mandatory_javac_warning());
    assert_eq!(off.doclint_group(), None);
    assert_eq!(off.tag(), None);
    assert_eq!(off.javac_stage(), None);
    assert_eq!(off.suppression_names(), &[]);
    assert_eq!(
        default_off_probe::DiagnosticKind::from_code("K46999"),
        Some(off)
    );
    assert!(off.params().is_empty());
}

/// Criterion 3, REQ-3400: a descriptor's level is a field of its own, so
/// changing it from error to warning leaves the code, and every other field,
/// as it was.
#[test]
fn changing_a_level_changes_no_code() {
    let error = error_level::DiagnosticKind::Probe;
    let warning = warning_level::DiagnosticKind::Probe;
    assert_eq!(error.level_rule().base(), Severity::Error);
    assert_eq!(warning.level_rule().base(), Severity::Warning);
    assert_eq!(error_level::DiagnosticKind::ALL, &[error]);
    assert_eq!(warning_level::DiagnosticKind::ALL, &[warning]);
    assert_eq!(error.code(), warning.code());
    assert_eq!(error.category(), Category::Syntax);
    assert_eq!(warning.category(), error.category());
    assert_eq!(error.name(), warning.name());
    assert_eq!(error.message(), warning.message());
    assert_eq!(error.counterpart(), warning.counterpart());
    assert_eq!(error.enabled_by_default(), warning.enabled_by_default());
    assert_eq!(
        error.mandatory_javac_warning(),
        warning.mandatory_javac_warning()
    );
    assert_eq!(error.suppression_names(), warning.suppression_names());
    assert_eq!(error.doclint_group(), warning.doclint_group());
    assert_eq!(error.tag(), warning.tag());
    assert_eq!(error.javac_lint(), warning.javac_lint());
    assert_eq!(error.javac_stage(), warning.javac_stage());
    assert_eq!(
        error_level::DiagnosticKind::from_code("J01999"),
        Some(error)
    );
    assert_eq!(
        warning_level::DiagnosticKind::from_code("J01999"),
        Some(warning)
    );
    assert_eq!(error.params(), warning.params());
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

    // Sonar javasecurity:S / javabugs:S and exact Checker Framework checker:key forms.
    const EXTRA_SONAR_AND_CF: &[SuppressionName] = &[
        SuppressionName {
            tool: SuppressionTool::Sonar,
            name: "javasecurity:S2083",
        },
        SuppressionName {
            tool: SuppressionTool::Sonar,
            name: "javabugs:S6417",
        },
        SuppressionName {
            tool: SuppressionTool::CheckerFramework,
            name: "nullness:assignment",
        },
    ];
    let custom = SuppressionIndex::build_from([(unused_local, EXTRA_SONAR_AND_CF)]);
    assert!(custom.matches_annotation(unused_local, "javasecurity:S2083"));
    assert!(!custom.matches_annotation(dead_store, "javasecurity:S2083"));
    assert!(custom.matches_annotation(unused_local, "javabugs:S6417"));
    assert!(!custom.matches_annotation(dead_store, "javabugs:S6417"));
    assert!(custom.matches_annotation(unused_local, "nullness:assignment"));
    assert!(custom.matches_annotation(unused_local, "nullness"));
    assert!(!custom.matches_annotation(unused_local, "nullness:dereference"));
    assert!(!custom.matches_annotation(dead_store, "nullness"));
}


/// Marker membership is isolated by tool, including tools whose rule names
/// are represented in the catalog only as their diagnostics are implemented.
#[test]
fn marker_suppression_membership_is_tool_scoped() {
    use super::{SuppressionIndex, SuppressionName, SuppressionTool};
    const NAMES: &[SuppressionName] = &[
        SuppressionName {
            tool: SuppressionTool::Semgrep,
            name: "example.rule",
        },
        SuppressionName {
            tool: SuppressionTool::DeepSource,
            name: "JAVA-E0000",
        },
        SuppressionName {
            tool: SuppressionTool::Checkstyle,
            name: "UnusedImports",
        },
    ];
    let kind = DiagnosticKind::UnusedImport;
    let other = DiagnosticKind::UnusedLocalVariable;
    let index = SuppressionIndex::build_from([(kind, NAMES)]);
    for entry in NAMES {
        assert!(index.matches_marker(kind, entry.tool, None));
        assert!(index.matches_marker(kind, entry.tool, Some(entry.name)));
        assert!(!index.matches_marker(other, entry.tool, None));
        assert!(!index.matches_marker(kind, entry.tool, Some("unrelated")));
        assert!(!index.matches_marker(kind, SuppressionTool::Pmd, Some(entry.name)));
    }
}

