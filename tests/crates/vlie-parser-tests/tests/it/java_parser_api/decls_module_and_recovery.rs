// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for Java declarations, `module-info.java`, error recovery,
//! and full-vs-diet parity in `vlie-parser-java`.

use vlie_ast_java::SourceFile;
use vlie_diagnostics::DiagnosticKind as D;
use vlie_parser_java::{
    parse_java_at_raw, parse_java_module_as, parse_java_raw, parse_java_type_raw,
};
use vlie_syntax::parser::token_source::measure_kind_reads;
use vlie_syntax::parser::{AstNode, ParseMode, ParseResult, SyntaxNode};
use vlie_syntax_kind::SyntaxKind as K;

fn parse_full(src: &str) -> ParseResult {
    let res = parse_java_raw(src, ParseMode::Full);
    assert_eq!(res.cst().text().to_string(), src, "full parse lost text");
    res
}

fn parse_diet(src: &str) -> ParseResult {
    let res = parse_java_raw(src, ParseMode::Diet);
    assert_eq!(res.cst().text().to_string(), src, "diet parse lost text");
    res
}

fn parse_module(src: &str) -> ParseResult {
    let res = parse_java_at_raw("module-info.java", src, ParseMode::Full);
    assert_eq!(res.cst().text().to_string(), src, "module parse lost text");
    res
}

fn err_kinds(res: &ParseResult) -> Vec<D> {
    res.errors.iter().map(|d| d.kind).collect()
}

fn count_kind(root: &SyntaxNode, kind: K) -> usize {
    root.descendants().filter(|n| n.kind() == kind).count()
}

fn assert_counts(root: &SyntaxNode, expected: &[(K, usize)]) {
    for &(kind, count) in expected {
        assert_eq!(count_kind(root, kind), count, "{kind:?} in:\n{root:#?}");
    }
}

fn node_texts(root: &SyntaxNode, kind: K) -> Vec<String> {
    root.descendants()
        .filter(|n| n.kind() == kind)
        .map(|n| n.text().to_string().trim().to_owned())
        .collect()
}

fn collect_skeleton_without_bodies(node: &SyntaxNode, out: &mut Vec<(K, String)>) {
    if matches!(node.kind(), K::BLOCK | K::BLOCK_STUB) {
        out.push((K::BLOCK, node.text().to_string().trim().to_owned()));
        return;
    }
    out.push((node.kind(), String::new()));
    for elem in node.children_with_tokens() {
        match elem {
            rowan::NodeOrToken::Node(child) => collect_skeleton_without_bodies(&child, out),
            rowan::NodeOrToken::Token(tok) if !tok.kind().is_trivia() => {
                out.push((tok.kind(), tok.text().to_owned()));
            }
            rowan::NodeOrToken::Token(_) => {}
        }
    }
}

fn assert_diet_full_parity(src: &str, expected_bodies: usize) -> (ParseResult, ParseResult) {
    let full = parse_full(src);
    let diet = parse_diet(src);
    let (full_root, diet_root) = (full.cst(), diet.cst());

    assert_counts(
        &diet_root,
        &[(K::BLOCK, 0), (K::BLOCK_STUB, expected_bodies)],
    );
    assert!(
        count_kind(&full_root, K::BLOCK) >= expected_bodies,
        "{full_root:#?}"
    );
    assert_eq!(count_kind(&full_root, K::BLOCK_STUB), 0);

    let (mut full_skel, mut diet_skel) = (Vec::new(), Vec::new());
    collect_skeleton_without_bodies(&full_root, &mut full_skel);
    collect_skeleton_without_bodies(&diet_root, &mut diet_skel);
    assert_eq!(
        full_skel, diet_skel,
        "CST outside skipped bodies diverged:\n{src}"
    );
    (full, diet)
}

#[test]
fn compilation_unit_prologue_packages_imports_and_extraneous_semicolons() {
    let src = "\
@Deprecated package com.example.app;
import java.util.List;
import java.util.*;
import static java.lang.Math.PI;
import static java.util.Collections.*;
import module java.base;
import module.Foo;
class C {}";
    let res = parse_full(src);
    assert_eq!(err_kinds(&res), [], "{:?}", res.errors);
    let root = res.cst();
    assert_counts(
        &root,
        &[
            (K::PACKAGE_DECL, 1),
            (K::IMPORT_DECL, 5),
            (K::IMPORT_MODULE_DECL, 1),
            (K::CLASS_DECL, 1),
        ],
    );

    let pkg = root
        .descendants()
        .find(|n| n.kind() == K::PACKAGE_DECL)
        .unwrap();
    assert_eq!(count_kind(&pkg, K::ANNOTATION), 1);
    assert_eq!(
        node_texts(&pkg, K::NAME_REF),
        ["Deprecated", "com", "example", "app"]
    );

    let mod_imp = root
        .descendants()
        .find(|n| n.kind() == K::IMPORT_MODULE_DECL)
        .unwrap();
    assert_eq!(node_texts(&mod_imp, K::NAME_REF), ["java", "base"]);

    let extra = parse_full(";; import java.util.List; ; class C {}");
    assert_eq!(err_kinds(&extra), [D::JExtraneousSemicolon]);
    assert_counts(&extra.cst(), &[(K::IMPORT_DECL, 1), (K::CLASS_DECL, 1)]);

    for (broken, expected) in [
        ("import Foo; class C {}", D::JExpectedDot),
        ("import java.util.List class C {}", D::JExpectedSemicolon),
        (
            "import java.util.List extra; class C {}",
            D::JUnexpectedInImport,
        ),
        ("import java.util.; class C {}", D::JExpectedDot),
    ] {
        let r = parse_full(broken);
        assert_eq!(err_kinds(&r), [expected], "{broken}");
        assert_counts(&r.cst(), &[(K::IMPORT_DECL, 1), (K::CLASS_DECL, 1)]);
    }

    let only_anns = parse_full("@A @B(1)");
    assert_eq!(err_kinds(&only_anns), []);
    assert_counts(
        &only_anns.cst(),
        &[
            (K::MODIFIER_LIST, 1),
            (K::ANNOTATION, 2),
            (K::CLASS_DECL, 0),
        ],
    );
}

#[test]
fn compact_compilation_unit_implicit_class_and_members() {
    let src = "\
import module java.base;
int count = 0;
<T> T id(T x) { return x; }
void main() { count++; }
class Helper {}";
    let res = parse_full(src);
    assert_eq!(err_kinds(&res), [], "{:?}", res.errors);
    let root = res.cst();
    assert_counts(
        &root,
        &[
            (K::IMPORT_MODULE_DECL, 1),
            (K::CLASS_DECL, 2),
            (K::CLASS_BODY, 2),
            (K::FIELD_DECL, 1),
            (K::METHOD_DECL, 2),
        ],
    );

    let implicit = root.children().find(|n| n.kind() == K::CLASS_DECL).unwrap();
    assert!(implicit.children().all(|c| c.kind() != K::NAME));
    let helper = implicit
        .descendants()
        .skip(1)
        .find(|n| n.kind() == K::CLASS_DECL)
        .unwrap();
    assert_eq!(node_texts(&helper, K::NAME), ["Helper"]);

    let leading_semi = parse_full(";; void main() {}");
    assert_eq!(err_kinds(&leading_semi), []);
    assert_counts(
        &leading_semi.cst(),
        &[(K::CLASS_DECL, 1), (K::METHOD_DECL, 1)],
    );

    let explicit = parse_full("class Explicit { void main() {} }");
    assert_eq!(err_kinds(&explicit), []);
    let cls = explicit
        .cst()
        .children()
        .find(|n| n.kind() == K::CLASS_DECL)
        .unwrap();
    assert!(cls.children().any(|c| c.kind() == K::NAME));
}

#[test]
fn type_declarations_class_interface_annotation_and_sealed_permits() {
    let src = "\
public sealed class Base<T extends Number> extends Object implements Runnable, AutoCloseable permits Sub, Leaf {
    public void run() {}
    public void close() {}
}
non-sealed class Sub extends Base<Integer> {}
final class Leaf extends Base<Long> {}
sealed interface Shape extends Cloneable permits Circle {}
final class Circle implements Shape {}
public @interface Config {
    String name() default \"app\";
    int[] ports() default {80, 443};
    Deprecated meta() default @Deprecated;
}";
    let res = parse_full(src);
    assert_eq!(err_kinds(&res), [], "{:?}", res.errors);
    let root = res.cst();
    assert_counts(
        &root,
        &[
            (K::CLASS_DECL, 4),
            (K::INTERFACE_DECL, 1),
            (K::ANNOTATION_DECL, 1),
            (K::SUPER_CLASS, 3),
            (K::IMPLEMENTS_LIST, 2),
            (K::EXTENDS_LIST, 1),
            (K::PERMITS_LIST, 2),
            (K::TYPE_PARAM_LIST, 1),
        ],
    );
    let ann_decl = root
        .descendants()
        .find(|n| n.kind() == K::ANNOTATION_DECL)
        .unwrap();
    assert_eq!(count_kind(&ann_decl, K::METHOD_DECL), 3);
}

#[test]
fn missing_type_declaration_names_and_extends_recovery() {
    type Case<'a> = (&'a str, D, &'a [(K, usize)]);
    let cases: &[Case<'_>] = &[
        (
            "interface 42 { void f(); }",
            D::JExpectedIdent,
            &[(K::INTERFACE_DECL, 1), (K::ERROR, 1), (K::METHOD_DECL, 1)],
        ),
        (
            "class { int x; }",
            D::JExpectedIdent,
            &[(K::CLASS_DECL, 1), (K::FIELD_DECL, 1)],
        ),
        (
            "enum { A, B }",
            D::JExpectedIdent,
            &[(K::ENUM_DECL, 1), (K::ENUM_CONSTANT, 2)],
        ),
        (
            "@interface { int v(); }",
            D::JExpectedIdent,
            &[(K::ANNOTATION_DECL, 1), (K::METHOD_DECL, 1)],
        ),
        (
            "class A extends { int x; }",
            D::JExpectedExtendsImplements,
            &[(K::CLASS_DECL, 1), (K::SUPER_CLASS, 1), (K::FIELD_DECL, 1)],
        ),
    ];
    for &(src, diag, counts) in cases {
        let res = parse_full(src);
        assert_eq!(err_kinds(&res), [diag], "{src}");
        assert_counts(&res.cst(), counts);
    }
}

#[test]
fn enum_declarations_constants_members_and_diagnostics() {
    let valid = "\
enum Color implements Runnable {
    @Deprecated RED(1),
    GREEN(2) { @Override public void run() {} },
    BLUE,;
    private final int code;
    Color(int code) { this.code = code; }
    public void run() {}
}";
    let res = parse_full(valid);
    assert_eq!(err_kinds(&res), [], "{:?}", res.errors);
    assert_counts(
        &res.cst(),
        &[
            (K::ENUM_DECL, 1),
            (K::IMPLEMENTS_LIST, 1),
            (K::ENUM_BODY, 1),
            (K::ENUM_CONSTANT, 3),
            (K::CONSTRUCTOR_DECL, 1),
            (K::FIELD_DECL, 1),
            (K::METHOD_DECL, 2),
        ],
    );

    let ext = parse_full("enum E extends X {}");
    assert_eq!(
        err_kinds(&ext),
        [
            D::JExpectedLBrace,
            D::JEnumWithExtendsClause,
            D::JExpectedRBrace
        ]
    );
    assert_eq!(count_kind(&ext.cst(), K::ENUM_DECL), 1);

    let after_semi = parse_full("enum E { A; B, C; }");
    assert_eq!(err_kinds(&after_semi), [D::JEnumConstantNotExpected]);
    assert_eq!(count_kind(&after_semi.cst(), K::ENUM_CONSTANT), 3);

    let member_first = parse_full("enum E { int x; }");
    assert_eq!(err_kinds(&member_first), [D::JUnexpectedInEnumBody]);
    assert_counts(
        &member_first.cst(),
        &[(K::ENUM_DECL, 1), (K::FIELD_DECL, 1)],
    );
}

#[test]
fn record_declarations_components_compact_ctor_and_recovery() {
    let valid = "\
record Pair<T>(@Deprecated int x, int arr[], T @A ... rest) implements Runnable {
    Pair { if (x < 0) return; }
    public void run() {}
}";
    let res = parse_full(valid);
    assert_eq!(err_kinds(&res), [], "{:?}", res.errors);
    let root = res.cst();
    assert_counts(
        &root,
        &[
            (K::RECORD_DECL, 1),
            (K::TYPE_PARAM_LIST, 1),
            (K::RECORD_COMPONENT, 3),
            (K::DIMENSIONS, 1),
            (K::IMPLEMENTS_LIST, 1),
            (K::CONSTRUCTOR_DECL, 1),
            (K::METHOD_DECL, 1),
        ],
    );
    let compact = root
        .descendants()
        .find(|n| n.kind() == K::CONSTRUCTOR_DECL)
        .unwrap();
    assert!(compact.children().all(|c| c.kind() != K::PARAM_LIST));
    assert!(compact.children().any(|c| c.kind() == K::BLOCK));

    let no_lparen = parse_full("record R {}");
    assert_eq!(
        err_kinds(&no_lparen),
        [D::JExpectedLParen, D::JUnexpectedInRecordComponent]
    );
    assert_counts(&no_lparen.cst(), &[(K::RECORD_DECL, 1), (K::CLASS_BODY, 1)]);

    let dangling_ann = parse_full("record R(int x) { @A }");
    assert_eq!(err_kinds(&dangling_ann), [D::JUnexpectedInRecordBody]);
    assert_counts(&dangling_ann.cst(), &[(K::ERROR, 1), (K::ANNOTATION, 1)]);

    let bad_member = parse_full("record R(int x) { + int y() { return x; } }");
    assert_eq!(err_kinds(&bad_member), [D::JUnexpectedInRecordBody]);
    assert_eq!(count_kind(&bad_member.cst(), K::METHOD_DECL), 1);

    let bad_comp = parse_full("record R(int x +) {}");
    assert_eq!(err_kinds(&bad_comp), [D::JUnexpectedInRecordComponent]);
    assert_counts(&bad_comp.cst(), &[(K::RECORD_COMPONENT, 1), (K::ERROR, 1)]);
}

#[test]
fn class_body_fields_extra_dims_and_annotated_bracket_regression() {
    let valid = "\
class Fields {
    int a = 1, b[] = {2}, c @A [] @B [] = null;
    static final String s = \"hi\", t;
}";
    let res = parse_full(valid);
    assert_eq!(err_kinds(&res), [], "{:?}", res.errors);
    assert_counts(
        &res.cst(),
        &[(K::FIELD_DECL, 2), (K::DECLARATOR, 5), (K::DIMENSIONS, 2)],
    );

    // Regression: `int a @A [0];` must NOT emit an empty DIMENSIONS node holding only `@A`.
    let reg = parse_full("class C { int a @A [0]; }");
    let reg_root = reg.cst();
    assert_counts(
        &reg_root,
        &[(K::DIMENSIONS, 0), (K::FIELD_DECL, 1), (K::ANNOTATION, 1)],
    );
    let ann = reg_root
        .descendants()
        .find(|n| n.kind() == K::ANNOTATION)
        .unwrap();
    assert_eq!(ann.parent().map(|p| p.kind()), Some(K::ERROR));
    assert_eq!(
        err_kinds(&reg),
        [D::JUnexpectedInFieldDeclaration, D::JExpectedSemicolon]
    );

    // Regression: valid `@A []` followed by `@B [0]` keeps `@A []` in DIMENSIONS and `@B` outside.
    let mixed = parse_full("class C { int a @A []; int b @A [] @B [0]; }");
    let mixed_root = mixed.cst();
    let dims: Vec<_> = mixed_root
        .descendants()
        .filter(|n| n.kind() == K::DIMENSIONS)
        .collect();
    assert_eq!(dims.len(), 2, "{mixed_root:#?}");
    for dim in &dims {
        let has_brackets = dim.children_with_tokens().any(|e| e.kind() == K::L_BRACKET)
            && dim.children_with_tokens().any(|e| e.kind() == K::R_BRACKET);
        assert!(has_brackets, "DIMENSIONS missing brackets: {dim:#?}");
        assert_eq!(node_texts(dim, K::ANNOTATION), ["@A"]);
    }
    assert_eq!(
        err_kinds(&mixed),
        [D::JUnexpectedInFieldDeclaration, D::JExpectedSemicolon]
    );

    // Ordinary-type sibling regression: `int @A [0] x;` and `int @A [0]` must
    // not emit an empty DIMENSIONS node containing `@A`.
    let ord_field = parse_full("class C { int @A [0] x; }");
    let ord_field_root = ord_field.cst();
    assert_counts(
        &ord_field_root,
        &[(K::DIMENSIONS, 0), (K::ARRAY_TYPE, 0), (K::ANNOTATION, 1)],
    );
    let ord_ann = ord_field_root
        .descendants()
        .find(|n| n.kind() == K::ANNOTATION)
        .unwrap();
    assert_eq!(ord_ann.parent().map(|p| p.kind()), Some(K::ERROR));
    assert!(err_kinds(&ord_field).contains(&D::JUnexpectedInFieldDeclaration));

    let ord_ty = parse_java_type_raw("int @A [0]");
    assert_eq!(ord_ty.cst().text().to_string(), "int @A [0]");
    assert_counts(
        &ord_ty.cst(),
        &[
            (K::DIMENSIONS, 0),
            (K::ARRAY_TYPE, 0),
            (K::PRIMITIVE_TYPE, 1),
        ],
    );

    let ord_mixed = parse_java_type_raw("int @A [] @B [0]");
    let ord_mixed_root = ord_mixed.cst();
    assert_eq!(ord_mixed_root.text().to_string(), "int @A [] @B [0]");
    assert_counts(&ord_mixed_root, &[(K::ARRAY_TYPE, 1), (K::DIMENSIONS, 1)]);
    let ord_dim = ord_mixed_root
        .descendants()
        .find(|n| n.kind() == K::DIMENSIONS)
        .unwrap();
    assert!(
        ord_dim
            .children_with_tokens()
            .any(|e| e.kind() == K::L_BRACKET)
    );
    assert!(
        ord_dim
            .children_with_tokens()
            .any(|e| e.kind() == K::R_BRACKET)
    );
    assert_eq!(node_texts(&ord_dim, K::ANNOTATION), ["@A"]);

    // Linear-scaling read check for repeated annotated extra dimensions.
    let extra_dims_src = |n: usize| format!("class C {{ int a {}; }}", "@A [] ".repeat(n));
    let (res_16, reads_16) = measure_kind_reads(|| parse_full(&extra_dims_src(16)));
    let (res_64, reads_64) = measure_kind_reads(|| parse_full(&extra_dims_src(64)));
    assert_eq!(err_kinds(&res_16), []);
    assert_eq!(err_kinds(&res_64), []);
    assert_counts(&res_16.cst(), &[(K::DIMENSIONS, 1), (K::ANNOTATION, 16)]);
    assert_counts(&res_64.cst(), &[(K::DIMENSIONS, 1), (K::ANNOTATION, 64)]);
    assert!(reads_64 > reads_16);
    assert!(
        reads_64 <= reads_16 * 5,
        "repeated annotated extra dims scaled super-linearly: N=16 took {reads_16}, N=64 took {reads_64}"
    );

    let missing_ty = parse_full("class C { x = 1; }");
    assert_eq!(err_kinds(&missing_ty), [D::JMissingTypeInDeclaration]);
    assert_eq!(count_kind(&missing_ty.cst(), K::FIELD_DECL), 1);
}

#[test]
fn class_body_methods_generics_throws_illegal_body_and_missing_brace() {
    let valid = "\
abstract class Base {
    <T extends Comparable<T>> T[] compute(T x)[] throws Exception, RuntimeException { return null; }
    abstract void abs();
    native int nat();
}
interface Api {
    void contract();
    default int def() { return 1; }
    static void util() {}
    private void helper() {}
}";
    let res = parse_full(valid);
    assert_eq!(err_kinds(&res), [], "{:?}", res.errors);
    assert_counts(
        &res.cst(),
        &[
            (K::METHOD_DECL, 7),
            (K::TYPE_PARAM_LIST, 1),
            (K::THROWS_LIST, 1),
            (K::DIMENSIONS, 2),
        ],
    );

    let missing_body = parse_full("class C { void f(); }");
    assert_eq!(err_kinds(&missing_body), [D::JIllegalMethodBody]);
    assert_eq!(count_kind(&missing_body.cst(), K::METHOD_DECL), 1);

    let intf_missing =
        parse_full("interface I { default void a(); static void b(); private void c(); }");
    assert_eq!(err_kinds(&intf_missing), [D::JIllegalMethodBody; 3]);
    assert_eq!(count_kind(&intf_missing.cst(), K::METHOD_DECL), 3);

    // Missing `{` recovery via `opening_brace_missing`: keyword and speculative expression body.
    let kw_body = parse_full("class C { void f() return; } int after; }");
    assert_eq!(err_kinds(&kw_body), [D::JUnexpectedInMethodDeclaration]);
    assert_counts(
        &kw_body.cst(),
        &[
            (K::METHOD_DECL, 1),
            (K::BLOCK, 1),
            (K::RETURN_STMT, 1),
            (K::FIELD_DECL, 1),
        ],
    );

    let expr_body = parse_full("class C { void f() x = 1; } int after; }");
    assert_eq!(err_kinds(&expr_body), [D::JUnexpectedInMethodDeclaration]);
    assert_counts(
        &expr_body.cst(),
        &[(K::METHOD_DECL, 1), (K::BLOCK, 1), (K::FIELD_DECL, 1)],
    );

    // Balanced closing brace means no missing body brace; reports missing body instead.
    let no_body = parse_full("class C { void f() ) }");
    assert_eq!(
        err_kinds(&no_body),
        [D::JUnexpectedInMethodDeclaration, D::JIllegalMethodBody]
    );
    assert_counts(&no_body.cst(), &[(K::METHOD_DECL, 1), (K::BLOCK, 0)]);
}

#[test]
fn constructors_initializers_receivers_and_keyword_identifiers() {
    let valid = "\
class Outer {
    static { int a = 1; }
    { int b = 2; }
    <T> Outer(T x, String @A ... rest) {}
    void m(Outer this, int a[]) {}
    class Inner {
        Inner(Outer Outer.this, int x) {}
        void n(Outer.Inner this) {}
        class Deep { Deep(Outer.Inner Outer.Inner.this) {} }
    }
}";
    let res = parse_full(valid);
    assert_eq!(err_kinds(&res), [], "{:?}", res.errors);
    assert_counts(
        &res.cst(),
        &[
            (K::INITIALIZER_BLOCK, 2),
            (K::CONSTRUCTOR_DECL, 3),
            (K::METHOD_DECL, 2),
            (K::PARAM, 8),
            (K::DIMENSIONS, 1),
        ],
    );

    let bad_recv = parse_full("class C { void m(C a.b) {} }");
    assert_eq!(err_kinds(&bad_recv), [D::WrongReceiverName]);
    assert_eq!(count_kind(&bad_recv.cst(), K::PARAM), 1);

    let kw_fields = parse_full("class C { int assert; int enum; int this; }");
    assert_eq!(
        err_kinds(&kw_fields),
        [
            D::JAssertAsIdentifier,
            D::JEnumAsIdentifier,
            D::JThisAsIdentifier
        ]
    );
    assert_eq!(count_kind(&kw_fields.cst(), K::FIELD_DECL), 3);
    assert_eq!(
        node_texts(&kw_fields.cst(), K::NAME),
        ["C", "assert", "enum", "this"]
    );

    let kw_params = parse_full("class C { void f(int assert, int enum) {} }");
    assert_eq!(
        err_kinds(&kw_params),
        [D::JAssertAsIdentifier, D::JEnumAsIdentifier]
    );
    assert_eq!(count_kind(&kw_params.cst(), K::PARAM), 2);

    let bad_ctor_ann = parse_full("class C { <T> @A C() {} }");
    assert_eq!(
        err_kinds(&bad_ctor_ann),
        [D::JUnexpectedInMethodDeclaration]
    );
    assert_eq!(count_kind(&bad_ctor_ann.cst(), K::CONSTRUCTOR_DECL), 1);
}

#[test]
fn module_info_full_directives_and_entry_points() {
    let src = "\
@Deprecated open module com.example.app {
    requires java.base;
    requires static java.compiler;
    requires transitive java.logging;
    requires static transitive java.sql;
    requires transitive static java.xml;
    requires transitive;
    requires transitive.extra;
    exports com.example.api;
    exports com.example.internal to com.example.test, com.example.tools;
    opens com.example.model;
    opens com.example.secret to com.example.reflect;
    uses com.example.spi.Service;
    provides com.example.spi.Service with com.example.impl.One, com.example.impl.Two;
}";
    let by_path = parse_java_at_raw("src/main/java/module-info.java", src, ParseMode::Diet);
    assert_eq!(err_kinds(&by_path), [], "{:?}", by_path.errors);
    assert_eq!(by_path.cst().text().to_string(), src);

    let typed = parse_java_module_as::<SourceFile>(src);
    assert!(typed.ok(), "{:?}", typed.errors());
    let typed_root = typed.tree().syntax().clone();
    assert_eq!(typed_root.text().to_string(), src);

    for root in [by_path.cst(), typed_root] {
        assert_counts(
            &root,
            &[
                (K::MODULE_DECL, 1),
                (K::MODULE_BODY, 1),
                (K::MODULE_DIRECTIVE, 13),
                (K::ANNOTATION, 1),
            ],
        );
    }

    let dup_mods =
        parse_module("module m { requires static static a; requires transitive transitive b; }");
    assert_eq!(
        err_kinds(&dup_mods),
        [D::JDuplicateModifier, D::JDuplicateModifier]
    );
    assert_eq!(count_kind(&dup_mods.cst(), K::MODULE_DIRECTIVE), 2);

    let semi_before = parse_module("; module m {}");
    assert_eq!(err_kinds(&semi_before), [D::JExtraneousSemicolon]);
    assert_eq!(count_kind(&semi_before.cst(), K::MODULE_DECL), 1);

    // Non-module fallback in `module-info.java` parses in Full mode even when Diet is requested.
    let fallback = parse_java_at_raw(
        "module-info.java",
        "class Fallback { void f() { int x = 1; } }",
        ParseMode::Diet,
    );
    assert_eq!(err_kinds(&fallback), []);
    assert_counts(
        &fallback.cst(),
        &[(K::CLASS_DECL, 1), (K::BLOCK, 1), (K::BLOCK_STUB, 0)],
    );

    // Misplaced module declaration in an ordinary compilation unit builds the same MODULE_DECL tree.
    let misplaced = parse_full("module m { requires a; }");
    assert_eq!(err_kinds(&misplaced), []);
    assert_counts(
        &misplaced.cst(),
        &[(K::MODULE_DECL, 1), (K::MODULE_DIRECTIVE, 1)],
    );
}

#[test]
fn module_info_missing_module_keyword_after_open_recovery() {
    type Case<'a> = (&'a str, D, &'a [(K, usize)], &'a [&'a str]);
    let cases: &[Case<'_>] = &[
        (
            "open m { requires a; }",
            D::JUnexpectedInDeclaration,
            &[
                (K::MODULE_DECL, 1),
                (K::MODULE_BODY, 1),
                (K::MODULE_DIRECTIVE, 1),
            ],
            &["m", "a"],
        ),
        (
            "open { requires a; }",
            D::JUnexpectedInDeclaration,
            &[
                (K::MODULE_DECL, 1),
                (K::MODULE_BODY, 1),
                (K::MODULE_DIRECTIVE, 1),
            ],
            &["a"],
        ),
        (
            "open;",
            D::JUnexpectedInDeclaration,
            &[(K::MODULE_DECL, 1), (K::MODULE_BODY, 0), (K::ERROR, 1)],
            &[],
        ),
        (
            "open",
            D::JPrematureEOF,
            &[(K::MODULE_DECL, 1), (K::MODULE_BODY, 0)],
            &[],
        ),
        (
            "open modul com.example { requires a; }",
            D::JUnexpectedInDeclaration,
            &[
                (K::MODULE_DECL, 1),
                (K::MODULE_BODY, 1),
                (K::MODULE_DIRECTIVE, 1),
                (K::ERROR, 1),
            ],
            &["com", "example", "a"],
        ),
        (
            "open com.example;",
            D::JUnexpectedInDeclaration,
            &[(K::MODULE_DECL, 1), (K::MODULE_BODY, 0)],
            &["com", "example"],
        ),
    ];
    for &(src, diag, counts, names) in cases {
        let res = parse_module(src);
        assert_eq!(err_kinds(&res), [diag], "{src}");
        let root = res.cst();
        assert_counts(&root, counts);
        assert_eq!(node_texts(&root, K::NAME_REF), names, "{src}");
    }
}

#[test]
fn module_info_directive_errors_trailing_tokens_and_trailing_dot_regression() {
    // Regression: `module m { requires a.; }` emits JExpectedMemberName WITHOUT JExpectedSemicolon.
    for src in [
        "module m { requires a.; }",
        "module m { exports a.; }",
        "module m { opens a.; }",
        "module m { uses a.; }",
    ] {
        let res = parse_module(src);
        assert_eq!(err_kinds(&res), [D::JExpectedMemberName], "{src}");
        assert_eq!(count_kind(&res.cst(), K::MODULE_DIRECTIVE), 1, "{src}");
    }

    // Target-list comma preservation: trailing dot before `,` emits only
    // JExpectedMemberName and preserves the following target as NAME_REF.
    for (src, expected_names) in [
        ("module m { exports a to b., c; }", &["a", "b", "c"][..]),
        ("module m { provides S with A., B; }", &["S", "A", "B"][..]),
    ] {
        let res = parse_module(src);
        assert_eq!(err_kinds(&res), [D::JExpectedMemberName], "{src}");
        let root = res.cst();
        assert_eq!(count_kind(&root, K::MODULE_DIRECTIVE), 1, "{src}");
        let directive = root
            .descendants()
            .find(|n| n.kind() == K::MODULE_DIRECTIVE)
            .unwrap();
        assert_eq!(node_texts(&directive, K::NAME_REF), expected_names, "{src}");
    }

    type Case<'a> = (&'a str, D, &'a [(K, usize)]);
    let cases: &[Case<'_>] = &[
        (
            "module m { bogus foo; requires a; }",
            D::JExpectedModuleDirective,
            &[(K::MODULE_BODY, 1), (K::ERROR, 1)],
        ),
        ("module m { 123 }", D::JUnexpectedInModule, &[(K::ERROR, 1)]),
        (
            "module m {} trailing tokens",
            D::JUnexpectedInModule,
            &[(K::MODULE_DECL, 1), (K::ERROR, 1)],
        ),
        (
            "module m { requires ; }",
            D::JExpectedIdent,
            &[(K::MODULE_DIRECTIVE, 1)],
        ),
        (
            "module m { provides a.Svc; }",
            D::JExpectedIdent,
            &[(K::MODULE_DIRECTIVE, 1)],
        ),
        (
            "module m { uses a b; }",
            D::JExpectedDot,
            &[(K::MODULE_DIRECTIVE, 1)],
        ),
    ];
    for &(src, diag, counts) in cases {
        let res = parse_module(src);
        assert_eq!(err_kinds(&res), [diag], "{src}");
        assert_counts(&res.cst(), counts);
    }
}

#[test]
fn recovery_resync_across_type_decls_body_open_members_and_statements() {
    type Case<'a> = (&'a str, D, &'a [(K, usize)]);
    let cases: &[Case<'_>] = &[
        // ResyncStops::TYPE_DECLARATIONS skips junk up to `class`.
        (
            "int garbage 123 class Ok {}",
            D::JUnexpectedInDeclaration,
            &[(K::CLASS_DECL, 1)],
        ),
        // ResyncStops::BODY_OPEN skips non-member tokens (including identifiers) until `{`.
        (
            "class Broken junk { int ok; }",
            D::JExpectedLBrace,
            &[(K::CLASS_DECL, 1), (K::FIELD_DECL, 1)],
        ),
        // ResyncStops::MEMBERS skips junk inside class body until next member starter.
        (
            "class C { int x = 1 2 3 void kept() {} }",
            D::JExpectedSemicolon,
            &[(K::FIELD_DECL, 1), (K::METHOD_DECL, 1)],
        ),
        // ResyncStops::STATEMENTS skips junk until next statement keyword or past `;`.
        (
            "class C { void f() { int x = 1 2 3 return; } }",
            D::JExpectedSemicolon,
            &[(K::LOCAL_VAR_DECL, 1), (K::RETURN_STMT, 1), (K::ERROR, 1)],
        ),
        (
            "class C { void f() { int x = 1 2; return; } }",
            D::JExpectedSemicolon,
            &[(K::LOCAL_VAR_DECL, 1), (K::RETURN_STMT, 1), (K::ERROR, 1)],
        ),
    ];
    for &(src, diag, counts) in cases {
        let res = parse_full(src);
        assert_eq!(err_kinds(&res), [diag], "{src}");
        assert_counts(&res.cst(), counts);
    }
}

#[test]
fn member_body_end_stray_modifiers_static_class_and_balanced_parens() {
    let stray_access = "\
class C {
    void a() { int x = 1;
    public void b() { int y = 2;
    private void c() { int z = 3;
    protected void d() {}
}";
    let (full, diet) = assert_diet_full_parity(stray_access, 4);
    assert_eq!(err_kinds(&full), [D::JExpectedRBrace; 3]);
    assert_eq!(err_kinds(&diet), [D::JExpectedRBrace; 3]);
    assert_eq!(count_kind(&full.cst(), K::METHOD_DECL), 4);

    let static_cls = "\
class C {
    void a() { int x = 1;
    static class Nested { void m() {} }
}";
    let (full, diet) = assert_diet_full_parity(static_cls, 2);
    assert_eq!(err_kinds(&full), [D::JUnexpectedInStatement]);
    assert_eq!(err_kinds(&diet), [D::JUnexpectedInStatement]);
    assert_counts(&full.cst(), &[(K::CLASS_DECL, 2), (K::METHOD_DECL, 2)]);

    let unclosed_array = "class C { void broken() { int[] arr = { 1, public void next() {} }";
    let (full, diet) = assert_diet_full_parity(unclosed_array, 2);
    assert_eq!(err_kinds(&full), [D::JExpectedRBrace]);
    assert_eq!(err_kinds(&diet), [D::JExpectedRBrace]);
    assert_eq!(count_kind(&full.cst(), K::METHOD_DECL), 2);

    // A matching `)` cancels a pending access-modifier cut so the body closes at its own `}`.
    let balanced_paren = "class C { void f() { foo(public); } void g() {} }";
    let (full, diet) = assert_diet_full_parity(balanced_paren, 2);
    assert_eq!(err_kinds(&diet), []);
    assert_eq!(count_kind(&full.cst(), K::METHOD_DECL), 2);
}

#[test]
fn diet_vs_full_parity_across_all_declaration_forms() {
    let src = "\
package com.example.parity;
import java.util.List;
import static java.lang.Math.PI;
import module java.base;
public sealed abstract class Base<T> permits Impl {
    static { int a = 1; }
    { int b = 2; }
    int field = 3;
    Base(int x) { field = x; }
    abstract void abs();
    native int nat();
    void concrete() { if (field > 0) { field--; } }
    static class Nested { void inner() { int k = 0; } }
}
final class Impl extends Base<String> {
    Impl() { super(0); }
    @Override void abs() {}
}
interface Service {
    void call();
    default int ping() { return 1; }
    static void init() {}
    private void secret() {}
}
enum Mode {
    FAST { @Override int factor() { return 2; } };
    Mode() {}
    int factor() { return 1; }
}
record Box(int v) {
    Box { if (v < 0) throw new IllegalArgumentException(); }
    int doubled() { return v * 2; }
}
@interface Tag { String value() default \"ok\"; }";
    // 15 member bodies across initializers, ctors, methods, enum constant body, and compact ctor.
    let (full, diet) = assert_diet_full_parity(src, 15);
    assert_eq!(err_kinds(&full), [], "{:?}", full.errors);
    assert_eq!(err_kinds(&diet), [], "{:?}", diet.errors);

    let compact = "\
int x = 1;
void helper() { if (x > 0) { x = 2; } }
void main() { helper(); }
class Local { void run() {} }";
    let (full_c, diet_c) = assert_diet_full_parity(compact, 3);
    assert_eq!(err_kinds(&full_c), [], "{:?}", full_c.errors);
    assert_eq!(err_kinds(&diet_c), [], "{:?}", diet_c.errors);
}
