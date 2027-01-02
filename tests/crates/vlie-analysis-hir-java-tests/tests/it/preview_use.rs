// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{OBJECT, STRING, enable, file_check, fixture, slices, versions};
use vlie_core::{JavaVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind as K;
use vlie_salsa::LanguageVersions;

const CHECK: &str = "PreviewFeatureUseCheck";

fn set_preview_versions(
    db: &mut vlie_test_mocks::TestDb,
    java: u8,
    compiler: u8,
    preview: bool,
    force_preview: bool,
) {
    let input = LanguageVersions::new(
        db.db(),
        Default::default(),
        TargetVersions {
            java: JavaVersion(java),
            java_compiler: JavaVersion(compiler),
            java_preview: preview,
            java_force_preview: force_preview,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(input);
}

#[test]
fn preview_feature_use_requires_preview_enabled_matching_compiler_or_force_preview_and_lint() {
    let source = "class C { boolean f(Object o) { return o instanceof int n; } }";
    let (mut db, file) = fixture(source, &[OBJECT]);

    for (java, compiler, preview, force, lint_on, expected) in [
        (27, 27, false, false, true, 0),
        (27, 27, true, false, false, 0),
        (27, 27, true, false, true, 1),
        (26, 27, true, false, true, 0),
        (26, 27, true, true, true, 1),
        (22, 22, true, true, true, 0),
    ] {
        set_preview_versions(&mut db, java, compiler, preview, force);
        if lint_on {
            enable(&mut db, &[K::PreviewFeatureUse]);
        } else {
            enable(&mut db, &[]);
        }
        let found = file_check(&db, file, CHECK);
        assert_eq!(
            found.len(),
            expected,
            "java={java} compiler={compiler} preview={preview} force={force} lint={lint_on}: {found:?}"
        );
        if expected == 1 {
            assert_eq!(found[0].kind, K::PreviewFeatureUse);
            assert_eq!(slices(source, &found)[0].trim(), "int n");
        }
    }
}

#[test]
fn multi_label_case_constants_and_type_patterns_report_each_preview_alternative() {
    let source = r#"
        class C {
            int constants(long v) {
                return switch (v) {
                    case 1L, 2L -> 1;
                    default -> 0;
                };
            }
            int patterns(Object o) {
                return switch (o) {
                    case int _, long _ -> 1;
                    default -> 0;
                };
            }
        }
    "#;
    let (mut db, file) = fixture(source, &[OBJECT]);
    versions(&mut db, 27, 27, true);
    enable(&mut db, &[K::PreviewFeatureUse]);
    let found = file_check(&db, file, CHECK);
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["(v)", "1L", "2L", "int _", "long _"]
    );
}

#[test]
fn object_selector_without_boxed_stub_and_type_variable_selector_constant_filtering() {
    // Without `java.lang.Long` in the workspace, `Object` still falls back to
    // permitting `1L` as a preview case constant, whereas a type-variable
    // selector `<T>` cannot convert to `long` and emits no preview warning.
    let source = r#"
        class C {
            int onObject(Object v) {
                return switch (v) {
                    case 1L -> 1;
                    default -> 0;
                };
            }
            <T> int onTypeVar(T v) {
                return switch (v) {
                    case 1L -> 1;
                    default -> 0;
                };
            }
        }
    "#;
    let (mut db, file) = fixture(source, &[OBJECT]);
    versions(&mut db, 27, 27, true);
    enable(&mut db, &[K::PreviewFeatureUse]);
    let found = file_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(slices(source, &found)[0].trim(), "1L");
    assert!(usize::from(found[0].range.start()) < source.find("onTypeVar").unwrap());
}

#[test]
fn bare_primitive_instanceof_without_binding_and_nested_or_record_patterns() {
    let record = "package java.lang; public abstract class Record {}";
    let source = r#"
        record Box(int value) {}
        class C {
            boolean bare(Object o) {
                return o instanceof int;
            }
            int multiRecord(Object o) {
                return switch (o) {
                    case Box(byte _), Box(long _) -> 1;
                    default -> 0;
                };
            }
        }
    "#;
    let (mut db, file) = fixture(source, &[OBJECT, record]);
    versions(&mut db, 27, 27, true);
    enable(&mut db, &[K::PreviewFeatureUse]);
    let found = file_check(&db, file, CHECK);
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["int", "byte _", "long _"]
    );
}

#[test]
fn binary_selector_supertype_admits_preview_case_constant_and_revalidates_on_archive_edit() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};

    let source =
        "class C { int f(p.Tag v) { return switch (v) { case 1L -> 1; default -> 0; }; } }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    versions(&mut db, 27, 27, true);
    enable(&mut db, &[K::PreviewFeatureUse]);

    let make_archive = |implements_tag: bool| {
        let tag = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Tag",
            access_flags: 0x0601,
            ..Default::default()
        });
        let interfaces: &[&str] = if implements_tag { &["p/Tag"] } else { &[] };
        let longs = class_file_bytes(&ClassFileSpec {
            internal_name: "java/lang/Long",
            access_flags: 0x0031,
            interfaces,
            ..Default::default()
        });
        (tag, longs)
    };

    let (tag, longs) = make_archive(true);
    install_class_archive(
        &mut db,
        "preview-selector",
        &[("p/Tag.class", &tag), ("java/lang/Long.class", &longs)],
    );
    let found = file_check(&db, file, CHECK);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(slices(source, &found)[0].trim(), "1L");

    let (tag, longs) = make_archive(false);
    install_class_archive(
        &mut db,
        "preview-selector",
        &[("p/Tag.class", &tag), ("java/lang/Long.class", &longs)],
    );
    assert!(file_check(&db, file, CHECK).is_empty());
}

#[test]
fn editing_primitive_pattern_to_reference_pattern_revalidates_preview_warnings() {
    let source = "class C { boolean f(Object o) { return o instanceof double d; } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING]);
    versions(&mut db, 27, 27, true);
    enable(&mut db, &[K::PreviewFeatureUse]);
    assert_eq!(file_check(&db, file, CHECK).len(), 1);

    db.set_file_text(
        file,
        "class C { boolean f(Object o) { return o instanceof String s; } }",
    );
    assert!(file_check(&db, file, CHECK).is_empty());

    db.set_file_text(file, source);
    assert_eq!(file_check(&db, file, CHECK).len(), 1);
}
