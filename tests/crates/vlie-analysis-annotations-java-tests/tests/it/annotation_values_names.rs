// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotation_values::AnnotationValueNameCheck;
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, TestDb, class_file_bytes, install_class_archive,
};

use super::{at, check, findings, fixture, kinds};

#[test]
fn annotation_value_name_check_exposes_name_and_four_resolution_codes() {
    assert_eq!(AnnotationValueNameCheck.name(), "AnnotationValueNameCheck");
    assert_eq!(
        AnnotationValueNameCheck.codes(),
        &[
            K::UnresolvedName,
            K::UnresolvedField,
            K::UnresolvedQualifierSegment,
            K::UnresolvedTypeRef,
        ]
    );
}

#[test]
fn unresolved_annotation_value_names_use_their_lexical_scope() {
    let source = "@interface A { int value(); } class C { static final int KNOWN=1;\n\
                  @A(KNOWN) void good() {} @A(missing) void bad() {} @A(C.typo) void bad2() {} }";
    let found = findings(source, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedName, K::UnresolvedField]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["missing", "typo"]
    );
}

#[test]
fn unresolved_names_inside_disallowed_expressions_are_exempt_from_value_name_check() {
    let source = "@interface A { int value(); } class C { @A(missing()) void f() {} }";
    assert!(findings(source, AnnotationValueNameCheck).is_empty());
}

#[test]
fn class_literals_and_nested_annotations_do_not_leak_their_type_names_as_value_variables() {
    let source = "@interface Inner { int x() default 1; }\n\
        @interface Outer {\n\
            Class<?> type() default Object.class;\n\
            Inner nested() default @Inner;\n\
            int num() default 0;\n\
        }\n\
        @Outer(\n\
            type = UnknownClassLiteral.class,\n\
            nested = @Inner(x = MISSING_INNER),\n\
            num = (int) (MISSING_CAST + 1)\n\
        )\n\
        class C {}";
    let found = findings(source, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedName; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["MISSING_CAST", "MISSING_INNER"]
    );
}

#[test]
fn value_names_distinguish_missing_variable_missing_package_type_and_member() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Owner { public static final int KNOWN=1; }");
    let source = "@interface A { int value(); } class C { @A(missing.VALUE) int a; @A(no.pkg.Type.VALUE) int b; @A(p.Absent.VALUE) int c; @A(p.Owner.missing) int d; @A(p.Owner.KNOWN) int e; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(
        kinds(&found),
        [
            K::UnresolvedName,
            K::UnresolvedQualifierSegment,
            K::UnresolvedTypeRef,
            K::UnresolvedField
        ]
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["missing", "no.pkg", "Absent", "missing"]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["missing", "no.pkg", "Absent", "missing"]
    );
}

#[test]
fn multi_segment_value_names_handle_java_root_package_subpackages_nested_types_and_variable_chains()
{
    let mut db = TestDb::new();
    db.add_java("package a.b.c; public class Deep { public static final int OK = 1; }");
    let source = "class Holder {\n\
            static class NestedType {}\n\
            static Holder instance;\n\
            int count;\n\
        }\n\
        @interface A { Object value(); }\n\
        class Use {\n\
            static Holder h;\n\
            @A(java.MissingInJavaRoot.VAL) int javaRootAlwaysExists;\n\
            @A(a.b.MissingInPrefixOnlyPkg.VAL) int prefixWithoutOwnTypesIsMissingPkg;\n\
            @A(a.b.c.MissingInRealPkg.VAL) int realPackageReportsMissingType;\n\
            @A(a.TwoSegmentPkgPrefix) int twoSegmentExistingPackagePrefixSkipped;\n\
            @A(Holder.NestedType) int nestedTypeIsNotUnresolvedField;\n\
            @A(h.count) int variableQualifierDeferredToInference;\n\
            @A(Holder.instance.count) int fieldOfFieldDeferredToInference;\n\
            void body() {\n\
                class LocalType {}\n\
                @A(LocalType) int bareLocalTypeDeferredToInference;\n\
            }\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(
        kinds(&found),
        [
            K::UnresolvedTypeRef,
            K::UnresolvedQualifierSegment,
            K::UnresolvedTypeRef,
            K::UnresolvedName,
        ],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["MissingInJavaRoot", "a.b", "MissingInRealPkg", "LocalType"]
    );
    // All three multi-segment diagnostics record `reported_at` at the `.` preceding the fault segment!
    assert_eq!(
        usize::from(found[0].reported_at()),
        source.find(".MissingInJavaRoot").unwrap()
    );
    assert_eq!(
        usize::from(found[1].reported_at()),
        source.find(".MissingInPrefixOnlyPkg").unwrap()
    );
    assert_eq!(
        usize::from(found[2].reported_at()),
        source.find(".MissingInRealPkg").unwrap()
    );
}

#[test]
fn unresolved_annotation_type_does_not_hide_unresolved_element_value_names() {
    let source = "class C { static final int KNOWN=1; @Unknown(value=UNKNOWN,other=KNOWN) int bad; @Unknown(C.KNOWN) int good; }";
    let found = findings(source, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedName]);
    assert_eq!(at(source, &found[0]), "UNKNOWN");
}

#[test]
fn annotation_value_name_collector_preserves_expression_order_and_reports_qualified_names_once() {
    let source =
        "@interface A { int[] value(); } class C { @A({left + right, C.absent, other}) int a; }";
    let found = findings(source, AnnotationValueNameCheck);
    assert_eq!(
        kinds(&found),
        [
            K::UnresolvedName,
            K::UnresolvedName,
            K::UnresolvedField,
            K::UnresolvedName
        ]
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["left", "right", "absent", "other"]
    );
}

#[test]
fn value_names_are_checked_across_record_components_wildcards_varargs_array_dimensions_and_defaults()
 {
    let source = "@interface A { int value(); }\n\
        @interface Wrapper {\n\
            A value() default @A(MISSING_DEFAULT_NESTED);\n\
        }\n\
        class Box<T> {}\n\
        record R(@A(MISSING_REC_HEAD) int x, int @A(MISSING_REC_VARARGS) ... y) {\n\
            void m(Object @A(MISSING_PARAM_VARARGS) ... xs) {\n\
                Box<@A(MISSING_WILDCARD) ?> wild = null;\n\
                int[][] arr = new int @A(MISSING_NEW_ARRAY_DIM) [1][];\n\
            }\n\
            @Wrapper(@A(MISSING_NESTED_USE))\n\
            int count() { return 0; }\n\
        }";
    let found = findings(source, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedName; 7], "{found:?}");
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        [
            "MISSING_DEFAULT_NESTED",
            "MISSING_REC_HEAD",
            "MISSING_REC_VARARGS",
            "MISSING_PARAM_VARARGS",
            "MISSING_WILDCARD",
            "MISSING_NEW_ARRAY_DIM",
            "MISSING_NESTED_USE",
        ]
    );
}

#[test]
fn dangling_recovery_annotations_at_eof_and_in_class_bodies_skip_value_name_checks() {
    for source in [
        "@Unknown(MISSING_AT_EOF)",
        "class C { @Unknown(MISSING_IN_BODY) }",
    ] {
        let (db, file) = fixture(source);
        assert!(
            check(&db, file, AnnotationValueNameCheck).is_empty(),
            "{source}"
        );
    }
}

#[test]
fn annotation_qualified_binary_field_name_revalidates_when_deleted_and_restored() {
    let source = "@interface A { int value(); } @A(api.Numbers.N) class C {}";
    let (mut db, file) = fixture(source);
    for (name, expected) in [
        ("N", vec![]),
        ("OTHER", vec![K::UnresolvedField]),
        ("N", vec![]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "api/Numbers",
            fields: &[ClassMemberSpec {
                name,
                descriptor: "I",
                access_flags: 0x0019,
                constant_int: Some(1),
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(
            &mut db,
            "annotation-name-edit",
            &[("api/Numbers.class", &bytes)],
        );
        let found = check(&db, file, AnnotationValueNameCheck);
        assert_eq!(kinds(&found), expected);
        assert!(found.iter().all(|d| at(source, d) == "N"));
    }
}

#[test]
fn three_segment_value_name_revalidates_through_package_type_and_field_transitions() {
    let mut db = TestDb::new();
    let (other, _) = db.add_file_at(
        "other/Unrelated.java",
        "package other; public class Unrelated {}",
        vlie_salsa::Language::Java,
    );
    let source = "@interface A { int value(); } @A(p.q.Config.LIMIT) class Use {}";
    let (use_file, _) = db.add_file_at("Use.java", source, vlie_salsa::Language::Java);
    db.seal_workspace();

    // Step 1: package `p.q` declares no types -> UnresolvedQualifierSegment("p.q").
    let found = check(&db, use_file, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedQualifierSegment]);
    assert_eq!(found[0].args[0], "p.q");

    // Step 2: package `p.q` declares `Other`, not `Config` -> UnresolvedTypeRef("Config").
    db.set_file_text(other, "package p.q; public class Other {}");
    let found = check(&db, use_file, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedTypeRef]);
    assert_eq!(found[0].args[0], "Config");

    // Step 3: `p.q.Config` exists without `LIMIT` -> UnresolvedField("LIMIT", "Config").
    db.set_file_text(other, "package p.q; public class Config {}");
    let found = check(&db, use_file, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedField]);
    assert_eq!(found[0].args[0], "LIMIT");
    assert_eq!(found[0].args[1], "Config");

    // Step 4: `p.q.Config.LIMIT` is declared -> zero diagnostics!
    db.set_file_text(
        other,
        "package p.q; public class Config { public static final int LIMIT = 42; }",
    );
    assert!(check(&db, use_file, AnnotationValueNameCheck).is_empty());
}

#[test]
fn deeply_nested_annotation_arrays_and_binary_expressions_preserve_diagnostic_order_and_dot_offsets()
 {
    let mut db = TestDb::new();
    db.add_java("package p; public class Known { public static final int OK = 1; }");
    let source = "@interface Leaf { int v(); }\n\
        @interface Mid { int a(); Leaf sub(); }\n\
        @interface Outer { Mid[] items(); }\n\
        @Outer(items = {\n\
            @Mid(\n\
                a = (FIRST_MISSING + p.Known.OK) * SECOND_MISSING,\n\
                sub = @Leaf(v = p.Known.MISSING_MEMBER)\n\
            ),\n\
            @Mid(\n\
                a = (absent.pkg.Type.CONST),\n\
                sub = @Leaf(v = p.MissingClass.CONST)\n\
            )\n\
        })\n\
        class Target {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(
        kinds(&found),
        [
            K::UnresolvedName,
            K::UnresolvedName,
            K::UnresolvedField,
            K::UnresolvedQualifierSegment,
            K::UnresolvedTypeRef,
        ],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        [
            "FIRST_MISSING",
            "SECOND_MISSING",
            "MISSING_MEMBER",
            "absent.pkg",
            "MissingClass",
        ]
    );
    assert_eq!(found[2].args[1], "Known");
    assert_eq!(
        usize::from(found[2].reported_at()),
        source.find(".MISSING_MEMBER").unwrap()
    );
    assert_eq!(
        usize::from(found[3].reported_at()),
        source.find(".Type.CONST").unwrap()
    );
    assert_eq!(
        usize::from(found[4].reported_at()),
        source.find(".MissingClass.CONST").unwrap()
    );
}

#[test]
fn disallowed_expressions_suppress_names_only_within_that_value_leaving_sibling_and_array_peers_checked()
 {
    use vlie_analysis_annotations_java::annotation_values::AnnotationElementValueCheck;

    let source = "@interface Multi {\n\
            int callElem() default 0;\n\
            int cleanElem() default 0;\n\
            int[] mixedArr() default {};\n\
        }\n\
        class C {\n\
            static int[] arr;\n\
            static int helper(int x) { return x; }\n\
            @Multi(\n\
                callElem = helper(HIDDEN_INSIDE_CALL),\n\
                cleanElem = VISIBLE_SIBLING_MISSING,\n\
                mixedArr = {\n\
                    helper(HIDDEN_IN_ARRAY_CALL),\n\
                    VISIBLE_ARRAY_PEER_MISSING + 1,\n\
                    arr[HIDDEN_IN_ARRAY_INDEX]\n\
                }\n\
            )\n\
            void m() {}\n\
        }";
    let (db, file) = fixture(source);

    let name_found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(
        kinds(&name_found),
        [K::UnresolvedName, K::UnresolvedName],
        "{name_found:?}"
    );
    assert_eq!(
        name_found
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        ["VISIBLE_SIBLING_MISSING", "VISIBLE_ARRAY_PEER_MISSING"]
    );

    let val_found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&val_found),
        [K::AnnotationValueNotAllowed; 3],
        "{val_found:?}"
    );
}

#[test]
fn package_info_and_module_info_annotations_resolve_value_names_and_check_constness() {
    use vlie_analysis_annotations_java::annotation_values::AnnotationElementValueCheck;

    let mut db = TestDb::new();
    db.add_file_at(
        "p/Config.java",
        "package p;\n\
         import java.lang.annotation.*;\n\
         @Target({ElementType.PACKAGE, ElementType.MODULE})\n\
         public @interface Config { int value(); }\n\
         class Constants {\n\
             public static final int PKG_CONST = 10;\n\
             public static int PKG_MUT = 20;\n\
         }",
        vlie_salsa::Language::Java,
    );
    db.add_file_at(
        "p/PubConsts.java",
        "package p;\n\
         public class PubConsts {\n\
             public static final int MOD_CONST = 30;\n\
             public static int MOD_MUT = 40;\n\
         }",
        vlie_salsa::Language::Java,
    );
    let pkg_src = "@Config(Constants.PKG_CONST + MISSING_PKG_NAME) package p;";
    let (pkg_file, _) = db.add_file_at("p/package-info.java", pkg_src, vlie_salsa::Language::Java);

    let mod_src = "import p.Config;\n\
        import p.PubConsts;\n\
        @Config(PubConsts.MOD_MUT + MISSING_MOD_NAME)\n\
        module demo.app {}";
    let (mod_file, _) = db.add_file_at("module-info.java", mod_src, vlie_salsa::Language::Java);
    db.seal_workspace();

    let pkg_names = check(&db, pkg_file, AnnotationValueNameCheck);
    assert_eq!(kinds(&pkg_names), [K::UnresolvedName]);
    assert_eq!(pkg_names[0].args[0], "MISSING_PKG_NAME");
    assert!(check(&db, pkg_file, AnnotationElementValueCheck).is_empty());

    let mod_names = check(&db, mod_file, AnnotationValueNameCheck);
    assert_eq!(kinds(&mod_names), [K::UnresolvedName]);
    assert_eq!(mod_names[0].args[0], "MISSING_MOD_NAME");
    let mod_vals = check(&db, mod_file, AnnotationElementValueCheck);
    assert_eq!(kinds(&mod_vals), [K::NonConstantAnnotationValue]);
    assert_eq!(
        at(mod_src, &mod_vals[0]),
        "PubConsts.MOD_MUT + MISSING_MOD_NAME"
    );
}

#[test]
fn explicit_and_wildcard_static_imports_revalidate_value_name_resolution_when_edited() {
    let mut db = TestDb::new();
    let (defs, _) = db.add_file_at(
        "p/Keys.java",
        "package p; public class Keys { public static final int ALPHA = 1; public static final int BETA = 2; }",
        vlie_salsa::Language::Java,
    );
    let (use_file, _) = db.add_file_at(
        "Use.java",
        "import static p.Keys.ALPHA;\n\
         @interface A { int value(); }\n\
         @A(ALPHA + BETA) class Use {}",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();

    // Only ALPHA is statically imported initially; BETA is unresolved.
    let step1 = check(&db, use_file, AnnotationValueNameCheck);
    assert_eq!(kinds(&step1), [K::UnresolvedName]);
    assert_eq!(step1[0].args[0], "BETA");

    // Switching to wildcard `import static p.Keys.*;` resolves both ALPHA and BETA.
    db.set_file_text(
        use_file,
        "import static p.Keys.*;\n\
         @interface A { int value(); }\n\
         @A(ALPHA + BETA) class Use {}",
    );
    assert!(check(&db, use_file, AnnotationValueNameCheck).is_empty());

    // Renaming BETA in `p/Keys.java` surfaces UnresolvedName("BETA") again.
    db.set_file_text(
        defs,
        "package p; public class Keys { public static final int ALPHA = 1; public static final int GAMMA = 2; }",
    );
    let step3 = check(&db, use_file, AnnotationValueNameCheck);
    assert_eq!(kinds(&step3), [K::UnresolvedName]);
    assert_eq!(step3[0].args[0], "BETA");
}
