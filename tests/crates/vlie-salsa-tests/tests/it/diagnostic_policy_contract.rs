// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use salsa::Setter as _;
use vlie_core::{JavaVersion, KotlinVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind;

use vlie_diagnostics::SourceOrigin;
use vlie_salsa::*;

#[test]
fn check_enabled_at_respects_config_and_lint_predicate() {
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at("/ws/A.java", "class A {}", Language::Java);
    let kind = DiagnosticKind::UnusedImport;
    let hard = DiagnosticKind::TypeMismatch;
    let enabled = |db: &dyn Db, kind, lint| {
        check_enabled_at(
            db,
            || diagnostics_config_for_file(db, file),
            kind,
            diagnostic_level(db, file, kind),
            || source_origin(db, file),
            || lint,
        )
    };

    // Without config, non-configurable always runs; configurable defers to lint_on.
    assert!(enabled(db.db(), hard, false));
    assert!(enabled(db.db(), kind, true));
    assert!(!enabled(db.db(), kind, false));

    // Disabling the rule turns it off even when lint_on returns true.
    let cfg = DiagnosticsConfig::builder(
        BTreeSet::from([kind.code().to_string()]),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .new(db.db());
    db.db_mut().set_diagnostics_config(cfg);
    assert!(!enabled(db.db(), kind, true));

    // An explicit rule severity override enables it even when lint_on is false.
    cfg.set_disabled_rules(db.db_mut()).to(BTreeSet::new());
    cfg.set_severity_overrides(db.db_mut()).to(BTreeMap::from([(
        kind.code().to_string(),
        Severity::Warning,
    )]));
    assert!(enabled(db.db(), kind, false));
}

#[test]
fn diagnostic_level_and_resolve_target_versions_and_availability_fallback() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("fun f() {}");

    let default_versions = resolve_target_versions(db.db(), file);
    assert_eq!(default_versions, TargetVersions::default());

    let lv = LanguageVersions::new(
        db.db(),
        BTreeMap::from([(
            file,
            TargetVersions {
                java: JavaVersion(17),
                kotlin: KotlinVersion::V2_0,
                ..TargetVersions::default()
            },
        )]),
        TargetVersions::default(),
    );
    db.db_mut().set_language_versions(lv);
    let resolved = resolve_target_versions(db.db(), file);
    assert_eq!(resolved.java, JavaVersion(17));
    assert_eq!(resolved.kotlin, KotlinVersion::V2_0);

    // Kotlinc options override kotlin version and language features.
    let comp = CompilationId {
        module: "m".into(),
        name: "main".into(),
    };
    let fc = FileCompilations::new(
        db.db(),
        BTreeMap::from([(file, comp.clone())]),
        BTreeMap::from([(
            comp,
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&[
                    "-language-version=2.2".to_string(),
                    "-XXLanguage:+ForbidParenthesizedLhsInAssignments".to_string(),
                ]))),
                ..Default::default()
            },
        )]),
    );
    db.db_mut().set_file_compilations(fc);
    let resolved = resolve_target_versions(db.db(), file);
    assert_eq!(resolved.kotlin, KotlinVersion::V2_2);
    assert_eq!(
        diagnostic_level(db.db(), file, DiagnosticKind::KWrappedLhsInAssignment),
        Severity::Error
    );
    assert_eq!(
        diagnostic_level(db.db(), file, DiagnosticKind::TypeMismatch),
        Severity::Error
    );
    assert_eq!(source_origin(db.db(), file), SourceOrigin::Written);
    assert_eq!(
        source_origin(db.db(), FileId::new(999)),
        SourceOrigin::Written
    );
    assert!(is_generated_path(
        db.db(),
        "target/generated-sources/A.java"
    ));
    assert!(!is_generated_path(db.db(), "src/main/java/A.java"));

    // Unknown availability bytes saturate to FullSemantic without panicking.
    assert_eq!(
        AvailabilityLevel::from_u8_for_test(99),
        AvailabilityLevel::FullSemantic
    );
}
