// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotations::{
    AnnotationDeclarationCheck, AnnotationElementShapeCheck, annotation_type_ref,
};
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_item_tree::TypeRef;
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, TestDb, class_file_bytes, install_class_archive,
};

use super::{at, check, findings, fixture, kinds};

#[test]
fn annotation_type_ref_retains_qualification_and_ignores_element_names() {
    let (db, file) = fixture("@p.Outer.Marker(name = 1) class C {}");
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let node = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::ANNOTATION)
        .unwrap();
    let Some(TypeRef::Named {
        qualifier, name, ..
    }) = annotation_type_ref(&node)
    else {
        panic!("expected a named reference");
    };
    assert_eq!(
        qualifier.iter().map(|n| n.as_str()).collect::<Vec<_>>(),
        ["p", "Outer"]
    );
    assert_eq!(name.as_str(), "Marker");
}

#[test]
fn annotation_type_ref_handles_unqualified_unnamed_pattern_and_non_annotation_nodes() {
    let source = "record Box(Object x) {}\n\
                  @Simple class C {\n\
                      boolean check(Object o) { return o instanceof Box(@Discarded(flag = 1) _); }\n\
                  }";
    let (db, file) = fixture(source);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let annotations: Vec<_> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::ANNOTATION)
        .collect();
    assert_eq!(annotations.len(), 2);
    let Some(TypeRef::Named {
        qualifier, name, ..
    }) = annotation_type_ref(&annotations[0])
    else {
        panic!("expected Simple TypeRef");
    };
    assert!(qualifier.is_empty());
    assert_eq!(name.as_str(), "Simple");
    assert_eq!(annotation_type_ref(&annotations[1]), None);
    assert_eq!(annotation_type_ref(&root), None);
}

#[test]
fn annotation_declaration_check_metadata_exposes_stable_name_and_codes() {
    assert_eq!(
        AnnotationDeclarationCheck.name(),
        "AnnotationDeclarationCheck"
    );
    assert_eq!(
        AnnotationDeclarationCheck.codes(),
        &[
            K::LocalAnnotationInterface,
            K::AnnotationInterfaceTypeParameters,
            K::InvalidAnnotationMemberType,
            K::AnnotationMemberClash,
        ]
    );
    assert_eq!(
        AnnotationElementShapeCheck.name(),
        "AnnotationElementShapeCheck"
    );
    assert_eq!(
        AnnotationElementShapeCheck.codes(),
        &[K::InvalidAnnotationElementShape]
    );
}

#[test]
fn annotation_declaration_rejects_local_and_generic_interfaces() {
    let source = "@interface Generic<T> {} class A { void f() { @interface Local {} } @interface Nested {} }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::AnnotationInterfaceTypeParameters,
            K::LocalAnnotationInterface
        ]
    );
    assert_eq!(at(source, &found[0]), "<T>");
    assert!(at(source, &found[1]).contains("Local"));
}

#[test]
fn annotation_interfaces_are_forbidden_inside_local_anonymous_and_enum_constant_bodies() {
    let source = "class Host {\n\
        @interface Allowed {}\n\
        class Member { @interface AlsoAllowed {} }\n\
        Object field = new Object() { @interface Anonymous {} };\n\
        void f() {\n\
            class Local {\n\
                @interface LocalMember {}\n\
                static class Nested { @interface NestedMember {} }\n\
            }\n\
        }\n\
    }\n\
    enum E { VALUE { @interface ConstantMember {} }; }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert_eq!(kinds(&found), [K::LocalAnnotationInterface; 4]);
    assert!(
        found
            .iter()
            .zip(["Anonymous", "LocalMember", "NestedMember", "ConstantMember"])
            .all(|(d, name)| at(source, d).contains(name))
    );
}

#[test]
fn annotation_interface_in_field_switch_expression_is_local() {
    let source = "class Host {\n\
        int branch = switch (1) {\n\
            case 0:\n\
                @interface ColonSwitchLocal {}\n\
                yield 0;\n\
            default:\n\
                class SwitchClass { @interface NestedInSwitchClass {} }\n\
                yield 1;\n\
        };\n\
        int arrow = switch (1) {\n\
            default -> {\n\
                @interface ArrowBlockLocal {}\n\
                yield 2;\n\
            }\n\
        };\n\
    }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert_eq!(kinds(&found), [K::LocalAnnotationInterface; 3], "{found:?}");
    assert!(at(source, &found[0]).contains("ColonSwitchLocal"));
    assert!(at(source, &found[1]).contains("NestedInSwitchClass"));
    assert!(at(source, &found[2]).contains("ArrowBlockLocal"));
}

#[test]
fn annotation_interfaces_are_allowed_as_members_of_classes_interfaces_enums_records_and_annotations()
 {
    let source = "class InClass { @interface A {} }\n\
                  interface InInterface { @interface B {} }\n\
                  enum InEnum { ONE; @interface C {} }\n\
                  record InRecord(int x) { @interface D {} }\n\
                  @interface InAnnotation { @interface E {} }";
    assert!(findings(source, AnnotationDeclarationCheck).is_empty());
}

#[test]
fn local_and_generic_annotation_interface_reports_both_placement_and_type_parameters() {
    let source = "class Host {\n\
        static { @interface StaticInitGeneric<T, U extends T> {} }\n\
        { @interface InstanceInitLocal {} }\n\
        Host() { @interface CtorLocal<V> {} }\n\
    }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::LocalAnnotationInterface,
            K::AnnotationInterfaceTypeParameters,
            K::LocalAnnotationInterface,
            K::LocalAnnotationInterface,
            K::AnnotationInterfaceTypeParameters,
        ]
    );
    assert_eq!(at(source, &found[1]), "<T, U extends T>");
    assert_eq!(at(source, &found[4]), "<V>");
}

#[test]
fn annotation_elements_allow_only_permitted_types_and_single_dimensional_arrays() {
    let source = "enum E { X } @interface Nested {} class Plain {}\n\
                  @interface A { int i(); boolean b(); char c(); E e(); Nested[] n();\n\
                  int[] one(); int[][] two(); Plain p(); Unknown missing(); }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::InvalidAnnotationMemberType,
            K::InvalidAnnotationMemberType
        ]
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["two", "p"]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["int[][]", "Plain"]
    );
}

#[test]
fn annotation_elements_accept_all_eight_primitives_and_reject_interfaces_and_records() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "enum Color { RED }\n\
        @interface Tag {}\n\
        interface Service {}\n\
        record Pair(int a, int b) {}\n\
        @interface Valid {\n\
            boolean z(); byte b(); short s(); char c();\n\
            int i(); long j(); float f(); double d();\n\
            boolean[] za(); byte[] ba(); short[] sa(); char[] ca();\n\
            int[] ia(); long[] ja(); float[] fa(); double[] da();\n\
            String str(); String[] strs();\n\
            Class<?> raw(); Class<?>[] raws();\n\
            Color color(); Color[] colors();\n\
            Tag tag(); Tag[] tags();\n\
        }\n\
        @interface Invalid {\n\
            Service svc();\n\
            Service[] svcs();\n\
            Pair pair();\n\
            Pair[] pairs();\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationDeclarationCheck);
    assert_eq!(kinds(&found), [K::InvalidAnnotationMemberType; 4]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["svc", "svcs", "pair", "pairs"]
    );
}

#[test]
fn annotation_member_types_validate_void_and_all_array_dimensions() {
    let source = "@interface A { void missing(); int one()[]; int two()[][]; int[] mixed()[]; int[][] leading(); }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert_eq!(kinds(&found), [K::InvalidAnnotationMemberType; 4]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["missing", "two", "mixed", "leading"]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["void", "[][]", "[]", "int[][]"]
    );
}

#[test]
fn annotated_void_element_after_type_parameter_reports_invalid_member_type_and_shape() {
    let source = "@interface Mark {}\n\
                  @interface A { <T> @Mark void annotatedVoid(); }";
    let (db, file) = fixture(source);
    let decl_found = check(&db, file, AnnotationDeclarationCheck);
    assert_eq!(kinds(&decl_found), [K::InvalidAnnotationMemberType]);
    assert_eq!(decl_found[0].args[0], "annotatedVoid");
    assert_eq!(at(source, &decl_found[0]), "@Mark void");
    let shape_found = check(&db, file, AnnotationElementShapeCheck);
    assert_eq!(kinds(&shape_found), [K::InvalidAnnotationElementShape]);
    assert_eq!(shape_found[0].args[0], "annotatedVoid");
}

#[test]
fn annotation_member_type_allows_a_class_whose_type_argument_is_an_array() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Class<T> {}");
    db.add_java("package java.lang; public class String {}");
    let source = "@interface A { Class<int[][]> nested(); Class<? extends String[]> bounded(); Class<int[]> array()[]; String text(); }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert!(check(&db, file, AnnotationDeclarationCheck).is_empty());
}

#[test]
fn annotation_member_types_resolve_local_class_and_enum_identities() {
    let source = "class Host { void f() { class Local { class Plain {} enum Choice { X } @interface Mark { Plain bad(); Choice good(); Plain[] alsoBad(); Missing unresolved(); } } } }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::LocalAnnotationInterface,
            K::InvalidAnnotationMemberType,
            K::InvalidAnnotationMemberType
        ]
    );
    assert_eq!(at(source, &found[1]).trim(), "Plain");
    assert_eq!(at(source, &found[2]).trim(), "Plain[]");
}

#[test]
fn local_interface_record_and_nested_annotation_member_types_distinguish_valid_kinds() {
    let source = "class Host {\n\
        void f() {\n\
            class Container {\n\
                interface LocalApi {}\n\
                record LocalRec(int v) {}\n\
                @interface LocalTag {}\n\
                enum LocalMode { FAST }\n\
                @interface Subject {\n\
                    LocalTag tag();\n\
                    LocalTag[] tags();\n\
                    LocalMode[] modes();\n\
                    LocalApi badApi();\n\
                    LocalRec badRec();\n\
                }\n\
            }\n\
        }\n\
    }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::LocalAnnotationInterface,
            K::LocalAnnotationInterface,
            K::InvalidAnnotationMemberType,
            K::InvalidAnnotationMemberType,
        ]
    );
    assert_eq!(found[2].args[0], "badApi");
    assert_eq!(found[3].args[0], "badRec");
}

#[test]
fn annotation_interface_type_variables_are_invalid_member_types() {
    let source = "@interface Generic<T> { T value(); T[] array(); }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::AnnotationInterfaceTypeParameters,
            K::InvalidAnnotationMemberType,
            K::InvalidAnnotationMemberType
        ]
    );
    assert_eq!(at(source, &found[1]).trim(), "T");
    assert_eq!(at(source, &found[2]).trim(), "T[]");
}

#[test]
fn enclosing_class_and_element_type_parameters_are_invalid_annotation_member_types() {
    let source = "class Outer<T> {\n\
        @interface Nested {\n\
            T fromEnclosing();\n\
            <U> U fromElement();\n\
            <V> V[] fromElementArray();\n\
        }\n\
    }";
    let (db, file) = fixture(source);
    let decl_found = check(&db, file, AnnotationDeclarationCheck);
    assert_eq!(kinds(&decl_found), [K::InvalidAnnotationMemberType; 2]);
    assert_eq!(
        decl_found
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        ["fromElement", "fromElementArray"]
    );
    let shape_found = check(&db, file, AnnotationElementShapeCheck);
    assert_eq!(kinds(&shape_found), [K::InvalidAnnotationElementShape; 2]);
}

#[test]
fn binary_enum_and_annotation_return_types_are_accepted_while_binary_classes_are_rejected() {
    let mut db = TestDb::new();
    let source = "import api.*;\n\
        @interface Subject {\n\
            BinEnum mode();\n\
            BinEnum[] modes();\n\
            BinAnn nested();\n\
            BinAnn[] nesteds();\n\
            BinClass badClass();\n\
            BinInterface badInterface();\n\
            BinEnum[][] badTwoDim();\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let bin_enum = class_file_bytes(&ClassFileSpec {
        internal_name: "api/BinEnum",
        super_internal: "java/lang/Enum",
        access_flags: 0x4021,
        ..Default::default()
    });
    let bin_ann = class_file_bytes(&ClassFileSpec {
        internal_name: "api/BinAnn",
        access_flags: 0x2601,
        interfaces: &["java/lang/annotation/Annotation"],
        methods: &[ClassMemberSpec {
            name: "value",
            descriptor: "()I",
            access_flags: 0x0401,
            ..Default::default()
        }],
        ..Default::default()
    });
    let bin_class = class_file_bytes(&ClassFileSpec {
        internal_name: "api/BinClass",
        ..Default::default()
    });
    let bin_iface = class_file_bytes(&ClassFileSpec {
        internal_name: "api/BinInterface",
        access_flags: 0x0601,
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "api",
        &[
            ("api/BinEnum.class", &bin_enum),
            ("api/BinAnn.class", &bin_ann),
            ("api/BinClass.class", &bin_class),
            ("api/BinInterface.class", &bin_iface),
        ],
    );
    let found = check(&db, file, AnnotationDeclarationCheck);
    assert_eq!(kinds(&found), [K::InvalidAnnotationMemberType; 3]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["badClass", "badInterface", "badTwoDim"]
    );
}

#[test]
fn annotation_elements_cannot_clash_with_object_or_annotation_members() {
    let source = "@interface A { int hashCode(); String toString(); Class annotationType(); int other(); int hashCode(int n); }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert!(found.iter().all(|d| d.kind == K::AnnotationMemberClash));
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["hashCode", "toString", "annotationType"]
    );
}

#[test]
fn annotation_members_cannot_clash_with_protected_object_methods() {
    let source = "@interface A { int clone(); int finalize(); int clone(int n); int other(); }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert_eq!(kinds(&found), [K::AnnotationMemberClash; 2]);
    assert_eq!(
        found
            .iter()
            .map(|d| (at(source, d), d.args[1].as_str()))
            .collect::<Vec<_>>(),
        [("clone", "Object"), ("finalize", "Object")]
    );
}

#[test]
fn clashing_annotation_element_with_invalid_return_type_reports_both_type_and_clash() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "@interface A {\n\
        void clone();\n\
        Object hashCode();\n\
        int[][] toString();\n\
        Class<?> getClass();\n\
        int notify();\n\
        int notifyAll();\n\
        int wait();\n\
        boolean equals(Object other);\n\
    }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationDeclarationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::InvalidAnnotationMemberType,
            K::AnnotationMemberClash,
            K::InvalidAnnotationMemberType,
            K::AnnotationMemberClash,
            K::InvalidAnnotationMemberType,
            K::AnnotationMemberClash,
        ]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["void", "clone", "Object", "hashCode", "int[][]", "toString"]
    );
}

#[test]
fn annotation_declaration_ignores_constant_fields_and_nested_types_in_body() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let source = "@interface A {\n\
        int hashCode = 1;\n\
        Object CONSTANT_OBJECT = null;\n\
        class NestedPlain {}\n\
        enum NestedEnum { ONE }\n\
        NestedEnum ok();\n\
    }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert!(check(&db, file, AnnotationDeclarationCheck).is_empty());
    assert!(check(&db, file, AnnotationElementShapeCheck).is_empty());
}

#[test]
fn annotation_element_shapes_report_once_for_each_invalid_method() {
    let source = "@interface A { int a(int n); <T> int b(); int c() throws X; <T> int d(T n) throws X; int valid(); } class C { int regular(int n) {return n;} }";
    let found = findings(source, AnnotationElementShapeCheck);
    assert_eq!(kinds(&found), [K::InvalidAnnotationElementShape; 4]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["a", "b", "c", "d"]
    );
}

#[test]
fn annotation_element_shapes_ignore_empty_parameter_lists_and_check_nested_annotations() {
    let source = "class Outer {\n\
        @interface Clean { int x(); int y() default 1; }\n\
        @interface Broken {\n\
            int varargs(int... xs);\n\
            int multiThrows() throws A, B;\n\
            <A, B> int twoTypeParams();\n\
        }\n\
    }";
    let found = findings(source, AnnotationElementShapeCheck);
    assert_eq!(kinds(&found), [K::InvalidAnnotationElementShape; 3]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["varargs", "multiThrows", "twoTypeParams"]
    );
}

#[test]
fn annotation_member_type_revalidates_when_referenced_type_changes_kind() {
    let mut db = TestDb::new();
    let (dep, _) = db.add_file_at(
        "p/Payload.java",
        "package p; public class Payload {}",
        vlie_salsa::Language::Java,
    );
    let source = "import p.Payload; @interface Holder { Payload value(); Payload[] items(); }";
    let (file, _) = db.add_file_at("Holder.java", source, vlie_salsa::Language::Java);
    db.seal_workspace();

    assert_eq!(
        kinds(&check(&db, file, AnnotationDeclarationCheck)),
        [K::InvalidAnnotationMemberType; 2]
    );

    db.set_file_text(dep, "package p; public enum Payload { ONE }");
    assert!(check(&db, file, AnnotationDeclarationCheck).is_empty());

    db.set_file_text(dep, "package p; public @interface Payload {}");
    assert!(check(&db, file, AnnotationDeclarationCheck).is_empty());

    db.set_file_text(dep, "package p; public record Payload(int x) {}");
    assert_eq!(
        kinds(&check(&db, file, AnnotationDeclarationCheck)),
        [K::InvalidAnnotationMemberType; 2]
    );
}

#[test]
fn binary_member_type_revalidates_when_archive_switches_between_class_and_enum() {
    let mut db = TestDb::new();
    let source = "@interface Holder { api.Kind value(); }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let as_class = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Kind",
        ..Default::default()
    });
    install_class_archive(&mut db, "kind-jar", &[("api/Kind.class", &as_class)]);
    assert_eq!(
        kinds(&check(&db, file, AnnotationDeclarationCheck)),
        [K::InvalidAnnotationMemberType]
    );

    let as_enum = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Kind",
        super_internal: "java/lang/Enum",
        access_flags: 0x4021,
        ..Default::default()
    });
    install_class_archive(&mut db, "kind-jar", &[("api/Kind.class", &as_enum)]);
    assert!(check(&db, file, AnnotationDeclarationCheck).is_empty());
}
