// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotation_values::{
    AnnotationElementValueCheck, AnnotationValueNameCheck,
};
use vlie_diagnostics::DiagnosticKind as K;
use vlie_salsa::Language;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, TestDb, class_file_bytes, install_class_archive,
};

use super::{at, check, fixture, kinds};

#[test]
fn element_return_type_edits_across_primitive_annotation_and_array_shapes_revalidate_use_file() {
    let mut db = TestDb::new();
    let (ann_file, _) = db.add_file_at(
        "p/Config.java",
        "package p;\n\
         public @interface Config {\n\
             @interface Child {}\n\
             byte value();\n\
         }",
        Language::Java,
    );
    let (use_file, _) = db.add_file_at(
        "Use.java",
        "import p.Config; @Config(200) class Use {}",
        Language::Java,
    );
    db.seal_workspace();

    // `byte value()` rejects `200` as out of byte range.
    let step1 = check(&db, use_file, AnnotationElementValueCheck);
    assert_eq!(kinds(&step1), [K::AnnotationValueWrongType]);
    assert_eq!(step1[0].args[1], "byte");

    // Widening `value()` to `int` makes `@Config(200)` valid.
    db.set_file_text(
        ann_file,
        "package p;\n\
         public @interface Config {\n\
             @interface Child {}\n\
             int value();\n\
         }",
    );
    assert!(check(&db, use_file, AnnotationElementValueCheck).is_empty());

    // Changing `value()` to nested `@interface Child` makes `200` report `AnnotationValueNotAnnotation`.
    db.set_file_text(
        ann_file,
        "package p;\n\
         public @interface Config {\n\
             @interface Child {}\n\
             Child value();\n\
         }",
    );
    let step3 = check(&db, use_file, AnnotationElementValueCheck);
    assert_eq!(kinds(&step3), [K::AnnotationValueNotAnnotation]);
    assert_eq!(step3[0].args[1], "Child");

    // Changing `value()` to `int[]` admits scalar shorthand `200` cleanly.
    db.set_file_text(
        ann_file,
        "package p;\n\
         public @interface Config {\n\
             @interface Child {}\n\
             int[] value();\n\
         }",
    );
    assert!(check(&db, use_file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn array_versus_scalar_element_edits_revalidate_braced_initializers() {
    let mut db = TestDb::new();
    let (ann_file, _) = db.add_file_at(
        "p/Items.java",
        "package p; public @interface Items { int[] values(); }",
        Language::Java,
    );
    let source = "import p.Items; @Items(values = {1, 200}) class Use {}";
    let (use_file, _) = db.add_file_at("Use.java", source, Language::Java);
    db.seal_workspace();

    assert!(check(&db, use_file, AnnotationElementValueCheck).is_empty());

    db.set_file_text(
        ann_file,
        "package p; public @interface Items { int values(); }",
    );
    let scalar_found = check(&db, use_file, AnnotationElementValueCheck);
    assert_eq!(kinds(&scalar_found), [K::AnnotationArrayForNonArrayElement]);
    assert_eq!(at(source, &scalar_found[0]), "{1, 200}");

    db.set_file_text(
        ann_file,
        "package p; public @interface Items { byte[] values(); }",
    );
    let byte_arr_found = check(&db, use_file, AnnotationElementValueCheck);
    assert_eq!(kinds(&byte_arr_found), [K::AnnotationValueWrongType]);
    assert_eq!(at(source, &byte_arr_found[0]), "200");
}

#[test]
fn static_import_addition_mutability_and_member_shadowing_revalidate_value_checks() {
    let mut db = TestDb::new();
    let (consts_file, _) = db.add_file_at(
        "p/Consts.java",
        "package p; public class Consts { public static int RATE = 5; }",
        Language::Java,
    );
    let (use_file, _) = db.add_file_at(
        "Use.java",
        "@interface A { int value(); } @A(RATE) class Use {}",
        Language::Java,
    );
    db.seal_workspace();

    // Without static import, `RATE` is unresolved.
    assert_eq!(
        kinds(&check(&db, use_file, AnnotationValueNameCheck)),
        [K::UnresolvedName]
    );
    assert!(check(&db, use_file, AnnotationElementValueCheck).is_empty());

    // Importing mutable `p.Consts.RATE` resolves the name and reports NonConstantAnnotationValue.
    db.set_file_text(
        use_file,
        "import static p.Consts.RATE; @interface A { int value(); } @A(RATE) class Use {}",
    );
    assert!(check(&db, use_file, AnnotationValueNameCheck).is_empty());
    assert_eq!(
        kinds(&check(&db, use_file, AnnotationElementValueCheck)),
        [K::NonConstantAnnotationValue]
    );

    // Making `p.Consts.RATE` `final` clears NonConstantAnnotationValue.
    db.set_file_text(
        consts_file,
        "package p; public class Consts { public static final int RATE = 5; }",
    );
    assert!(check(&db, use_file, AnnotationElementValueCheck).is_empty());

    // Declaring a mutable `static int RATE` inside `Use` shadows the static import on member annotations!
    db.set_file_text(
        use_file,
        "import static p.Consts.RATE;\n\
         @interface A { int value(); }\n\
         @A(RATE) class Use {\n\
             static int RATE = 99;\n\
             @A(RATE) int shadowedInsideBody;\n\
         }",
    );
    let found = check(&db, use_file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::NonConstantAnnotationValue]);
    assert!(check(&db, use_file, AnnotationValueNameCheck).is_empty());
}

#[test]
fn superclass_hierarchy_edits_revalidate_inherited_constants_in_annotation_values() {
    let mut db = TestDb::new();
    db.add_file_at(
        "p/Root.java",
        "package p; public class Root { public static final int SHARED = 42; }",
        Language::Java,
    );
    let (mid_file, _) = db.add_file_at(
        "p/Mid.java",
        "package p; public class Mid extends Root {}",
        Language::Java,
    );
    let (sub_file, _) = db.add_file_at(
        "Sub.java",
        "import p.Mid;\n\
         @interface A { int value(); }\n\
         class Sub extends Mid {\n\
             @A(SHARED) int field;\n\
         }",
        Language::Java,
    );
    db.seal_workspace();

    assert!(check(&db, sub_file, AnnotationValueNameCheck).is_empty());
    assert!(check(&db, sub_file, AnnotationElementValueCheck).is_empty());

    // Severing `Mid extends Root` makes `SHARED` unresolved in `Sub`.
    db.set_file_text(mid_file, "package p; public class Mid {}");
    assert_eq!(
        kinds(&check(&db, sub_file, AnnotationValueNameCheck)),
        [K::UnresolvedName]
    );

    // Adding mutable `SHARED` on `Mid` resolves the name and triggers NonConstantAnnotationValue.
    db.set_file_text(
        mid_file,
        "package p; public class Mid { public static int SHARED = 1; }",
    );
    assert!(check(&db, sub_file, AnnotationValueNameCheck).is_empty());
    assert_eq!(
        kinds(&check(&db, sub_file, AnnotationElementValueCheck)),
        [K::NonConstantAnnotationValue]
    );

    // Restoring `Mid extends Root` makes `SHARED` constant again.
    db.set_file_text(mid_file, "package p; public class Mid extends Root {}");
    assert!(check(&db, sub_file, AnnotationValueNameCheck).is_empty());
    assert!(check(&db, sub_file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn binary_enum_constant_versus_static_enum_field_revalidates_across_archive_replacements() {
    let mut db = TestDb::new();
    let source = "@interface UseMode { api.Mode value(); }\n\
        @UseMode(api.Mode.ACTIVE)\n\
        class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    // 0x4019 = ACC_PUBLIC | ACC_STATIC | ACC_FINAL | ACC_ENUM -> genuine enum constant.
    let as_enum_const = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Mode",
        super_internal: "java/lang/Enum",
        access_flags: 0x4021,
        fields: &[ClassMemberSpec {
            name: "ACTIVE",
            descriptor: "Lapi/Mode;",
            access_flags: 0x4019,
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(&mut db, "mode-jar", &[("api/Mode.class", &as_enum_const)]);
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
    assert!(check(&db, file, AnnotationValueNameCheck).is_empty());

    // 0x0019 = ACC_PUBLIC | ACC_STATIC | ACC_FINAL (without ACC_ENUM) -> non-enum-constant field of type Mode!
    let as_plain_field = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Mode",
        super_internal: "java/lang/Enum",
        access_flags: 0x4021,
        fields: &[ClassMemberSpec {
            name: "ACTIVE",
            descriptor: "Lapi/Mode;",
            access_flags: 0x0019,
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(&mut db, "mode-jar", &[("api/Mode.class", &as_plain_field)]);
    let val_found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&val_found), [K::AnnotationValueNotEnumConstant]);
    assert_eq!(val_found[0].args[0], "value");
    assert_eq!(val_found[0].args[1], "Mode");
    assert!(check(&db, file, AnnotationValueNameCheck).is_empty());

    // Removing `ACTIVE` altogether makes `AnnotationValueNameCheck` report `UnresolvedField`.
    let without_member = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Mode",
        super_internal: "java/lang/Enum",
        access_flags: 0x4021,
        ..Default::default()
    });
    install_class_archive(&mut db, "mode-jar", &[("api/Mode.class", &without_member)]);
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
    let name_found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&name_found), [K::UnresolvedField]);
    assert_eq!(name_found[0].args[0], "ACTIVE");
    assert_eq!(name_found[0].args[1], "Mode");
}

#[test]
fn binary_class_typed_field_in_class_element_reports_not_class_literal_and_revalidates() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "@interface TypeHolder { Class<?> value(); }\n\
        @TypeHolder(api.Tokens.TYPE_TOKEN)\n\
        class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let class_typed_bytes = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Tokens",
        fields: &[ClassMemberSpec {
            name: "TYPE_TOKEN",
            descriptor: "Ljava/lang/Class;",
            access_flags: 0x0019,
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "tokens-jar",
        &[("api/Tokens.class", &class_typed_bytes)],
    );
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueNotClassLiteral]);
    assert_eq!(at(source, &found[0]), "api.Tokens.TYPE_TOKEN");

    // Changing field descriptor to `I` (`int`) leaves the mismatch to general type checking.
    let int_typed_bytes = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Tokens",
        fields: &[ClassMemberSpec {
            name: "TYPE_TOKEN",
            descriptor: "I",
            access_flags: 0x0019,
            constant_int: Some(1),
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "tokens-jar",
        &[("api/Tokens.class", &int_typed_bytes)],
    );
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn multi_level_enclosing_and_local_classes_shadow_in_exact_lexical_order() {
    let source = "@interface A { int value(); }\n\
        class Outer {\n\
            static final int X = 1;\n\
            static final int OUTER_ONLY = 2;\n\
            class Middle {\n\
                static int X = 10;\n\
                @A(X) int middleUsesMutableX;\n\
                @A(OUTER_ONLY) int middleInheritsOuterConst;\n\
                void work() {\n\
                    final int methodConst = 3;\n\
                    @A(X) class Local {\n\
                        static final int X = 100;\n\
                        @A(X + methodConst + OUTER_ONLY) int localBodyUsesOwnConstantX;\n\
                    }\n\
                }\n\
            }\n\
        }";
    let (db, file) = fixture(source);
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&found),
        [K::NonConstantAnnotationValue; 2],
        "{found:?}"
    );
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        [
            source.find("X) int middleUsesMutableX").unwrap(),
            source.find("X) class Local").unwrap(),
        ]
    );
    assert!(check(&db, file, AnnotationValueNameCheck).is_empty());
}

#[test]
fn generic_constructor_and_cross_parameter_header_annotations_read_declared_parameters() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let source = "@interface IntAnn { int value(); }\n\
        @interface StrAnn { String value(); }\n\
        class C {\n\
            static final int count = 1;\n\
            static final String tag = \"const\";\n\
            @IntAnn(count) <T> C(@StrAnn(tag) int count, @IntAnn(count + 1) String tag) {}\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&found),
        [K::NonConstantAnnotationValue; 3],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["count", "tag", "count + 1"]
    );
    assert!(check(&db, file, AnnotationValueNameCheck).is_empty());
}

#[test]
fn unqualified_instance_field_reports_nonconstant_while_type_qualified_instance_field_is_skipped() {
    let source = "@interface A { int value(); }\n\
        class C {\n\
            int instanceField = 7;\n\
            static int staticMutable = 8;\n\
            @A(instanceField) int bareInstance;\n\
            @A(C.instanceField) int qualifiedInstanceLeftToStaticAccessCheck;\n\
            @A(C.staticMutable) int qualifiedStaticMutable;\n\
        }";
    let (db, file) = fixture(source);

    let val_found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&val_found),
        [K::NonConstantAnnotationValue; 2],
        "{val_found:?}"
    );
    assert_eq!(
        val_found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["instanceField", "C.staticMutable"]
    );
    assert!(check(&db, file, AnnotationValueNameCheck).is_empty());
}

#[test]
fn four_and_five_segment_value_names_distinguish_nested_members_java_subpackages_and_nested_types()
{
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java(
        "package a.b.c;\n\
         public class Outer {\n\
             public static class Inner {\n\
                 public static final int CONST = 1;\n\
                 public static int MUT = 2;\n\
                 public static class DeepType {}\n\
             }\n\
         }",
    );
    let source = "@interface A { int value(); }\n\
        class Use {\n\
            @A(a.b.c.Outer.Inner.CONST) int okConst;\n\
            @A(a.b.c.Outer.Inner.MUT) int nonConst;\n\
            @A(a.b.c.Outer.Inner.MISSING_FIELD) int missingMember;\n\
            @A(a.b.c.Outer.Inner.DeepType) int nestedTypeSkipped;\n\
            @A(a.b.c.d.MissingType.CONST) int missingSubpackage;\n\
            @A(java.lang.MissingInJavaLang.CONST) int missingTypeInJavaLang;\n\
            @A(java.nonexistent.MissingType.CONST) int missingSubpackageUnderJava;\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let val_found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&val_found), [K::NonConstantAnnotationValue]);
    assert_eq!(at(source, &val_found[0]), "a.b.c.Outer.Inner.MUT");

    let name_found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(
        kinds(&name_found),
        [
            K::UnresolvedField,
            K::UnresolvedQualifierSegment,
            K::UnresolvedTypeRef,
            K::UnresolvedQualifierSegment,
        ],
        "{name_found:?}"
    );
    assert_eq!(
        name_found
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        [
            "MISSING_FIELD",
            "a.b.c.d",
            "MissingInJavaLang",
            "java.nonexistent",
        ]
    );
    assert_eq!(name_found[0].args[1], "Inner");
}
