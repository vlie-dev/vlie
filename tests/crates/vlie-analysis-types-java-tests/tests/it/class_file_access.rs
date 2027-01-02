// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_types_java::class_file_access::{ClassFileAccessCheck, InaccessibleTypeUseCheck};
use vlie_diagnostics::DiagnosticKind::*;
use vlie_salsa::Language;

use crate::{assert_kinds, check_file, database, expect};

#[test]
fn source_and_unresolved_names_are_not_unreadable_class_files() {
    expect(
        ClassFileAccessCheck,
        "class A {} class B<T> { A a; T t; Missing m; p.Unknown u; }",
        &[],
    );
    expect(
        ClassFileAccessCheck,
        "class A { class Inner {} } class B { A.Inner i; A.Missing m; }",
        &[],
    );
}

#[test]
fn qualified_top_level_type_must_be_accessible_in_the_callers_package() {
    let mut db = database();
    db.add_file_at(
        "p/Hidden.java",
        "package p; class Hidden {}",
        Language::Java,
    );
    db.add_file_at(
        "p/Visible.java",
        "package p; public class Visible {}",
        Language::Java,
    );
    let source = "package q; class Use { p.Hidden hidden; p.Visible visible; p.Missing other; }";
    let (file, _) = db.add_file_at("q/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
    assert_kinds(&found, &[InaccessibleType], source);
    assert_eq!(found[0].args[0], "Hidden");
    assert_eq!(found[0].args[1], "package-private");
    let source = "package p; class UseHere { p.Hidden hidden; }";
    let (file, _) = db.add_file_at("p/UseHere.java", source, Language::Java);
    let found = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
    assert_kinds(&found, &[], source);
}

#[test]
fn imported_type_access_distinguishes_public_and_package_private_classes() {
    let mut db = database();
    db.add_file_at(
        "p/Hidden.java",
        "package p; class Hidden {}",
        Language::Java,
    );
    db.add_file_at(
        "p/Visible.java",
        "package p; public class Visible {}",
        Language::Java,
    );
    let source = "package q; import p.Hidden; import p.Visible; class Use { Hidden h; Visible v; }";
    let (file, _) = db.add_file_at("q/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
    assert_kinds(&found, &[InaccessibleType], source);
    assert_eq!(found[0].args[0], "Hidden");
}

#[test]
fn imported_private_member_is_only_reachable_inside_its_declaring_nest() {
    let mut db = database();
    let source = "package p; import p.Outer.Secret; class Outer { private static class Secret {} Secret own; class Nested { Secret own; } } class Stranger { Secret other; }";
    let (file, _) = db.add_file_at("p/Outer.java", source, Language::Java);
    let found = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
    assert_kinds(&found, &[InaccessibleType], source);
    assert_eq!(found[0].args[0], "Secret");
    assert_eq!(found[0].args[1], "private");
    assert_eq!(crate::selected_text(source, &found[0]).trim(), "Secret");
    assert_eq!(
        usize::from(found[0].range.end()),
        source.rfind("Secret").unwrap() + "Secret".len()
    );
}

#[test]
fn imported_protected_member_is_accessible_in_subclass_and_its_nested_class() {
    let mut db = database();
    db.add_file_at(
        "p/Outer.java",
        "package p; public class Outer { protected static class Shared {} }",
        Language::Java,
    );
    let source = "package q; import p.Outer.Shared; class Stranger { Shared invalid; } class Child extends p.Outer { Shared valid; class Nested { Shared alsoValid; } }";
    let (file, _) = db.add_file_at("q/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
    assert_kinds(&found, &[InaccessibleType], source);
    assert_eq!(found[0].args[1], "protected");
    assert_eq!(
        usize::from(found[0].range.end()),
        source.find("Shared invalid").unwrap() + "Shared".len()
    );
}

#[test]
fn imported_inaccessible_type_shadowed_by_local_declaration_stays_silent() {
    let mut db = database();
    db.add_file_at(
        "p/Hidden.java",
        "package p; class Hidden {}",
        Language::Java,
    );
    let source = "package q; import p.Hidden; class Use<Hidden> { Hidden t; } class UseLocal { class Hidden {} Hidden h; }";
    let (file, _) = db.add_file_at("q/Use.java", source, Language::Java);
    assert!(check_file(&mut db, file, InaccessibleTypeUseCheck, &[]).is_empty());
}

#[test]
fn imported_type_visibility_changes_when_declaration_is_edited() {
    let mut db = database();
    let (decl, _) = db.add_file_at(
        "p/Hidden.java",
        "package p; class Hidden {}",
        Language::Java,
    );
    let source = "package q; import p.Hidden; class Use { Hidden h; p.Hidden qualified; }";
    let (file, _) = db.add_file_at("q/Use.java", source, Language::Java);
    let initial = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
    assert_kinds(&initial, &[InaccessibleType, InaccessibleType], source);
    db.set_file_text(decl, "package p; public class Hidden {}");
    assert!(check_file(&mut db, file, InaccessibleTypeUseCheck, &[]).is_empty());
    db.set_file_text(decl, "package p; class Hidden {}");
    assert_eq!(
        check_file(&mut db, file, InaccessibleTypeUseCheck, &[]),
        initial
    );
}

#[test]
fn malformed_class_reports_at_the_first_uncompletable_qualified_segment() {
    let mut db = database();
    vlie_test_mocks::install_class_archive(
        &mut db,
        "broken",
        &[
            ("p/Bad.class", b"not a class file"),
            (
                "p/Truncated.class",
                &[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 65, 0],
            ),
        ],
    );
    let source = "package q; class Use { p.Bad bad; p.Truncated truncated; p.Bad.Member nested; p.Absent unknown; }";
    let (file, _) = db.add_java(source);
    let found = check_file(&mut db, file, ClassFileAccessCheck, &[]);
    assert_kinds(&found, &[CannotAccessClassFile; 3], source);
    for (diagnostic, selected, offset) in [
        (&found[0], "p.Bad", source.find(".Bad").unwrap()),
        (&found[1], "p.Truncated", source.find(".Truncated").unwrap()),
        (&found[2], "p.Bad", source.rfind(".Bad").unwrap()),
    ] {
        assert_eq!(crate::selected_text(source, diagnostic).trim(), selected);
        assert_eq!(usize::from(diagnostic.reported_at()), offset);
        assert!(diagnostic.args.is_empty());
    }
}

#[test]
fn malformed_class_is_reported_at_a_simple_imported_or_same_package_name() {
    let mut db = database();
    vlie_test_mocks::install_class_archive(&mut db, "broken", &[("p/Bad.class", b"broken")]);
    let source = "package q; import p.Bad; class Use { Bad value; }";
    let (file, _) = db.add_java(source);
    let found = check_file(&mut db, file, ClassFileAccessCheck, &[]);
    assert_kinds(&found, &[CannotAccessClassFile], source);
    assert_eq!(crate::selected_text(source, &found[0]).trim(), "Bad");
    assert_eq!(
        usize::from(found[0].range.end()),
        source.rfind("Bad").unwrap() + 3
    );
    let source = "package p; class UseHere { Bad a; }";
    let (file, _) = db.add_java(source);
    let found = check_file(&mut db, file, ClassFileAccessCheck, &[]);
    assert_kinds(&found, &[CannotAccessClassFile], source);
    assert_eq!(crate::selected_text(source, &found[0]).trim(), "Bad");
}

#[test]
fn a_shadowing_type_parameter_and_local_type_do_not_load_the_malformed_class() {
    let mut db = database();
    vlie_test_mocks::install_class_archive(&mut db, "broken", &[("p/Bad.class", b"broken")]);
    let source = "package q; import p.Bad; class C<Bad> { Bad value; } class D { void m() { class Bad {} Bad local; } } class E {}";
    let (file, _) = db.add_java(source);
    assert!(check_file(&mut db, file, ClassFileAccessCheck, &[]).is_empty());
}

#[test]
fn missing_member_class_reports_the_missing_prefix_instead_of_the_leaf() {
    use vlie_test_mocks::{ClassFileSpec, InnerClassSpec, class_file_bytes};

    let outer = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Outer",
        inner_classes: &[
            InnerClassSpec {
                internal_name: "p/Outer$Mid",
                outer_internal: Some("p/Outer"),
                inner_simple: Some("Mid"),
                access_flags: 0x0009,
            },
            InnerClassSpec {
                internal_name: "p/Outer$Present",
                outer_internal: Some("p/Outer"),
                inner_simple: Some("Present"),
                access_flags: 0x0009,
            },
        ],
        ..Default::default()
    });
    let present = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Outer$Present",
        inner_classes: &[InnerClassSpec {
            internal_name: "p/Outer$Present",
            outer_internal: Some("p/Outer"),
            inner_simple: Some("Present"),
            access_flags: 0x0009,
        }],
        ..Default::default()
    });
    let mut db = database();
    vlie_test_mocks::install_class_archive(
        &mut db,
        "nested",
        &[
            ("p/Outer.class", &outer),
            ("p/Outer$Present.class", &present),
        ],
    );
    let source = "class Use { p.Outer.Mid missing; p.Outer.Mid.Leaf missingLeaf; p.Outer.Present valid; p.Outer.Unknown unknown; }";
    let (file, _) = db.add_java(source);
    let found = check_file(&mut db, file, ClassFileAccessCheck, &[]);
    assert_kinds(
        &found,
        &[CannotAccessClassFile, CannotAccessClassFile],
        source,
    );
    for (diagnostic, offset) in [
        (&found[0], source.find(".Mid").unwrap()),
        (&found[1], source.rfind(".Mid").unwrap()),
    ] {
        assert_eq!(
            crate::selected_text(source, diagnostic).trim(),
            "p.Outer.Mid"
        );
        assert_eq!(usize::from(diagnostic.reported_at()), offset);
    }
}

#[test]
fn wrong_internal_class_name_differs_from_a_classfile_version_rejection() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes};

    let other = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Other",
        ..Default::default()
    });
    let future = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Future",
        major: 100,
        ..Default::default()
    });
    let mut db = database();
    vlie_test_mocks::install_class_archive(
        &mut db,
        "mixed",
        &[("p/Wrong.class", &other), ("p/Future.class", &future)],
    );
    let source = "class Use { p.Wrong wrong; p.Future future; p.Other unindexed; }";
    let (file, _) = db.add_java(source);
    let found = check_file(&mut db, file, ClassFileAccessCheck, &[]);
    assert_kinds(&found, &[CannotAccessClassFile], source);
    assert_eq!(crate::selected_text(source, &found[0]).trim(), "p.Wrong");
}

#[test]
fn replacing_corrupt_archive_bytes_revalidates_unchanged_source() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes};

    let mut db = database();
    let source = "class Use { p.Value value; }";
    let (file, _) = db.add_java(source);
    vlie_test_mocks::install_class_archive(&mut db, "class-path", &[("p/Value.class", b"broken")]);
    let first = check_file(&mut db, file, ClassFileAccessCheck, &[]);
    assert_kinds(&first, &[CannotAccessClassFile], source);
    let value = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Value",
        ..Default::default()
    });
    vlie_test_mocks::install_class_archive(&mut db, "class-path", &[("p/Value.class", &value)]);
    assert!(check_file(&mut db, file, ClassFileAccessCheck, &[]).is_empty());
    vlie_test_mocks::install_class_archive(
        &mut db,
        "class-path",
        &[("p/Value.class", b"broken again")],
    );
    assert_eq!(check_file(&mut db, file, ClassFileAccessCheck, &[]), first);
}

#[test]
fn binary_package_private_access_reports_only_in_other_packages() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes};

    let hidden = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Hidden",
        access_flags: 0x0020,
        ..Default::default()
    });
    let visible = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Visible",
        ..Default::default()
    });
    let mut db = database();
    vlie_test_mocks::install_class_archive(
        &mut db,
        "access",
        &[("p/Hidden.class", &hidden), ("p/Visible.class", &visible)],
    );
    let source = "package q; import p.Hidden; class Use { Hidden imported; p.Hidden qualified; p.Visible accessible; }";
    let (file, _) = db.add_java(source);
    let found = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
    assert_kinds(&found, &[InaccessibleType, InaccessibleType], source);
    for diagnostic in found.iter() {
        assert_eq!(diagnostic.args[0], "Hidden");
        assert_eq!(diagnostic.args[1], "package-private");
    }
    let source = "package p; class UseHere { Hidden a; p.Hidden b; }";
    let (file, _) = db.add_java(source);
    assert!(check_file(&mut db, file, InaccessibleTypeUseCheck, &[]).is_empty());
}

#[test]
fn permits_type_reports_only_when_target_release_parses_the_clause() {
    use vlie_core::{JavaVersion, TargetVersions};
    use vlie_salsa::LanguageVersions;

    let mut db = database();
    vlie_test_mocks::install_class_archive(&mut db, "broken", &[("p/Bad.class", b"broken")]);
    let source = "sealed class Base permits p.Bad { p.Bad field; }";
    let (file, _) = db.add_java(source);
    // A preview release parses permits only when it is the compiler's own release.
    for (release, compiler, expected) in [(17, 27, 2), (15, 15, 2), (15, 27, 1), (14, 14, 1)] {
        let versions = LanguageVersions::new(
            db.db(),
            Default::default(),
            TargetVersions {
                java: JavaVersion(release),
                java_compiler: JavaVersion(compiler),
                ..Default::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        let found = check_file(&mut db, file, ClassFileAccessCheck, &[]);
        assert_kinds(&found, &vec![CannotAccessClassFile; expected], source);
        assert_eq!(
            usize::from(found.last().unwrap().range.end()),
            source.rfind("Bad").unwrap() + 3
        );
    }
}

#[test]
fn each_compilation_reads_its_own_archive_copy_for_classfile_access() {
    use std::{collections::BTreeMap, sync::Arc};
    use vlie_salsa::{Compilation, CompilationId, FileCompilations};
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};

    let mut db = database();
    install_class_archive(&mut db, "broken-copy", &[("p/Value.class", b"broken")]);
    let broken_path = db.db().classpath().unwrap().jars(db.db())[0].path.clone();
    let healthy = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Value",
        ..Default::default()
    });
    install_class_archive(&mut db, "healthy-copy", &[("p/Value.class", &healthy)]);
    let healthy_path = db
        .db()
        .classpath()
        .unwrap()
        .jars(db.db())
        .iter()
        .find(|jar| jar.path != broken_path)
        .unwrap()
        .path
        .clone();
    let source = "class Use { p.Value value; }";
    let (a, a_id) = db.add_file_at("a/Use.java", source, Language::Java);
    let (b, b_id) = db.add_file_at("b/Use.java", source, Language::Java);
    let ca = CompilationId {
        module: ":a".into(),
        name: "main".into(),
    };
    let cb = CompilationId {
        module: ":b".into(),
        name: "main".into(),
    };
    let input = FileCompilations::new(
        db.db(),
        BTreeMap::from([(a_id, ca.clone()), (b_id, cb.clone())]),
        BTreeMap::from([
            (
                ca,
                Compilation {
                    archives: Some(Arc::from([broken_path])),
                    ..Default::default()
                },
            ),
            (
                cb,
                Compilation {
                    archives: Some(Arc::from([healthy_path])),
                    ..Default::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(input);
    assert_kinds(
        &check_file(&mut db, a, ClassFileAccessCheck, &[]),
        &[CannotAccessClassFile],
        source,
    );
    assert!(check_file(&mut db, b, ClassFileAccessCheck, &[]).is_empty());
}

#[test]
fn qualified_package_access_uses_lexical_type_identity_before_package_lookup() {
    let mut db = database();
    db.add_file_at(
        "p/Hidden.java",
        "package p; class Hidden {}",
        Language::Java,
    );
    let source = "package q; class Use { static class p { static class Hidden {} } p.Hidden member; } class Holder { static class Hidden {} } class Generic<p extends Holder> { p.Hidden member; } class Other { void m() { class p { static class Hidden {} } p.Hidden local; } p.Hidden inaccessible; }";
    let (file, _) = db.add_file_at("q/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
    assert_kinds(&found, &[InaccessibleType], source);
    assert_eq!(crate::selected_text(source, &found[0]).trim(), "p.Hidden");
    assert_eq!(
        usize::from(found[0].range.end()),
        source.rfind("p.Hidden").unwrap() + "p.Hidden".len()
    );
}

#[test]
fn inaccessible_qualified_binary_type_revalidates_after_class_archive_replacement() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};
    let hidden = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Hidden",
        access_flags: 0x0020,
        ..Default::default()
    });
    let visible = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Hidden",
        access_flags: 0x0021,
        ..Default::default()
    });
    let mut db = database();
    install_class_archive(&mut db, "visibility", &[("p/Hidden.class", &hidden)]);
    let source = "package q; class Use { p.Hidden value; }";
    let (file, _) = db.add_file_at("q/Use.java", source, Language::Java);
    assert_kinds(
        &check_file(&mut db, file, InaccessibleTypeUseCheck, &[]),
        &[InaccessibleType],
        source,
    );
    install_class_archive(&mut db, "visibility", &[("p/Hidden.class", &visible)]);
    assert!(check_file(&mut db, file, InaccessibleTypeUseCheck, &[]).is_empty());
}

#[test]
fn imported_binary_type_visibility_revalidates_without_changing_the_import() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};
    let mut db = database();
    let source = "package q; import p.Hidden; class Use { Hidden value; }";
    let (file, _) = db.add_file_at("q/Use.java", source, Language::Java);
    for (access_flags, expected) in [(0x0021, 0), (0x0020, 1), (0x0021, 0)] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Hidden",
            access_flags,
            ..Default::default()
        });
        install_class_archive(&mut db, "import-visibility", &[("p/Hidden.class", &bytes)]);
        let found = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
        assert_kinds(&found, &vec![InaccessibleType; expected], source);
    }
}

#[test]
fn enum_member_type_access_uses_its_own_visibility_not_the_platform_namesake() {
    let mut db = database();
    db.add_file_at(
        "java/lang/String.java",
        "package java.lang; public class String {}",
        Language::Java,
    );
    let (target, _) = db.add_file_at(
        "p/E.java",
        "package p; public enum E { ONE; static class String {} }",
        Language::Java,
    );
    let source =
        "package q; import p.E.String; class Use { String nested; java.lang.String platform; }";
    let (file, _) = db.add_file_at("q/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
    assert_kinds(&found, &[InaccessibleType], source);
    db.set_file_text(
        target,
        "package p; public enum E { ONE; public static class String {} }",
    );
    assert!(check_file(&mut db, file, InaccessibleTypeUseCheck, &[]).is_empty());
}

#[test]
fn annotated_qualified_segments_report_unreadable_class_once_at_outer_type() {
    use vlie_test_mocks::{ClassFileSpec, InnerClassSpec, class_file_bytes, install_class_archive};

    let outer = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Outer",
        signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
        inner_classes: &[InnerClassSpec {
            internal_name: "p/Outer$Mid",
            outer_internal: Some("p/Outer"),
            inner_simple: Some("Mid"),
            access_flags: 0x0001,
        }],
        ..Default::default()
    });
    let mut db = database();
    install_class_archive(
        &mut db,
        "annotated-broken",
        &[("p/Bad.class", b"corrupt"), ("p/Outer.class", &outer)],
    );
    let source = "@interface Mark {} class Use { p.@Mark Bad first; p.Bad<Use>.Member second; p.Outer<Use>.Mid third; }";
    let (file, _) = db.add_java(source);
    let found = check_file(&mut db, file, ClassFileAccessCheck, &[]);
    assert_kinds(&found, &[CannotAccessClassFile; 3], source);
    assert_eq!(
        crate::selected_text(source, &found[0]).trim(),
        "p.@Mark Bad"
    );
    assert_eq!(crate::selected_text(source, &found[1]).trim(), "p.Bad");
    assert_eq!(
        crate::selected_text(source, &found[2]).trim(),
        "p.Outer<Use>.Mid"
    );
}

#[test]
fn unread_permits_clause_skips_inaccessible_type_until_release_parses_permits() {
    use vlie_core::{JavaVersion, TargetVersions};
    use vlie_salsa::LanguageVersions;

    let mut db = database();
    db.add_file_at(
        "p/Hidden.java",
        "package p; final class Hidden extends q.Base {}",
        Language::Java,
    );
    let source = "package q; public sealed class Base permits p.Hidden { p.Hidden field; }";
    let (file, _) = db.add_file_at("q/Base.java", source, Language::Java);
    for (release, compiler, expected) in [(14, 14, 1), (17, 25, 2)] {
        let versions = LanguageVersions::new(
            db.db(),
            Default::default(),
            TargetVersions {
                java: JavaVersion(release),
                java_compiler: JavaVersion(compiler),
                ..Default::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        let found = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
        assert_kinds(&found, &vec![InaccessibleType; expected], source);
    }
}

#[test]
fn kotlin_top_level_private_class_reports_inaccessible_when_package_qualified_from_java() {
    let mut db = database();
    db.add_file_at(
        "repro/PrivateTypes.kt",
        "package repro\nprivate class Helper\nprivate enum class Mode { A }",
        Language::Kotlin,
    );
    let cross_pkg =
        "package other; class Use { repro.Helper helper; void accept(repro.Mode mode) {} }";
    let (cross_file, _) = db.add_file_at("other/Use.java", cross_pkg, Language::Java);
    let found = check_file(&mut db, cross_file, InaccessibleTypeUseCheck, &[]);
    assert_kinds(&found, &[InaccessibleType, InaccessibleType], cross_pkg);
    assert_eq!(found[0].args[0], "Helper");
    assert_eq!(found[0].args[1], "package-private");
    assert_eq!(found[1].args[0], "Mode");
    assert_eq!(found[1].args[1], "package-private");

    let same_pkg = "package repro; class Same { repro.Helper helper; repro.Mode mode; }";
    let (same_file, _) = db.add_file_at("repro/Same.java", same_pkg, Language::Java);
    assert!(check_file(&mut db, same_file, InaccessibleTypeUseCheck, &[]).is_empty());
}

#[test]
fn unnamed_package_callers_report_private_protected_and_package_private_imports() {
    let mut db = database();
    db.add_file_at(
        "p/Hidden.java",
        "package p; class Hidden {}",
        Language::Java,
    );
    db.add_file_at(
        "p/Outer.java",
        "package p; public class Outer { private static class Secret {} protected static class Shared {} }",
        Language::Java,
    );
    let source = "import p.Hidden; import p.Outer.Secret; import p.Outer.Shared; class Stranger { Hidden a; p.Hidden b; Secret c; Shared d; } class Sub extends p.Outer { Shared ok; record Nested(Shared alsoOk) {} }";
    let (file, _) = db.add_file_at("Use.java", source, Language::Java);
    let found = check_file(&mut db, file, InaccessibleTypeUseCheck, &[]);
    assert_kinds(&found, &[InaccessibleType; 4], source);
    let reasons: Vec<_> = found
        .iter()
        .map(|d| (d.args[0].as_str(), d.args[1].as_str()))
        .collect();
    assert_eq!(
        reasons,
        [
            ("Hidden", "package-private"),
            ("Hidden", "package-private"),
            ("Secret", "private"),
            ("Shared", "protected"),
        ]
    );
}

#[test]
fn static_and_wildcard_imports_do_not_double_report_at_simple_type_uses() {
    use vlie_analysis_semantic_context::semantic::SemanticCheck;

    assert_eq!(ClassFileAccessCheck.name(), "ClassFileAccessCheck");
    assert_eq!(ClassFileAccessCheck.codes(), &[CannotAccessClassFile]);
    assert_eq!(InaccessibleTypeUseCheck.name(), "InaccessibleTypeUseCheck");
    assert_eq!(InaccessibleTypeUseCheck.codes(), &[InaccessibleType]);

    let mut db = database();
    db.add_file_at(
        "p/Outer.java",
        "package p; public class Outer { public static int Shared = 1; static class OnlyInP {} }",
        Language::Java,
    );
    let source = "package q; import p.*; import static p.Outer.Shared; class Use { Shared unresolvedType; OnlyInP hidden; Unimported missing; }";
    let (file, _) = db.add_file_at("q/Use.java", source, Language::Java);
    assert!(check_file(&mut db, file, InaccessibleTypeUseCheck, &[]).is_empty());
}
