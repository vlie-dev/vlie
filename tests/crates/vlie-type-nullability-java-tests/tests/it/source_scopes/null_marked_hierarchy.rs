// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Module, package, nested class, conflicting scope, and bytecode `@NullMarked` tests.

use super::*;

// ── 1. Module / Package / Enclosing Class Hierarchy (`java_null_marked`) ─────

#[test]
fn module_package_and_nested_class_hierarchy_overrides_outermost_to_innermost() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_stubs(&mut fixture);

    add_java_files(
        &mut fixture,
        &[
            (
                "modA/module-info.java",
                "@org.jspecify.annotations.NullMarked\nmodule mod.a {}",
            ),
            (
                "modA/p/unmarked/package-info.java",
                "@org.jspecify.annotations.NullUnmarked\npackage p.unmarked;",
            ),
            ("modA/p/plain/package-info.java", "package p.plain;"),
            ("modB/module-info.java", "module mod.b {}"),
            (
                "modB/q/marked/package-info.java",
                "@NullMarked\npackage q.marked;\nimport org.jspecify.annotations.NullMarked;",
            ),
        ],
    );
    let (_, in_marked_mod) = fixture.add_file_at(
        "modA/p/plain/InMod.java",
        "package p.plain;\n\
         import org.jspecify.annotations.*;\n\
         public class InMod {\n\
             public static class Inherited {}\n\
             @NullUnmarked public static class UnmarkedMiddle {\n\
                 public static class UnmarkedLeaf {}\n\
                 @NullMarked public static class ReMarkedLeaf {}\n\
             }\n\
         }",
        Language::Java,
    );
    let (_, in_unmarked_pkg) = fixture.add_file_at(
        "modA/p/unmarked/InUnmarkedPkg.java",
        "package p.unmarked;\n\
         import org.jspecify.annotations.*;\n\
         public class InUnmarkedPkg {\n\
             @NullMarked public static class MarkedInner {\n\
                 public static class MarkedDeep {}\n\
                 @NullUnmarked public static class UnmarkedDeep {}\n\
             }\n\
         }",
        Language::Java,
    );
    let (_, in_marked_pkg) = fixture.add_file_at(
        "modB/q/marked/PkgMarked.java",
        "package q.marked;\n\
         import org.jspecify.annotations.NullUnmarked;\n\
         public class PkgMarked { @NullUnmarked public static class OptedOut {} }",
        Language::Java,
    );
    let (_, outside_pkg) = fixture.add_file_at(
        "modB/q/other/Plain.java",
        "package q.other; public class Plain {}",
        Language::Java,
    );
    let (_, kt_file) = fixture.add_file_at("app/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let marked = |f, pkg, segs: &[&str]| java_null_marked(db, view, source_owner(db, f, pkg, segs));

    // Module `@NullMarked` cascades through unmarked `package-info.java` and outer classes.
    assert!(marked(in_marked_mod, "p.plain", &["InMod"]));
    assert!(marked(in_marked_mod, "p.plain", &["InMod", "Inherited"]));
    assert!(!marked(
        in_marked_mod,
        "p.plain",
        &["InMod", "UnmarkedMiddle"]
    ));
    assert!(!marked(
        in_marked_mod,
        "p.plain",
        &["InMod", "UnmarkedMiddle", "UnmarkedLeaf"]
    ));
    assert!(marked(
        in_marked_mod,
        "p.plain",
        &["InMod", "UnmarkedMiddle", "ReMarkedLeaf"]
    ));

    // Package `@NullUnmarked` overrides module `@NullMarked`, and inner classes can flip back.
    assert!(!marked(in_unmarked_pkg, "p.unmarked", &["InUnmarkedPkg"]));
    assert!(marked(
        in_unmarked_pkg,
        "p.unmarked",
        &["InUnmarkedPkg", "MarkedInner"]
    ));
    assert!(marked(
        in_unmarked_pkg,
        "p.unmarked",
        &["InUnmarkedPkg", "MarkedInner", "MarkedDeep"]
    ));
    assert!(!marked(
        in_unmarked_pkg,
        "p.unmarked",
        &["InUnmarkedPkg", "MarkedInner", "UnmarkedDeep"]
    ));

    // Package-level `@NullMarked` inside an unmarked module.
    assert!(marked(in_marked_pkg, "q.marked", &["PkgMarked"]));
    assert!(!marked(
        in_marked_pkg,
        "q.marked",
        &["PkgMarked", "OptedOut"]
    ));
    assert!(!marked(outside_pkg, "q.other", &["Plain"]));
}

#[test]
fn modern_and_legacy_jspecify_annotations_work_qualified_resolved_and_unresolved_imports() {
    // Deliberately omit JSpecify stub classes to test unresolved explicit imports and FQN fallback.
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);

    let (_, qualified_file) = fixture.add_file_at(
        "src/p/Qualified.java",
        "package p;\n\
         @org.jspecify.annotations.NullMarked\n\
         public class Qualified {\n\
             @org.jspecify.annotations.NullUnmarked public static class ModernUnmarked {\n\
                 @org.jspecify.nullness.NullMarked public static class LegacyReMarked {}\n\
             }\n\
             @org.jspecify.nullness.NullUnmarked public static class NonexistentLegacyUnmarked {}\n\
         }",
        Language::Java,
    );
    let (_, unresolved_import_file) = fixture.add_file_at(
        "src/p/UnresolvedImports.java",
        "package p;\n\
         import org.jspecify.annotations.NullMarked;\n\
         import org.jspecify.annotations.NullUnmarked;\n\
         @NullMarked public class UnresolvedImports {\n\
             @NullUnmarked public static class InnerUnmarked {}\n\
         }",
        Language::Java,
    );
    let (_, legacy_import_file) = fixture.add_file_at(
        "src/p/LegacyImports.java",
        "package p;\n\
         import org.jspecify.nullness.NullMarked;\n\
         import org.jspecify.nullness.NullUnmarked;\n\
         @NullMarked public class LegacyImports {\n\
             @NullUnmarked public static class InnerNonexistentLegacyUnmarked {}\n\
         }",
        Language::Java,
    );
    let (_, unimported_file) = fixture.add_file_at(
        "src/p/Unimported.java",
        "package p; @NullMarked public class Unimported {}",
        Language::Java,
    );
    let (_, unrelated_ann_file) = fixture.add_file_at(
        "src/p/Unrelated.java",
        "package p; @interface Marker {} @org.jspecify.annotations.NullMarked @Marker public class Unrelated {}",
        Language::Java,
    );
    let (_, kt_file) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let marked = |f, segs: &[&str]| java_null_marked(db, view, source_owner(db, f, "p", segs));

    assert!(marked(qualified_file, &["Qualified"]));
    assert!(!marked(qualified_file, &["Qualified", "ModernUnmarked"]));
    assert!(marked(
        qualified_file,
        &["Qualified", "ModernUnmarked", "LegacyReMarked"]
    ));
    // Nonexistent `org.jspecify.nullness.NullUnmarked` does not unmark, matching kotlinc 2.5.0.
    assert!(marked(
        qualified_file,
        &["Qualified", "NonexistentLegacyUnmarked"]
    ));

    // Unresolved explicit imports fall back to `ItemTree::imports`.
    assert!(marked(unresolved_import_file, &["UnresolvedImports"]));
    assert!(!marked(
        unresolved_import_file,
        &["UnresolvedImports", "InnerUnmarked"]
    ));
    assert!(marked(legacy_import_file, &["LegacyImports"]));
    assert!(marked(
        legacy_import_file,
        &["LegacyImports", "InnerNonexistentLegacyUnmarked"]
    ));

    // Bare `@NullMarked` without any import resolves to nothing; unrelated annotations do not interfere.
    assert!(!marked(unimported_file, &["Unimported"]));
    assert!(marked(unrelated_ann_file, &["Unrelated"]));
}

#[test]
fn resolved_star_import_and_ignored_jspecify_option_still_mark_declaration() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_stubs(&mut fixture);

    let (_, star_file) = fixture.add_file_at(
        "src/p/StarImport.java",
        "package p;\n\
         import org.jspecify.annotations.*;\n\
         @NullMarked public class StarImport { @NullUnmarked public static class UnmarkedChild {} }",
        Language::Java,
    );
    let (_, kt_file) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();
    // Override generation needs `java_null_marked` even when caller ignores JSpecify.
    attach_kotlinc_options(&mut fixture, &["-Xjspecify-annotations=ignore"]);

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);
    assert!(java_null_marked(
        db,
        view,
        source_owner(db, star_file, "p", &["StarImport"])
    ));
    assert!(!java_null_marked(
        db,
        view,
        source_owner(db, star_file, "p", &["StarImport", "UnmarkedChild"])
    ));
}

// ── 2. REGRESSION TEST 1: Same-scope conflicting @NullMarked + @NullUnmarked ─

#[test]
fn same_scope_conflicting_null_marked_and_null_unmarked_stays_unmarked_regardless_of_order() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_stubs(&mut fixture);

    add_java_files(
        &mut fixture,
        &[
            (
                "modConflict/module-info.java",
                "import org.jspecify.annotations.*; @NullMarked @NullUnmarked module mod.conflict {}",
            ),
            (
                "src/pkgA/package-info.java",
                "import org.jspecify.annotations.*; @NullMarked @NullUnmarked package pkgA;",
            ),
            (
                "src/pkgB/package-info.java",
                "import org.jspecify.annotations.*; @NullUnmarked @NullMarked package pkgB;",
            ),
        ],
    );
    let (_, mod_conflict_file) = fixture.add_file_at(
        "modConflict/mc/InConflictMod.java",
        "package mc; import org.jspecify.annotations.NullMarked;\n\
         public class InConflictMod { @NullMarked public static class InnerMarked {} }",
        Language::Java,
    );
    let (_, pkg_a_file) = fixture.add_file_at(
        "src/pkgA/InPkgA.java",
        "package pkgA; import org.jspecify.annotations.NullMarked;\n\
         public class InPkgA {}\n@NullMarked class MarkedInPkgA {}",
        Language::Java,
    );
    let (_, pkg_b_file) = fixture.add_file_at(
        "src/pkgB/InPkgB.java",
        "package pkgB; import org.jspecify.annotations.NullMarked;\n\
         public class InPkgB {}\n@NullMarked class MarkedInPkgB {}",
        Language::Java,
    );
    let (_, class_conflict_file) = fixture.add_file_at(
        "src/cls/Conflicts.java",
        "package cls;\n\
         import org.jspecify.annotations.*;\n\
         @NullMarked @NullUnmarked public class MarkedThenUnmarked {\n\
             @NullMarked public static class InnerStillMarks {}\n\
         }\n\
         @NullUnmarked @NullMarked class UnmarkedThenMarked {}\n\
         @org.jspecify.nullness.NullMarked @org.jspecify.annotations.NullUnmarked class LegacyMarkedModernUnmarked {}\n\
         @org.jspecify.annotations.NullUnmarked @org.jspecify.nullness.NullMarked class ModernUnmarkedLegacyMarked {}\n\
         @org.jspecify.annotations.NullMarked @org.jspecify.nullness.NullUnmarked class ModernMarkedNonexistentLegacyUnmarked {}\n\
         @org.jspecify.nullness.NullUnmarked @org.jspecify.annotations.NullMarked class NonexistentLegacyUnmarkedModernMarked {}\n\
         @NullMarked class OuterMarked {\n\
             @NullMarked @NullUnmarked public static class ConflictingChild {\n\
                 @NullMarked public static class ReMarkedGrandchild {}\n\
             }\n\
         }",
        Language::Java,
    );
    let (_, kt_file) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let marked = |f, pkg, segs: &[&str]| java_null_marked(db, view, source_owner(db, f, pkg, segs));

    // Conflicting module-info leaves outer unmarked while inner `@NullMarked` still marks.
    assert!(!marked(mod_conflict_file, "mc", &["InConflictMod"]));
    assert!(marked(
        mod_conflict_file,
        "mc",
        &["InConflictMod", "InnerMarked"]
    ));

    // Conflicting package-info in BOTH orders leaves plain classes unmarked; inner `@NullMarked` marks.
    assert!(!marked(pkg_a_file, "pkgA", &["InPkgA"]));
    assert!(marked(pkg_a_file, "pkgA", &["MarkedInPkgA"]));
    assert!(!marked(pkg_b_file, "pkgB", &["InPkgB"]));
    assert!(marked(pkg_b_file, "pkgB", &["MarkedInPkgB"]));

    // Class-level conflicts stay unmarked regardless of order; legacy `@NullMarked`
    // conflicts with modern `@NullUnmarked`, while nonexistent `nullness.NullUnmarked` does not.
    assert!(!marked(class_conflict_file, "cls", &["MarkedThenUnmarked"]));
    assert!(marked(
        class_conflict_file,
        "cls",
        &["MarkedThenUnmarked", "InnerStillMarks"]
    ));
    assert!(!marked(class_conflict_file, "cls", &["UnmarkedThenMarked"]));
    assert!(!marked(
        class_conflict_file,
        "cls",
        &["LegacyMarkedModernUnmarked"]
    ));
    assert!(!marked(
        class_conflict_file,
        "cls",
        &["ModernUnmarkedLegacyMarked"]
    ));
    assert!(marked(
        class_conflict_file,
        "cls",
        &["ModernMarkedNonexistentLegacyUnmarked"]
    ));
    assert!(marked(
        class_conflict_file,
        "cls",
        &["NonexistentLegacyUnmarkedModernMarked"]
    ));

    // A conflicting nested class resets an enclosing `@NullMarked` outer class.
    assert!(marked(class_conflict_file, "cls", &["OuterMarked"]));
    assert!(!marked(
        class_conflict_file,
        "cls",
        &["OuterMarked", "ConflictingChild"]
    ));
    assert!(marked(
        class_conflict_file,
        "cls",
        &["OuterMarked", "ConflictingChild", "ReMarkedGrandchild"]
    ));
}

// ── 3. REGRESSION TEST 2: Bytecode `@NullMarked` classes & non-source origins ─

#[test]
fn bytecode_null_marked_with_zero_members_or_unmarked_first_member_returns_true() {
    let iface_flags = ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT;
    let abs_class_flags = ACC_PUBLIC | ACC_ABSTRACT;

    let classes = vec![
        // 1. Bytecode `@NullMarked` interface with ZERO members (`interface Marker {}`).
        (
            "bc/Marker",
            ClassFileBuilder::build(
                &ClassSpec::new("bc/Marker")
                    .access(iface_flags)
                    .anns(&[AnnSpec::vis("Lorg/jspecify/annotations/NullMarked;")]),
            ),
        ),
        // 2. Bytecode `@NullMarked` class whose first (and only) member is `@NullUnmarked`.
        (
            "bc/FirstUnmarked",
            ClassFileBuilder::build(
                &ClassSpec::new("bc/FirstUnmarked")
                    .access(abs_class_flags)
                    .anns(&[AnnSpec::vis("Lorg/jspecify/annotations/NullMarked;")])
                    .methods(&[MethodSpec::new("legacy", "()Ljava/lang/String;")
                        .access(abs_class_flags)
                        .anns(&[AnnSpec::vis("Lorg/jspecify/annotations/NullUnmarked;")])]),
            ),
        ),
        // 3. Legacy `org.jspecify.nullness.NullMarked`, plain, and explicit `@NullUnmarked`.
        (
            "bc/LegacyMarked",
            ClassFileBuilder::build(
                &ClassSpec::new("bc/LegacyMarked")
                    .access(iface_flags)
                    .anns(&[AnnSpec::vis("Lorg/jspecify/nullness/NullMarked;")]),
            ),
        ),
        (
            "bc/Plain",
            ClassFileBuilder::build(&ClassSpec::new("bc/Plain").access(iface_flags)),
        ),
        (
            "bc/ExplicitUnmarked",
            ClassFileBuilder::build(
                &ClassSpec::new("bc/ExplicitUnmarked")
                    .access(iface_flags)
                    .anns(&[AnnSpec::vis("Lorg/jspecify/annotations/NullUnmarked;")]),
            ),
        ),
        // 4. Bytecode `package-info.class` `@NullMarked` + plain class + `@NullUnmarked` opt-out.
        (
            "bcpkg/package-info",
            ClassFileBuilder::build(
                &ClassSpec::new("bcpkg/package-info")
                    .access(iface_flags)
                    .anns(&[AnnSpec::vis("Lorg/jspecify/annotations/NullMarked;")]),
            ),
        ),
        (
            "bcpkg/InPkg",
            ClassFileBuilder::build(&ClassSpec::new("bcpkg/InPkg").access(iface_flags)),
        ),
        (
            "bcpkg/OptOut",
            ClassFileBuilder::build(
                &ClassSpec::new("bcpkg/OptOut")
                    .access(iface_flags)
                    .anns(&[AnnSpec::vis("Lorg/jspecify/annotations/NullUnmarked;")]),
            ),
        ),
        // 5. Bytecode Kotlin class (`@kotlin.Metadata` + `@NullMarked`) must still return `false`.
        (
            "bc/KotlinCompiled",
            ClassFileBuilder::build(
                &ClassSpec::new("bc/KotlinCompiled")
                    .access(ACC_PUBLIC | ACC_SUPER)
                    .anns(&[
                        AnnSpec::vis("Lkotlin/Metadata;"),
                        AnnSpec::vis("Lorg/jspecify/annotations/NullMarked;"),
                    ]),
            ),
        ),
    ];

    let mut fixture = TestDb::new();
    let (_, kt_file) = fixture.add_file_at("app/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();
    install_bytecode(&mut fixture, &classes);

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let bc_marked = |pkg: &str, name: &str| {
        let tid = classpath_type_id_from(db, kt_file, pkg, name)
            .unwrap_or_else(|| panic!("expected bytecode class {pkg}.{name}"));
        java_null_marked(db, view, tid)
    };

    assert!(bc_marked("bc", "Marker"));
    assert!(bc_marked("bc", "FirstUnmarked"));
    assert!(bc_marked("bc", "LegacyMarked"));
    assert!(!bc_marked("bc", "Plain"));
    assert!(!bc_marked("bc", "ExplicitUnmarked"));
    assert!(bc_marked("bcpkg", "InPkg"));
    assert!(!bc_marked("bcpkg", "OptOut"));
    assert!(!bc_marked("bc", "KotlinCompiled"));
}

#[test]
fn non_source_error_missing_and_kotlin_origins_return_false_for_java_null_marked() {
    let mut fixture = TestDb::new();
    let (_, kt_file) = fixture.add_file_at("app/Kt.kt", "class KtClass", Language::Kotlin);
    let (_, java_file) =
        fixture.add_file_at("app/J.java", "public class RealClass {}", Language::Java);
    fixture.seal_workspace();

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let kt_tid = resolve_type_id_in_view(db, view, "", "KtClass").expect("KtClass");

    for tid in [
        TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Err"])),
        TypeId::new(
            db,
            DeclOrigin::Source(FileId::new(9_999)),
            FqName::from_segments("p", &["Ghost"]),
        ),
        TypeId::new(
            db,
            DeclOrigin::Source(java_file),
            FqName::from_segments("p", &["NoSuchClass"]),
        ),
        kt_tid,
        TypeId::new(
            db,
            DeclOrigin::MethodTypeParams {
                file: java_file,
                top_level: 0,
                nesting: Box::default(),
                member_index: 0,
            },
            FqName::from_segments("", &["RealClass", "m"]),
        ),
        TypeId::new(
            db,
            DeclOrigin::Local {
                file: java_file,
                top_level: Some(0),
                nesting: Box::default(),
                owner: BodyOwner::Member(0),
                inner: Box::default(),
                local_index: 0,
            },
            FqName::from_segments("", &["Local"]),
        ),
    ] {
        assert!(
            !java_null_marked(db, view, tid),
            "{tid:?} must not be null-marked"
        );
    }
}

#[test]
fn legacy_jspecify_null_marked_and_nonexistent_legacy_null_unmarked_match_kotlinc() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_stubs(&mut fixture);

    let (_, src_file) = fixture.add_file_at(
        "src/leg/SrcOuter.java",
        "package leg;\n\
         @org.jspecify.nullness.NullMarked\n\
         public class SrcOuter {\n\
             public static class Inherited {}\n\
             @org.jspecify.annotations.NullUnmarked\n\
             public static class ModernUnmarked {}\n\
             @org.jspecify.nullness.NullUnmarked\n\
             public static class NonexistentLegacyUnmarked {}\n\
         }",
        Language::Java,
    );
    let (_, kt_file) = fixture.add_file_at("app/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    let ic_inherited = InnerClassSpec {
        inner: "bcleg/BcOuter$Inherited",
        outer: "bcleg/BcOuter",
        simple: "Inherited",
        access: ACC_PUBLIC | ACC_STATIC,
    };
    let ic_modern_unmarked = InnerClassSpec {
        inner: "bcleg/BcOuter$ModernUnmarked",
        outer: "bcleg/BcOuter",
        simple: "ModernUnmarked",
        access: ACC_PUBLIC | ACC_STATIC,
    };
    let ic_legacy_unmarked = InnerClassSpec {
        inner: "bcleg/BcOuter$NonexistentLegacyUnmarked",
        outer: "bcleg/BcOuter",
        simple: "NonexistentLegacyUnmarked",
        access: ACC_PUBLIC | ACC_STATIC,
    };
    let classes = vec![
        (
            "bcleg/BcOuter",
            ClassFileBuilder::build(
                &ClassSpec::new("bcleg/BcOuter")
                    .anns(&[AnnSpec::vis("Lorg/jspecify/nullness/NullMarked;")])
                    .inner_classes(&[ic_inherited, ic_modern_unmarked, ic_legacy_unmarked]),
            ),
        ),
        (
            "bcleg/BcOuter$Inherited",
            ClassFileBuilder::build(
                &ClassSpec::new("bcleg/BcOuter$Inherited").inner_classes(&[ic_inherited]),
            ),
        ),
        (
            "bcleg/BcOuter$ModernUnmarked",
            ClassFileBuilder::build(
                &ClassSpec::new("bcleg/BcOuter$ModernUnmarked")
                    .anns(&[AnnSpec::vis("Lorg/jspecify/annotations/NullUnmarked;")])
                    .inner_classes(&[ic_modern_unmarked]),
            ),
        ),
        (
            "bcleg/BcOuter$NonexistentLegacyUnmarked",
            ClassFileBuilder::build(
                &ClassSpec::new("bcleg/BcOuter$NonexistentLegacyUnmarked")
                    .anns(&[AnnSpec::vis("Lorg/jspecify/nullness/NullUnmarked;")])
                    .inner_classes(&[ic_legacy_unmarked]),
            ),
        ),
    ];
    install_bytecode(&mut fixture, &classes);

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);

    // Java source: legacy `@org.jspecify.nullness.NullMarked` marks the outer
    // class, modern `@org.jspecify.annotations.NullUnmarked` unmarks its inner
    // class, and nonexistent `@org.jspecify.nullness.NullUnmarked` does NOT unmark.
    assert!(java_null_marked(
        db,
        view,
        source_owner(db, src_file, "leg", &["SrcOuter"])
    ));
    assert!(java_null_marked(
        db,
        view,
        source_owner(db, src_file, "leg", &["SrcOuter", "Inherited"])
    ));
    assert!(!java_null_marked(
        db,
        view,
        source_owner(db, src_file, "leg", &["SrcOuter", "ModernUnmarked"])
    ));
    assert!(java_null_marked(
        db,
        view,
        source_owner(
            db,
            src_file,
            "leg",
            &["SrcOuter", "NonexistentLegacyUnmarked"]
        )
    ));

    // Bytecode matches source and kotlinc 2.5.0 identically.
    let bc_outer = classpath_type_id_from(db, kt_file, "bcleg", "BcOuter")
        .expect("expected bytecode class bcleg.BcOuter");
    let bc_inherited = declared_nested_type_id_in(db, view, bc_outer, "Inherited")
        .expect("expected bcleg.BcOuter$Inherited");
    let bc_modern_unmarked = declared_nested_type_id_in(db, view, bc_outer, "ModernUnmarked")
        .expect("expected bcleg.BcOuter$ModernUnmarked");
    let bc_legacy_unmarked =
        declared_nested_type_id_in(db, view, bc_outer, "NonexistentLegacyUnmarked")
            .expect("expected bcleg.BcOuter$NonexistentLegacyUnmarked");

    assert!(java_null_marked(db, view, bc_outer));
    assert!(java_null_marked(db, view, bc_inherited));
    assert!(!java_null_marked(db, view, bc_modern_unmarked));
    assert!(java_null_marked(db, view, bc_legacy_unmarked));
}
