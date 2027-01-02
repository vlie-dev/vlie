// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for names_annotation across Java and Kotlin scopes and aliases.

use super::*;

#[test]
fn names_annotation_covers_qualified_packages_imports_scope_shadowing_and_inner_origin() {
    let mut fixture = TestDb::new();
    fixture.add_java("package other; public @interface ValueBased {}");
    let (_, default_pkg_file) = fixture.add_java("class InDefault {}");
    let (_, same_pkg_file) = fixture.add_java("package jdk.internal; class InJdkInternal {}");
    let (_, single_imp_file) = fixture.add_java(
        "package p1;
         import jdk.internal.ValueBased;
         class WithSingle {
             void m() {
                 class Local {
                     <T> void inner() {}
                 }
             }
         }",
    );
    let (_, star_imp_file) = fixture.add_java(
        "package p2;
         import jdk.internal.*;
         class WithStar {}",
    );
    let (_, no_imp_file) = fixture.add_java(
        "package p3;
         class NoImport {
             @interface ValueBased {}
         }",
    );
    let (_, nested_shadow_file) = fixture.add_java(
        "package p4;
         import jdk.internal.*;
         class NestedShadow {
             @interface ValueBased {}
         }",
    );
    fixture.seal_workspace();
    let db = fixture.db();

    let default_cls = TypeId::new(
        db,
        DeclOrigin::Source(default_pkg_file),
        FqName::from_segments("", &["InDefault"]),
    );
    let same_pkg_cls = TypeId::new(
        db,
        DeclOrigin::Source(same_pkg_file),
        FqName::from_segments("jdk.internal", &["InJdkInternal"]),
    );
    let single_cls = TypeId::new(
        db,
        DeclOrigin::Source(single_imp_file),
        FqName::from_segments("p1", &["WithSingle"]),
    );
    let star_cls = TypeId::new(
        db,
        DeclOrigin::Source(star_imp_file),
        FqName::from_segments("p2", &["WithStar"]),
    );
    let no_imp_cls = TypeId::new(
        db,
        DeclOrigin::Source(no_imp_file),
        FqName::from_segments("p3", &["NoImport"]),
    );
    let nested_shadow_cls = TypeId::new(
        db,
        DeclOrigin::Source(nested_shadow_file),
        FqName::from_segments("p4", &["NestedShadow"]),
    );

    let qual_match = make_annotation(Some(&["jdk", "internal"]), "ValueBased");
    let qual_wrong_pkg = make_annotation(Some(&["com", "other"]), "ValueBased");
    let qual_wrong_name = make_annotation(Some(&["jdk", "internal"]), "Other");
    let bare_vb = make_annotation(None, "ValueBased");
    let bare_other = make_annotation(None, "VB");

    // Qualified match and mismatches.
    assert!(names_annotation(
        db,
        no_imp_cls,
        Some(no_imp_cls),
        &qual_match,
        "jdk.internal",
        "ValueBased"
    ));
    assert!(!names_annotation(
        db,
        no_imp_cls,
        Some(no_imp_cls),
        &qual_wrong_pkg,
        "jdk.internal",
        "ValueBased"
    ));
    assert!(!names_annotation(
        db,
        no_imp_cls,
        Some(no_imp_cls),
        &qual_wrong_name,
        "jdk.internal",
        "ValueBased"
    ));

    // Default package match vs named package mismatch.
    assert!(names_annotation(
        db,
        default_cls,
        Some(default_cls),
        &bare_vb,
        "",
        "ValueBased"
    ));
    assert!(!names_annotation(
        db,
        same_pkg_cls,
        Some(same_pkg_cls),
        &bare_vb,
        "",
        "ValueBased"
    ));

    // Named package match vs different package without import.
    assert!(names_annotation(
        db,
        same_pkg_cls,
        Some(same_pkg_cls),
        &bare_vb,
        "jdk.internal",
        "ValueBased"
    ));
    assert!(!names_annotation(
        db,
        no_imp_cls,
        None,
        &bare_vb,
        "jdk.internal",
        "ValueBased"
    ));

    // Single-type import and star import.
    assert!(names_annotation(
        db,
        single_cls,
        Some(single_cls),
        &bare_vb,
        "jdk.internal",
        "ValueBased"
    ));
    assert!(names_annotation(
        db,
        star_cls,
        Some(star_cls),
        &bare_vb,
        "jdk.internal",
        "ValueBased"
    ));

    // Scope shadowing by nested annotation interface (class_path.len() == 2 != 1).
    assert!(!names_annotation(
        db,
        nested_shadow_cls,
        Some(nested_shadow_cls),
        &bare_vb,
        "jdk.internal",
        "ValueBased"
    ));

    // Java file with non-matching simple name always returns false.
    assert!(!names_annotation(
        db,
        single_cls,
        Some(single_cls),
        &bare_other,
        "jdk.internal",
        "ValueBased"
    ));

    // InnerMethodTypeParams origin unwraps through Local to its declaring file.
    let m_fn = FunctionLoc::of_member(db, single_imp_file, ItemLoc::top_level(0), 0);
    let inner_fn = m_fn.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(0),
        },
    );
    let (_, inner_owner) = function_type_params(db, inner_fn).expect("inner owner");
    assert!(names_annotation(
        db,
        inner_owner,
        None,
        &bare_vb,
        "jdk.internal",
        "ValueBased"
    ));

    // Non-source origin (Error) with bare annotation and no scope returns false.
    let err_owner = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p1", &["Err"]));
    assert!(!names_annotation(
        db,
        err_owner,
        None,
        &bare_vb,
        "jdk.internal",
        "ValueBased"
    ));
    // Qualified still matches by package segments when unresolved.
    assert!(names_annotation(
        db,
        err_owner,
        None,
        &qual_match,
        "jdk.internal",
        "ValueBased"
    ));
}

#[test]
fn names_annotation_kotlin_aliased_import_unresolved_resolved_and_negative_cases() {
    // Part 1: Unresolved target (no jdk.internal.ValueBased in workspace).
    {
        let mut fixture = TestDb::new();
        let (_, good_kt) = fixture.add_kotlin(
            "package p
             import jdk.internal.ValueBased as VB
             @VB class GoodAliased",
        );
        let (_, wrong_pkg_kt) = fixture.add_kotlin(
            "package p2
             import other.ValueBased as VB
             @VB class WrongPkgAliased",
        );
        let (_, wrong_simple_kt) = fixture.add_kotlin(
            "package p3
             import jdk.internal.Other as VB
             @VB class WrongSimpleAliased",
        );
        let (_, java_file) = fixture.add_java(
            "package p4;
             import jdk.internal.ValueBased;
             class JavaHost {}",
        );
        fixture.seal_workspace();
        let db = fixture.db();

        let good_cls = TypeId::new(
            db,
            DeclOrigin::Source(good_kt),
            FqName::from_segments("p", &["GoodAliased"]),
        );
        let wrong_pkg_cls = TypeId::new(
            db,
            DeclOrigin::Source(wrong_pkg_kt),
            FqName::from_segments("p2", &["WrongPkgAliased"]),
        );
        let wrong_simple_cls = TypeId::new(
            db,
            DeclOrigin::Source(wrong_simple_kt),
            FqName::from_segments("p3", &["WrongSimpleAliased"]),
        );
        let java_cls = TypeId::new(
            db,
            DeclOrigin::Source(java_file),
            FqName::from_segments("p4", &["JavaHost"]),
        );

        let bare_vb_alias = make_annotation(None, "VB");
        let qual_vb_alias = make_annotation(Some(&["jdk", "internal"]), "VB");

        assert!(names_annotation(
            db,
            good_cls,
            Some(good_cls),
            &bare_vb_alias,
            "jdk.internal",
            "ValueBased"
        ));
        assert!(names_annotation(
            db,
            good_cls,
            None,
            &bare_vb_alias,
            "jdk.internal",
            "ValueBased"
        ));
        // Qualified annotation with alias name never matches.
        assert!(!names_annotation(
            db,
            good_cls,
            Some(good_cls),
            &qual_vb_alias,
            "jdk.internal",
            "ValueBased"
        ));
        // Wrong package alias -> false.
        assert!(!names_annotation(
            db,
            wrong_pkg_cls,
            Some(wrong_pkg_cls),
            &bare_vb_alias,
            "jdk.internal",
            "ValueBased"
        ));
        // Wrong simple name alias -> false.
        assert!(!names_annotation(
            db,
            wrong_simple_cls,
            Some(wrong_simple_cls),
            &bare_vb_alias,
            "jdk.internal",
            "ValueBased"
        ));
        // Java file with alias name -> false.
        assert!(!names_annotation(
            db,
            java_cls,
            Some(java_cls),
            &bare_vb_alias,
            "jdk.internal",
            "ValueBased"
        ));
    }

    // Part 2: Resolved target (jdk.internal.ValueBased and other.ValueBased exist in workspace).
    {
        let mut fixture = TestDb::new();
        fixture.add_kotlin("package jdk.internal; annotation class ValueBased");
        fixture.add_kotlin("package other; annotation class ValueBased");
        let (_, good_kt) = fixture.add_kotlin(
            "package p
             import jdk.internal.ValueBased as VB
             @VB class ResolvedGood",
        );
        let (_, wrong_pkg_kt) = fixture.add_kotlin(
            "package p2
             import other.ValueBased as VB
             @VB class ResolvedWrongPkg",
        );
        let (_, java_resolved) = fixture.add_java(
            "package p3;
             import jdk.internal.ValueBased;
             class ResolvedJava {}",
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let good_view = ClassViewKey::of_file(db, good_kt);
        let wrong_view = ClassViewKey::of_file(db, wrong_pkg_kt);

        let good_cls =
            resolve_type_id_in_view(db, good_view, "p", "ResolvedGood").expect("ResolvedGood");
        let wrong_cls = resolve_type_id_in_view(db, wrong_view, "p2", "ResolvedWrongPkg")
            .expect("ResolvedWrongPkg");
        let java_cls = TypeId::new(
            db,
            DeclOrigin::Source(java_resolved),
            FqName::from_segments("p3", &["ResolvedJava"]),
        );

        let bare_vb_alias = make_annotation(None, "VB");
        let bare_vb = make_annotation(None, "ValueBased");

        // Resolved Kotlin alias matches jdk.internal.ValueBased.
        assert!(names_annotation(
            db,
            good_cls,
            Some(good_cls),
            &bare_vb_alias,
            "jdk.internal",
            "ValueBased"
        ));
        assert!(is_value_based(db, good_view, good_cls));

        // Resolved Kotlin alias pointing to other.ValueBased returns false.
        assert!(!names_annotation(
            db,
            wrong_cls,
            Some(wrong_cls),
            &bare_vb_alias,
            "jdk.internal",
            "ValueBased"
        ));
        assert!(!is_value_based(db, wrong_view, wrong_cls));

        // Resolved Java single-type import matches exact simple name, rejects alias name.
        assert!(names_annotation(
            db,
            java_cls,
            Some(java_cls),
            &bare_vb,
            "jdk.internal",
            "ValueBased"
        ));
        assert!(!names_annotation(
            db,
            java_cls,
            Some(java_cls),
            &bare_vb_alias,
            "jdk.internal",
            "ValueBased"
        ));
    }
}
