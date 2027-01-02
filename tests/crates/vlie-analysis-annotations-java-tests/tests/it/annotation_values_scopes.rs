// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotation_values::{
    AnnotationElementValueCheck, AnnotationValueNameCheck,
};
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::TestDb;

use super::{at, check, findings, fixture, kinds};

#[test]
fn annotation_scope_on_a_class_is_outside_its_own_body() {
    let source = "@interface A { int value(); } @A(OWN) class C { static final int OWN=1; @A(OWN) int field; @A(OWN) class Nested {} }";
    let found = findings(source, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedName]);
    assert_eq!(at(source, &found[0]), "OWN");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("OWN)").unwrap()
    );
}

#[test]
fn class_header_supertypes_and_type_parameters_resolve_outside_the_declared_class_body() {
    let source = "@interface A { int value(); }\n\
        class Base {}\n\
        class Outer {\n\
            static final int OUTER = 10;\n\
            @A(OUTER) class Child<@A(OWN) T> extends @A(OWN) Base {\n\
                static final int OWN = 20;\n\
                @A(OWN + OUTER) int insideField;\n\
            }\n\
        }";
    let (db, file) = fixture(source);
    let found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedName; 2]);
    assert!(found.iter().all(|d| d.args[0] == "OWN"));
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn annotation_value_fields_resolve_through_inheritance_static_imports_and_nested_types() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Limits { public static final int UNIT=1; public static final int MAX=99; }");
    let source = "import static p.Limits.UNIT; import static p.Limits.*; @interface A { int value(); } interface Base { int INHERITED=1; } class C implements Base { static class Nested { static final int FIELD=2; } @A(UNIT + MAX) int a; @A(INHERITED) int b; @A(Nested.FIELD) int c; @A(p.Limits.MAX) int d; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert!(check(&db, file, AnnotationValueNameCheck).is_empty());
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn annotation_value_body_scopes_resolve_locals_and_missing_names() {
    let source = "@interface A { int value(); } class C { void m(int param) { final int local=1; @A(local) int good; @A(param) int good2; @A(missing) int bad; @A(gone) class Local {} @A(C.unknown) int bad2; } }";
    let found = findings(source, AnnotationValueNameCheck);
    assert_eq!(
        kinds(&found),
        [K::UnresolvedName, K::UnresolvedName, K::UnresolvedField]
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["missing", "gone", "unknown"]
    );
}

#[test]
fn annotation_value_members_of_a_local_class_shadow_outer_bindings() {
    let source = "@interface A { int value(); } class C { void m(int limit) { final int offset=1; class Local { static final int limit=7; @A(limit + offset) int field; @A(limit) void m() {} } } }";
    let (db, file) = fixture(source);
    assert!(check(&db, file, AnnotationValueNameCheck).is_empty());
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn annotation_values_resolve_fields_of_local_and_nested_classes() {
    let source = "@interface A { int value(); } class C { void f() { class Local { static final int CONSTANT = 1; static int MUTABLE; int instance; static int call(){return 1;} static class Nested { static int MUTABLE; } } @A(Local.CONSTANT) int a; @A(Local.MUTABLE) int b; @A(Local.Nested.MUTABLE) int c; @A(Local.UNKNOWN) int d; @A(Local.call) int e; @A(Local.instance) int rejectedByStaticAccess; } }";
    let (db, file) = fixture(source);
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::NonConstantAnnotationValue; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["Local.MUTABLE", "Local.Nested.MUTABLE"]
    );
    let found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedField; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["UNKNOWN", "call"]
    );
}

#[test]
fn annotation_local_qualified_field_revalidates_after_constant_edit() {
    let source = "@interface A { int value(); } class C { void f() { class Local { static int VALUE = 1; } @A(Local.VALUE) int a; } }";
    let (mut db, file) = fixture(source);
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::NonConstantAnnotationValue]);
    db.set_file_text(
        file,
        &source.replace("static int VALUE", "static final int VALUE"),
    );
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
    db.set_file_text(file, source);
    assert_eq!(check(&db, file, AnnotationElementValueCheck), found);
}

#[test]
fn anonymous_class_and_enum_constant_bodies_resolve_own_and_inherited_fields_in_annotation_values()
{
    let source = "@interface A { int value(); }\n\
        class Base { static final int BASE_CONST = 5; }\n\
        enum Mode {\n\
            @A(ENUM_BODY_CONST) FIRST {\n\
                static final int ENUM_BODY_CONST = 9;\n\
                static int ENUM_MUT = 3;\n\
                @A(ENUM_BODY_CONST) int okEnum;\n\
                @A(ENUM_MUT) int nonConstEnum;\n\
                @A(ENUM_MISSING) int missingEnum;\n\
            };\n\
        }\n\
        class Host {\n\
            Object fieldAnon = new @A(ANON_CONST) Base() {\n\
                static final int ANON_CONST = 11;\n\
                static int ANON_MUT = 4;\n\
                @A(ANON_CONST + BASE_CONST) int okFieldAnon;\n\
                @A(ANON_MUT) int nonConstFieldAnon;\n\
                @A(ANON_MISSING) int missingFieldAnon;\n\
            };\n\
            java.util.function.IntFunction<Object> exprLambdaShadow = (int n) -> new Base() {\n\
                static final int n = 1;\n\
                @A(n + BASE_CONST) int shadowedInExprLambda;\n\
            };\n\
            java.util.function.IntFunction<Object> exprLambdaInheritedShadow = (int BASE_CONST) -> new Base() {\n\
                @A(BASE_CONST) int inheritedShadowsLambdaParam;\n\
            };\n\
            void method(int outerParam) {\n\
                final int outerFinal = 2;\n\
                new Base() {\n\
                    static final int outerParam = 99;\n\
                    static int BODY_MUT = 8;\n\
                    @A(outerParam + outerFinal + BASE_CONST) int shadowedOk;\n\
                    @A(BODY_MUT) int nonConstMethodAnon;\n\
                    @A(BODY_MISSING) int missingMethodAnon;\n\
                };\n\
            }\n\
        }";
    let (db, file) = fixture(source);

    let val_found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&val_found),
        [K::NonConstantAnnotationValue; 3],
        "{val_found:?}"
    );
    assert_eq!(
        val_found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["ENUM_MUT", "ANON_MUT", "BODY_MUT"]
    );

    let name_found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&name_found), [K::UnresolvedName; 5], "{name_found:?}");
    assert_eq!(
        name_found
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        [
            "ENUM_BODY_CONST",
            "ENUM_MISSING",
            "ANON_CONST",
            "ANON_MISSING",
            "BODY_MISSING",
        ]
    );
}

#[test]
fn field_initializer_switch_expression_resolves_case_locals_in_annotation_values() {
    let source = "@interface A { int value(); }\n\
        class Host {\n\
            static final int CLASS_CONST = 10;\n\
            int branch = switch (1) {\n\
                case 0:\n\
                    final int caseConst = 7;\n\
                    @A(caseConst + CLASS_CONST) int ok = caseConst;\n\
                    @A(MISSING_IN_SWITCH) int bad = 0;\n\
                    yield ok + bad;\n\
                default:\n\
                    yield 0;\n\
            };\n\
        }";
    let (db, file) = fixture(source);
    let name_found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&name_found), [K::UnresolvedName]);
    assert_eq!(name_found[0].args[0], "MISSING_IN_SWITCH");
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn method_parameter_names_are_visible_to_annotations_on_the_method_and_its_parameters() {
    let source = "@interface A { int value(); } class C { @A(x) void f(int x) {} void g(@A(y) int y) {} @A(missing) void bad(int x) {} }";
    let found = findings(source, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedName]);
    assert_eq!(at(source, &found[0]), "missing");
}

#[test]
fn annotation_values_on_callable_headers_read_the_declared_parameters() {
    let source = "@interface A { int value(); } class C { static final int n=1; @A(n) C(int n) {} @A(n) void m(final int n) {} void f(@A(n) int n) {} @A(n) void other(int... n) {} @A(n) void array(int n[]) {} @A(n) void field() {} }";
    let (db, file) = fixture(source);
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::NonConstantAnnotationValue; 3]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["n"; 3]
    );
    assert!(check(&db, file, AnnotationValueNameCheck).is_empty());
}

#[test]
fn callable_type_annotations_and_lambda_headers_read_parameters_with_exact_categories() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    let source = "@interface IntVal { int value(); }\n\
        @interface StrVal { String value(); }\n\
        class C {\n\
            interface IntOp { int apply(int x); }\n\
            interface StrOp { String apply(String s); }\n\
            interface Pred { boolean test(int n, Object o); }\n\
            <T> @IntVal(x) String afterTypeParam(int x) { return \"\"; }\n\
            void onArrayDim(String @StrVal(\"\" + xs) [] xs) {}\n\
            void onVarargsDim(String @StrVal(\"\" + xs) ... xs) {}\n\
            IntOp typedLambda = (@IntVal(x) int x) -> x;\n\
            IntOp varLambda = (@IntVal(x) var x) -> x;\n\
            StrOp strLambda = (@StrVal(s) String s) -> s;\n\
            Pred exprLambda = (int n, Object o) -> o instanceof @IntVal(n) String matched;\n\
            IntOp exprLambdaShadowed = (int x) -> {\n\
                class Inner { static final int x = 7; @IntVal(x) int ok; }\n\
                return x;\n\
            };\n\
            java.util.function.IntFunction<Object> exprAnonShadowed = (int n) -> new Object() {\n\
                static final int n = 1;\n\
                @IntVal(n) int ok;\n\
            };\n\
            static final int n = 99;\n\
            java.util.function.IntFunction<Object> exprAnonReadsLambdaParam = (int n) -> new Object() {\n\
                @IntVal(n) int bad;\n\
            };\n\
            IntOp missingInLambda = (@IntVal(MISSING_PARAM) int x) -> x;\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let val_found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&val_found),
        [K::NonConstantAnnotationValue; 7],
        "{val_found:?}"
    );
    assert_eq!(
        val_found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["x", "\"\" + xs", "\"\" + xs", "x", "s", "n", "n"]
    );

    let name_found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&name_found), [K::UnresolvedName]);
    assert_eq!(name_found[0].args[0], "MISSING_PARAM");
}

#[test]
fn record_component_and_compact_constructor_annotations_resolve_in_record_scope() {
    let source = "@interface A { int value(); }\n\
        class Outer {\n\
            static final int OUTER_CONST = 3;\n\
            record Rec(@A(OUTER_CONST + REC_CONST) int x, @A(MISSING_COMP) int y) {\n\
                static final int REC_CONST = 4;\n\
                @A(REC_CONST) Rec {}\n\
            }\n\
        }";
    let (db, file) = fixture(source);
    let name_found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&name_found), [K::UnresolvedName]);
    assert_eq!(name_found[0].args[0], "MISSING_COMP");
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn body_scope_annotations_revalidate_as_local_and_enclosing_fields_change() {
    let initial = "@interface A { int value(); }\n\
        class Host {\n\
            void m() {\n\
                final int localVal = 1;\n\
                @A(localVal) int target = 0;\n\
            }\n\
        }";
    let (mut db, file) = fixture(initial);
    assert!(check(&db, file, AnnotationValueNameCheck).is_empty());

    let broken = initial.replace("final int localVal = 1;", "");
    db.set_file_text(file, &broken);
    let found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedName]);
    assert_eq!(found[0].args[0], "localVal");

    let resolved_by_class_field = "@interface A { int value(); }\n\
        class Host {\n\
            static final int localVal = 9;\n\
            void m() {\n\
                @A(localVal) int target = 0;\n\
            }\n\
        }";
    db.set_file_text(file, resolved_by_class_field);
    assert!(check(&db, file, AnnotationValueNameCheck).is_empty());
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn static_and_instance_initializer_blocks_resolve_block_locals_and_enclosing_constants() {
    let source = "@interface A { int value(); }\n\
        class InitHost {\n\
            static final int STATIC_CONST = 100;\n\
            static int STATIC_MUT = 200;\n\
            static {\n\
                final int blockStaticConst = 1;\n\
                @A(STATIC_CONST + blockStaticConst) int okStaticInit = 0;\n\
                @A(STATIC_MUT) int nonConstStaticInit = 0;\n\
                @A(MISSING_IN_STATIC_INIT) int badStaticInit = 0;\n\
            }\n\
            {\n\
                final int blockInstConst = 2;\n\
                @A(STATIC_CONST + blockInstConst) int okInstInit = 0;\n\
                @A(STATIC_MUT) int nonConstInstInit = 0;\n\
                @A(MISSING_IN_INST_INIT) int badInstInit = 0;\n\
            }\n\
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
        ["MISSING_IN_STATIC_INIT", "MISSING_IN_INST_INIT"]
    );

    let val_found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&val_found),
        [K::NonConstantAnnotationValue; 2],
        "{val_found:?}"
    );
    assert!(val_found.iter().all(|d| at(source, d) == "STATIC_MUT"));
}

#[test]
fn enhanced_for_try_resources_catch_clauses_and_control_flow_blocks_resolve_outer_locals() {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang; public interface AutoCloseable { void close() throws Exception; }",
    );
    db.add_java("package java.lang; public class Exception {}");
    db.add_java("package java.lang; public class RuntimeException extends Exception {}");
    let source = "@interface A { int value(); }\n\
        class FlowScopes {\n\
            static final int CLASS_CONST = 5;\n\
            void run(int[] values, boolean cond) throws Exception {\n\
                final int outerLocal = 10;\n\
                for (@A(outerLocal + CLASS_CONST) int item : values) {\n\
                    @A(MISSING_IN_FOREACH_BODY) int insideFor = item;\n\
                }\n\
                for (@A(MISSING_ON_FOREACH_VAR) int item : values) {}\n\
                try (@A(outerLocal) AutoCloseable okRes = null;\n\
                     @A(MISSING_ON_RESOURCE) AutoCloseable badRes = null) {\n\
                } catch (@A(outerLocal) RuntimeException okEx) {\n\
                }\n\
                try {\n\
                } catch (@A(MISSING_ON_CATCH) RuntimeException badEx) {\n\
                }\n\
                if (cond) {\n\
                    final int branchLocal = 3;\n\
                    @A(outerLocal + branchLocal) int okIf = 1;\n\
                } else {\n\
                    @A(branchLocal) int outOfScopeFromIfBranch = 2;\n\
                }\n\
            }\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let name_found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&name_found), [K::UnresolvedName; 5], "{name_found:?}");
    assert_eq!(
        name_found
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        [
            "MISSING_IN_FOREACH_BODY",
            "MISSING_ON_FOREACH_VAR",
            "MISSING_ON_RESOURCE",
            "MISSING_ON_CATCH",
            "branchLocal",
        ]
    );
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn local_records_and_local_enums_resolve_own_static_members_and_enclosing_method_locals() {
    let source = "@interface A { int value(); }\n\
        class Host {\n\
            static final int HOST_CONST = 1;\n\
            void m() {\n\
                final int methodConst = 2;\n\
                record LocalRec(\n\
                    @A(HOST_CONST + methodConst + REC_CONST) int okComp,\n\
                    @A(REC_MUT) int nonConstComp,\n\
                    @A(MISSING_REC_VAL) int badComp\n\
                ) {\n\
                    static final int REC_CONST = 3;\n\
                    static int REC_MUT = 4;\n\
                }\n\
                enum LocalEnum {\n\
                    FIRST;\n\
                    static final int ENUM_CONST = 5;\n\
                    static int ENUM_MUT = 6;\n\
                    @A(HOST_CONST + methodConst + ENUM_CONST) int okField;\n\
                    @A(ENUM_MUT) int nonConstField;\n\
                    @A(MISSING_ENUM_VAL) int badField;\n\
                }\n\
            }\n\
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
        ["REC_MUT", "ENUM_MUT"]
    );

    let name_found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&name_found), [K::UnresolvedName; 2], "{name_found:?}");
    assert_eq!(
        name_found
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        ["MISSING_REC_VAL", "MISSING_ENUM_VAL"]
    );
}

#[test]
fn java8_class_named_var_in_lambda_parameter_uses_declared_type_while_java11_defers_var_to_hir() {
    use vlie_analysis_annotations_java::annotation_values::{ValueKind, check_annotation};
    use vlie_analysis_semantic_context::semantic::SemanticContext;
    use vlie_syntax_kind::SyntaxKind;
    use vlie_type_model::PrimitiveType as P;

    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    let java8_source = "@interface StrVal { String value(); }\n\
        class var {}\n\
        class C {\n\
            interface VarFn { Object apply(var x); }\n\
            VarFn fn = (var n) -> new Object() {\n\
                @StrVal(\"\" + n) int bad;\n\
            };\n\
        }";
    let (file8, _) = db.add_java(java8_source);
    db.seal_workspace();
    super::set_java_release(&mut db, 8, false);
    let found8 = check(&db, file8, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&found8),
        [K::NonConstantAnnotationValue],
        "{found8:?}"
    );
    assert_eq!(at(java8_source, &found8[0]), "\"\" + n");

    // Under Java 11+, both `(var n) -> ...` and `(n) -> ...` defer to the HIR local-kind port
    // rather than reporting in the semantic tier, while an inner constant field still shadows them.
    let mut db11 = TestDb::new();
    db11.add_java("package java.lang; public class Object {}");
    let java11_source = "@interface IntVal { int value(); }\n\
        class C {\n\
            interface IntFn { Object apply(int x); }\n\
            IntFn inferred = (n) -> new Object() { @IntVal(n) int a; };\n\
            IntFn varTyped = (var n) -> new Object() { @IntVal(n) int b; };\n\
            IntFn shadowed = (var n) -> new Object() { static final int n = 1; @IntVal(n) int ok; };\n\
        }";
    let (file11, _) = db11.add_java(java11_source);
    db11.seal_workspace();
    super::set_java_release(&mut db11, 11, false);
    assert!(check(&db11, file11, AnnotationElementValueCheck).is_empty());

    let cx = SemanticContext::new(db11.db(), file11);
    let anns: Vec<_> = cx
        .cst_root()
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::ANNOTATION)
        .collect();
    assert_eq!(anns.len(), 3);
    let as_int = |_, _| Some(ValueKind::Primitive(P::Int));
    let mut out = Vec::new();
    for ann in &anns {
        check_annotation(&cx, ann, Some(&as_int), &mut out);
    }
    assert_eq!(kinds(&out), [K::NonConstantAnnotationValue; 2], "{out:?}");
}
