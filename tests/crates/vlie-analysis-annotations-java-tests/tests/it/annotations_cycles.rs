// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotations::CyclicAnnotationElementCheck;
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, TestDb, class_file_bytes, install_class_archive,
};

use super::{at, check, findings, kinds};

#[test]
fn cyclic_annotation_element_check_exposes_name_and_code() {
    assert_eq!(
        CyclicAnnotationElementCheck.name(),
        "CyclicAnnotationElementCheck"
    );
    assert_eq!(
        CyclicAnnotationElementCheck.codes(),
        &[K::CyclicAnnotationElement]
    );
}

#[test]
fn annotation_cycles_report_only_the_first_owner_in_each_cycle() {
    let source = "@interface A { A self(); } @interface B { C next(); } @interface C { B back(); }\n\
                  @interface D { int ok(); } @interface E { D noCycle(); Unknown unknown(); }";
    let found = findings(source, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&found), [K::CyclicAnnotationElement; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["self", "next"]
    );
}

#[test]
fn array_components_participate_in_annotation_cycles() {
    let source = "@interface A { A[] self(); } @interface B { C[] next(); } @interface C { B back(); }\n\
                  @interface D { int[] safe(); } @interface E { D[] noCycle(); }";
    let found = findings(source, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&found), [K::CyclicAnnotationElement; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["self", "next"]
    );
}

#[test]
fn annotation_cycle_walk_follows_an_edit_in_another_file() {
    let mut db = TestDb::new();
    let (first, _) = db.add_file_at(
        "A.java",
        "@interface A { B next(); }",
        vlie_salsa::Language::Java,
    );
    let (second, _) = db.add_file_at(
        "B.java",
        "@interface B { A back(); }",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();
    assert_eq!(
        kinds(&check(&db, first, CyclicAnnotationElementCheck)),
        [K::CyclicAnnotationElement]
    );
    assert!(check(&db, second, CyclicAnnotationElementCheck).is_empty());
    db.set_file_text(second, "@interface B { int leaf(); }");
    assert!(check(&db, first, CyclicAnnotationElementCheck).is_empty());
}

#[test]
fn annotation_cycles_do_not_report_a_root_that_only_reaches_a_different_cycle() {
    let source = "@interface Outside { B chain(); } @interface B { C next(); } @interface C { B back(); } @interface Separate { Separate self(); }";
    let found = findings(source, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&found), [K::CyclicAnnotationElement; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["next", "self"]
    );
}

#[test]
fn annotation_cycles_follow_qualified_member_type_identity() {
    let source = "class Outer { @interface A { Outer.B[] next(); } @interface B { Outer.A back(); } } class Other { @interface A { int leaf(); } }";
    let found = findings(source, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&found), [K::CyclicAnnotationElement]);
    assert_eq!(found[0].args[0], "next");
    let source = "class Outer { @interface A { Other.A next(); } } class Other { @interface A { int leaf(); } }";
    assert!(findings(source, CyclicAnnotationElementCheck).is_empty());
}

#[test]
fn annotation_cycle_search_examines_sibling_edges_after_an_acyclic_branch() {
    let source = "@interface A { Leaf first(); B second(); } @interface Leaf { int n(); } @interface B { Leaf safe(); A back(); }";
    let found = findings(source, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&found), [K::CyclicAnnotationElement]);
    assert_eq!(found[0].args[0], "second");
}

#[test]
fn multiple_direct_self_cycles_on_one_annotation_each_report_in_declaration_order() {
    let source = "@interface SelfLoop {\n\
        int ok();\n\
        SelfLoop first();\n\
        SelfLoop[] second();\n\
        String label();\n\
        SelfLoop third();\n\
    }";
    let found = findings(source, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&found), [K::CyclicAnnotationElement; 3]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["first", "second", "third"]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["SelfLoop first", "SelfLoop[] second", "SelfLoop third"]
    );
}

#[test]
fn independent_indirect_cycles_from_canonical_owner_report_each_distinct_branch_once() {
    let source = "@interface Hub {\n\
        Left leftFirst();\n\
        Left leftDuplicate();\n\
        Right rightBranch();\n\
    }\n\
    @interface Left { Hub back(); }\n\
    @interface Right { Hub[] back(); }";
    let found = findings(source, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&found), [K::CyclicAnnotationElement; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["leftFirst", "rightBranch"]
    );
}

#[test]
fn sibling_element_reaching_canonical_owner_only_through_visited_cycle_is_not_re_reported() {
    let source = "@interface A {\n\
        B first();\n\
        C second();\n\
    }\n\
    @interface B { A back(); }\n\
    @interface C { B throughB(); }";
    let found = findings(source, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&found), [K::CyclicAnnotationElement]);
    assert_eq!(found[0].args[0], "first");
}

#[test]
fn shared_strongly_connected_component_with_cross_link_reports_only_earliest_owner() {
    for b_body in ["A backToA(); C toC();", "C toC(); A backToA();"] {
        let source = format!(
            "@interface A {{ B toB(); }}\n\
             @interface B {{ {b_body} }}\n\
             @interface C {{ B backToB(); }}"
        );
        let found = findings(&source, CyclicAnnotationElementCheck);
        assert_eq!(kinds(&found), [K::CyclicAnnotationElement], "{source}");
        assert_eq!(found[0].args[0], "toB", "{source}");

        let cross_to_a = format!(
            "@interface A {{ B b(); C c(); }}\n\
             @interface B {{ {b_body} }}\n\
             @interface C {{ A a(); }}"
        );
        let cross_found = findings(&cross_to_a, CyclicAnnotationElementCheck);
        assert_eq!(
            kinds(&cross_found),
            [K::CyclicAnnotationElement],
            "{cross_to_a}"
        );
        assert_eq!(cross_found[0].args[0], "b", "{cross_to_a}");
    }
}

#[test]
fn diamond_dag_without_back_edge_and_self_type_argument_on_class_are_acyclic() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "@interface Root {\n\
        Left left();\n\
        Right right();\n\
        Class<? extends Root> selfClassLiteral();\n\
        Class<Root[]> selfArrayClassLiteral();\n\
    }\n\
    @interface Left { Bottom shared(); }\n\
    @interface Right { Bottom[] shared(); }\n\
    @interface Bottom { int value(); }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert!(check(&db, file, CyclicAnnotationElementCheck).is_empty());
}

#[test]
fn four_node_cycle_across_packages_resolves_each_hop_in_its_declaring_file_imports() {
    let mut db = TestDb::new();
    let (f1, _) = db.add_file_at(
        "a/First.java",
        "package a; import b.Second; public @interface First { Second step(); }",
        vlie_salsa::Language::Java,
    );
    let (f2, _) = db.add_file_at(
        "b/Second.java",
        "package b; import c.Third; public @interface Second { Third[] step(); }",
        vlie_salsa::Language::Java,
    );
    let (f3, _) = db.add_file_at(
        "c/Third.java",
        "package c; import d.Fourth; public @interface Third { Fourth step(); }",
        vlie_salsa::Language::Java,
    );
    let (f4, _) = db.add_file_at(
        "d/Fourth.java",
        "package d; import a.First; public @interface Fourth { First step(); }",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();

    let found_first = check(&db, f1, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&found_first), [K::CyclicAnnotationElement]);
    assert_eq!(found_first[0].args[0], "step");
    assert!(check(&db, f2, CyclicAnnotationElementCheck).is_empty());
    assert!(check(&db, f3, CyclicAnnotationElementCheck).is_empty());
    assert!(check(&db, f4, CyclicAnnotationElementCheck).is_empty());

    // Break the 4-hop cycle at c/Third.java -> d/Fourth.java and turn c <-> d into a 2-cycle.
    db.set_file_text(
        f4,
        "package d; import c.Third; public @interface Fourth { Third back(); }",
    );
    assert!(check(&db, f1, CyclicAnnotationElementCheck).is_empty());
    assert!(check(&db, f2, CyclicAnnotationElementCheck).is_empty());
    let found_third = check(&db, f3, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&found_third), [K::CyclicAnnotationElement]);
    assert_eq!(found_third[0].args[0], "step");
    assert!(check(&db, f4, CyclicAnnotationElementCheck).is_empty());
}

#[test]
fn cross_file_namesake_imports_prevent_phantom_cycles_between_distinct_packages() {
    let mut db = TestDb::new();
    let (fa, _) = db.add_file_at(
        "p/Alpha.java",
        "package p; import q.Beta; public @interface Alpha { Beta next(); }",
        vlie_salsa::Language::Java,
    );
    let (fb, _) = db.add_file_at(
        "q/Beta.java",
        "package q; import r.Alpha; public @interface Beta { Alpha leaf(); }",
        vlie_salsa::Language::Java,
    );
    let (fc, _) = db.add_file_at(
        "r/Alpha.java",
        "package r; public @interface Alpha { int id(); }",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();

    assert!(check(&db, fa, CyclicAnnotationElementCheck).is_empty());
    assert!(check(&db, fb, CyclicAnnotationElementCheck).is_empty());
    assert!(check(&db, fc, CyclicAnnotationElementCheck).is_empty());

    // Redirect q/Beta.java's import from r.Alpha to p.Alpha: now p.Alpha <-> q.Beta forms a real cycle.
    db.set_file_text(
        fb,
        "package q; import p.Alpha; public @interface Beta { Alpha leaf(); }",
    );
    assert_eq!(
        kinds(&check(&db, fa, CyclicAnnotationElementCheck)),
        [K::CyclicAnnotationElement]
    );
    assert!(check(&db, fb, CyclicAnnotationElementCheck).is_empty());
}

#[test]
fn non_annotation_and_binary_annotation_targets_terminate_cycle_walk_safely() {
    let mut db = TestDb::new();
    let source = "class Plain {}\n\
        enum Mode { ON }\n\
        @interface Subject {\n\
            Plain plain();\n\
            Mode mode();\n\
            api.BinAnn binary();\n\
            void nothing();\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let bin_ann = class_file_bytes(&ClassFileSpec {
        internal_name: "api/BinAnn",
        access_flags: 0x2601,
        interfaces: &["java/lang/annotation/Annotation"],
        methods: &[ClassMemberSpec {
            name: "back",
            descriptor: "()LSubject;",
            access_flags: 0x0401,
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(&mut db, "bin-ann", &[("api/BinAnn.class", &bin_ann)]);
    assert!(check(&db, file, CyclicAnnotationElementCheck).is_empty());
}

#[test]
fn multidimensional_array_components_still_participate_in_cycle_detection() {
    let source = "@interface Multi { Multi[][] matrix(); }";
    let found = findings(source, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&found), [K::CyclicAnnotationElement]);
    assert_eq!(found[0].args[0], "matrix");
}

#[test]
fn cycle_owner_shifts_when_earlier_declaration_is_edited_into_existing_cycle() {
    let mut db = TestDb::new();
    let (early, _) = db.add_file_at(
        "a/Early.java",
        "package a; public @interface Early { int leaf(); }",
        vlie_salsa::Language::Java,
    );
    let (mid, _) = db.add_file_at(
        "b/Mid.java",
        "package b; import c.Late; public @interface Mid { Late toLate(); }",
        vlie_salsa::Language::Java,
    );
    let (late, _) = db.add_file_at(
        "c/Late.java",
        "package c; import b.Mid; public @interface Late { Mid toMid(); }",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();

    assert!(check(&db, early, CyclicAnnotationElementCheck).is_empty());
    assert_eq!(
        kinds(&check(&db, mid, CyclicAnnotationElementCheck)),
        [K::CyclicAnnotationElement]
    );
    assert!(check(&db, late, CyclicAnnotationElementCheck).is_empty());

    // Join Early into Mid <-> Late: Early <-> Mid <-> Late now reports only at Early!
    db.set_file_text(
        early,
        "package a; import b.Mid; public @interface Early { Mid intoMid(); }",
    );
    db.set_file_text(
        late,
        "package c; import a.Early; import b.Mid; public @interface Late { Mid toMid(); Early toEarly(); }",
    );
    let early_found = check(&db, early, CyclicAnnotationElementCheck);
    assert_eq!(kinds(&early_found), [K::CyclicAnnotationElement]);
    assert_eq!(early_found[0].args[0], "intoMid");
    assert!(check(&db, mid, CyclicAnnotationElementCheck).is_empty());
    assert!(check(&db, late, CyclicAnnotationElementCheck).is_empty());
}

#[test]
fn local_annotation_interface_is_ignored_without_panicking_in_cycle_check() {
    let source = "class Host {\n\
        void f() {\n\
            @interface LocalCycle { LocalCycle self(); }\n\
        }\n\
    }";
    assert!(findings(source, CyclicAnnotationElementCheck).is_empty());
}
