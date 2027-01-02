// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for Java expressions, statements, patterns, annotations,
//! and stack-safe anonymous-class nesting in `vlie-parser-java`.

use std::collections::BTreeSet;

use vlie_ast_java::SourceFile;
use vlie_diagnostics::DiagnosticKind;
use vlie_parser_java::{parse_java_expr_as, parse_java_raw};
use vlie_runtime::depth;
use vlie_syntax::parser::{AstNode, ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

const DEFAULT_THREAD_STACK: usize = 2 * 1024 * 1024;

fn parse_clean(source: &str) -> SyntaxNode {
    let parse = parse_java_raw(source, ParseMode::Full);
    let root = parse.cst();
    assert_eq!(root.text().to_string(), source, "tree must stay lossless");
    assert!(
        parse.errors.is_empty(),
        "expected no errors for:\n{source}\ngot: {:?}",
        parse.errors
    );
    root
}

fn parse_err(source: &str) -> (SyntaxNode, Vec<DiagnosticKind>) {
    let parse = parse_java_raw(source, ParseMode::Full);
    let root = parse.cst();
    assert_eq!(root.text().to_string(), source, "tree must stay lossless");
    (root, parse.errors.iter().map(|d| d.kind).collect())
}

fn parse_stmt_clean(body: &str) -> SyntaxNode {
    parse_clean(&format!("class C {{ void f() {{ {body} }} }}"))
}

fn parse_stmt_err(body: &str) -> (SyntaxNode, Vec<DiagnosticKind>) {
    parse_err(&format!("class C {{ void f() {{ {body} }} }}"))
}

fn assert_stmt_errs(cases: &[(&str, DiagnosticKind)]) {
    for &(snippet, expected) in cases {
        assert_eq!(parse_stmt_err(snippet).1, vec![expected], "case: {snippet}");
    }
}

fn count_kind(root: &SyntaxNode, kind: SyntaxKind) -> usize {
    root.descendants().filter(|n| n.kind() == kind).count()
}

fn kinds_present(root: &SyntaxNode) -> BTreeSet<SyntaxKind> {
    root.descendants().map(|n| n.kind()).collect()
}

fn find_all(root: &SyntaxNode, kind: SyntaxKind) -> Vec<SyntaxNode> {
    root.descendants().filter(|n| n.kind() == kind).collect()
}

fn has_decl_named(root: &SyntaxNode, decl_kind: SyntaxKind, expected: &str) -> bool {
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        if node.kind() == decl_kind
            && node
                .children()
                .any(|c| c.kind() == SyntaxKind::NAME && c.text().to_string().trim() == expected)
        {
            return true;
        }
        stack.extend(node.children());
    }
    false
}

#[test]
fn primary_literals_this_super_and_class_literals() {
    let literals = r#"
        class C {
            int i = 42; long l = 42L; float f = 1.5f; double d = 1.5;
            char c = 'a'; String s = "hi";
            String tb = """
                hello
                """;
            boolean t = true; boolean b = false; Object n = null;
        }
    "#;
    assert_eq!(
        count_kind(&parse_clean(literals), SyntaxKind::LITERAL_EXPR),
        10
    );

    let qualified = parse_clean(
        "class C {
            C() { <T>this(); }
            C(int a) { <T>super(a); }
            C(Outer outer, int a) { outer.<T>super(a); }
            void m() {
                Object a = this; Object b = A.this; Object c = super.x; A.super.m();
                Class<?> c1 = String.class; Class<?> c2 = int.class; Class<?> c3 = void.class;
                Class<?> c4 = int[].class; Class<?> c5 = String[][].class;
            }
        }",
    );
    assert_eq!(count_kind(&qualified, SyntaxKind::THIS_EXPR), 2);
    assert_eq!(count_kind(&qualified, SyntaxKind::SUPER_EXPR), 2);
    assert_eq!(count_kind(&qualified, SyntaxKind::CLASS_LITERAL_EXPR), 5);
    assert!(count_kind(&qualified, SyntaxKind::CALL_EXPR) >= 4);
    assert!(count_kind(&qualified, SyntaxKind::TYPE_ARG_LIST) >= 3);

    assert_eq!(
        parse_stmt_err("super;").1,
        vec![DiagnosticKind::JExpectedDot]
    );

    let expr_parse = parse_java_expr_as::<SourceFile>("String[][].class");
    assert!(expr_parse.errors().is_empty());
    let expr_root = expr_parse.tree().syntax().clone();
    assert_eq!(expr_root.text().to_string(), "String[][].class");
    assert_eq!(count_kind(&expr_root, SyntaxKind::CLASS_LITERAL_EXPR), 1);
}

#[test]
fn postfix_calls_array_access_and_method_refs() {
    let root = parse_stmt_clean(
        "int a = obj.field;
         obj.<T, U>m(a, b);
         int v = arr[i][j];
         a++; a--;
         Runnable r1 = A::m;
         Supplier<?> r2 = A::<T>new;
         IntFunction<int[]> r3 = int[]::new;
         IntFunction<String[][]> r4 = String[][]::new;
         Function<List<String>, Integer> r5 = List<String>::size;
         Supplier<String> r6 = super::toString;
         Function<Object, String> r7 = @Ann String::valueOf;",
    );
    assert!(count_kind(&root, SyntaxKind::FIELD_ACCESS_EXPR) >= 1);
    assert_eq!(count_kind(&root, SyntaxKind::CALL_EXPR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::ARRAY_ACCESS_EXPR), 2);
    assert_eq!(count_kind(&root, SyntaxKind::POSTFIX_EXPR), 2);
    assert_eq!(count_kind(&root, SyntaxKind::METHOD_REF_EXPR), 7);

    let (bad_ref_root, bad_ref_errs) = parse_stmt_err("Object r = a::;");
    assert_eq!(
        bad_ref_errs,
        vec![DiagnosticKind::JUnexpectedAfterMethodRef]
    );
    assert_eq!(count_kind(&bad_ref_root, SyntaxKind::METHOD_REF_EXPR), 1);
    assert_eq!(
        parse_stmt_err("Object x = obj.<T>field;").1,
        vec![DiagnosticKind::JExpectedLParen]
    );
    assert_eq!(
        parse_stmt_err("Object x = g().this;").1,
        vec![DiagnosticKind::JThisAsIdentifier]
    );
}

#[test]
fn new_expressions_and_qualified_anonymous_classes() {
    let root = parse_clean(
        "class C {
            Object a = new Foo(1, 2);
            Object b = new <T>Foo<String>(1);
            Object c = new Foo() { void m() {} };
            Object d = new Foo { void m() {} };
            int[][] e = new int[3][4];
            int[] f = new int[] { 1, 2, 3 };
            String[][] g = new String @A [2] @B [];
            Object h = outer.new Inner(1) { void f() {} };
            Object i = outer.new <T>Inner(1);
            Object j = outer.new Inner { void f() {} };
            Object k = outer.new Inner { void f() {} }.bar();
        }",
    );
    assert_eq!(count_kind(&root, SyntaxKind::NEW_EXPR), 8);
    assert_eq!(count_kind(&root, SyntaxKind::NEW_ARRAY_EXPR), 3);
    assert_eq!(count_kind(&root, SyntaxKind::ARRAY_INIT_EXPR), 1);

    // Regression: qualified `outer.new Inner { void f() {} }` without parens
    // builds a NEW_EXPR containing CLASS_BODY with its method declaration.
    let reg = parse_clean("class C { Object x = outer.new Inner { void f() {} }; }");
    let new_exprs = find_all(&reg, SyntaxKind::NEW_EXPR);
    assert_eq!(new_exprs.len(), 1);
    assert_eq!(count_kind(&new_exprs[0], SyntaxKind::CLASS_BODY), 1);
    assert!(has_decl_named(&new_exprs[0], SyntaxKind::METHOD_DECL, "f"));
}

#[test]
fn deeply_nested_qualified_anonymous_class_without_native_recursion() {
    let within_levels = (depth::MAX_DEPTH as usize - 6) / 2;
    let past_levels = depth::MAX_DEPTH as usize;
    let within_source = format!(
        "class C {{ Object x = {}null{}; }}",
        "outer.new Inner { Object y = ".repeat(within_levels),
        "; }".repeat(within_levels),
    );
    let past_source = format!(
        "class C {{ Object x = {}null{}; }} class After {{ int after = 1; }}",
        "outer.new Inner { Object y = ".repeat(past_levels),
        "; }".repeat(past_levels),
    );

    std::thread::Builder::new()
        .stack_size(DEFAULT_THREAD_STACK)
        .spawn(move || {
            let within_root = parse_clean(&within_source);
            assert!(has_decl_named(&within_root, SyntaxKind::CLASS_DECL, "C"));

            let (past_root, past_errs) = parse_err(&past_source);
            assert!(
                past_errs.contains(&DiagnosticKind::JInternalLimit),
                "expected JInternalLimit, got {past_errs:?}"
            );
            assert!(
                has_decl_named(&past_root, SyntaxKind::CLASS_DECL, "After"),
                "recovery must preserve following `class After`"
            );
        })
        .expect("spawn default-stack thread")
        .join()
        .expect("qualified anonymous class nesting must not overflow 2 MiB stack");
}

#[test]
fn prefix_cast_lambda_binary_and_assignment_expressions() {
    let root = parse_stmt_clean(
        "int p = +a - -b + ~c; boolean q = !flag; ++a; --b;
         int c1 = (int) x; Object c2 = (String) o; Object c3 = (A & B & C) o;
         Function<Integer, Integer> l1 = x -> x + 1;
         IntSupplier l2 = () -> 1;
         IntBinaryOperator l3 = (x, y) -> x + y;
         Object l4 = (final @Ann int x, String... rest) -> { return x; };
         boolean cmp = (a + b * c - d / e % f) < (a << 1 | b >> 2 & c ^ d >>> 3)
             && a >= b || c == d && e != f;
         a = 1; a += 1; a -= 1; a *= 1; a /= 1; a %= 1;
         a &= 1; a |= 1; a ^= 1; a <<= 1; a >>= 1; a >>>= 1;",
    );
    assert_eq!(count_kind(&root, SyntaxKind::UNARY_EXPR), 6);
    assert_eq!(count_kind(&root, SyntaxKind::CAST_EXPR), 3);
    assert_eq!(count_kind(&root, SyntaxKind::LAMBDA_EXPR), 4);
    assert_eq!(count_kind(&root, SyntaxKind::ASSIGN_EXPR), 12);
    assert!(count_kind(&root, SyntaxKind::BINARY_EXPR) >= 15);

    assert_eq!(
        parse_stmt_err("Object x = (String @A) o;").1,
        vec![DiagnosticKind::JUnexpectedInCastExpression]
    );
    assert_eq!(
        parse_stmt_err("Object x = (A & @B) o;").1,
        vec![DiagnosticKind::JUnexpectedInIntersectionType],
    );
    let bad_lambda = parse_stmt_err("Object x = (a, 1) -> a;").1;
    assert!(
        bad_lambda.contains(&DiagnosticKind::JExpectedLambdaParam),
        "expected JExpectedLambdaParam, got {bad_lambda:?}"
    );
}

#[test]
fn ternary_array_init_stray_ops_and_annotated_operand_recovery() {
    let root = parse_stmt_clean(
        "int t1 = a ? b : c;
         int t2 = a ? b : c ? d : e;
         Object t3 = a ? @Ann Foo::bar : c;
         int[] a1 = {}; int[] a2 = {,}; int[][] a3 = {{1, 2}, {3,}, {}};",
    );
    assert_eq!(count_kind(&root, SyntaxKind::TERNARY_EXPR), 4);
    assert_eq!(count_kind(&root, SyntaxKind::ARRAY_INIT_EXPR), 6);

    for bad_ternary in ["int x = a ? @Ann : c;", "int x = a ? b : @Ann;"] {
        let (t_root, t_errs) = parse_stmt_err(bad_ternary);
        assert_eq!(
            t_errs,
            vec![DiagnosticKind::JUnexpectedInTernaryExpression],
            "case: {bad_ternary}"
        );
        assert_eq!(count_kind(&t_root, SyntaxKind::TERNARY_EXPR), 1);
    }

    assert_stmt_errs(&[
        ("int[] a = { 1 2 3 };", DiagnosticKind::JExpectedComma),
        ("int x = * 5;", DiagnosticKind::JUnexpectedInExpression),
        ("= 5;", DiagnosticKind::JExpectedType),
        ("* 5;", DiagnosticKind::JUnexpectedInStatement),
        ("int a = @Ann 5;", DiagnosticKind::JExpectedExpr),
        ("int b = @Ann ;", DiagnosticKind::JExpectedExpr),
        (
            "int c = (@Ann 1);",
            DiagnosticKind::JUnexpectedInPrimaryExpression,
        ),
        ("g(@Ann);", DiagnosticKind::JUnexpectedInPrimaryExpression),
    ]);
}

#[test]
fn switch_expressions_and_yield_statements() {
    let root = parse_stmt_clean(
        "int r1 = switch (x) {
             case 1, 2 -> 10;
             case 3 -> { yield 30; }
             case 4 -> throw new RuntimeException();
             case String s when ok -> s.length();
             case null, default -> 0;
         };
         int r2 = switch (x) {
             case 1: case 2: yield (a + b);
             case 3: yield ++n;
             default: yield 0;
         };
         Object r3 = switch (x) { default -> { yield (v) -> v; } };
         yield(); yield(1, 2); yield++;",
    );
    assert_eq!(count_kind(&root, SyntaxKind::SWITCH_EXPR), 3);
    assert_eq!(count_kind(&root, SyntaxKind::SWITCH_RULE), 6);
    assert_eq!(count_kind(&root, SyntaxKind::SWITCH_CASE), 4);
    assert_eq!(count_kind(&root, SyntaxKind::YIELD_STMT), 5);
    assert_eq!(count_kind(&root, SyntaxKind::CALL_EXPR), 3);
    assert_eq!(count_kind(&root, SyntaxKind::POSTFIX_EXPR), 1);

    let (missing_val_root, missing_val_errs) = parse_stmt_err("yield;");
    assert_eq!(missing_val_errs, vec![DiagnosticKind::JYieldMissingValue]);
    assert_eq!(count_kind(&missing_val_root, SyntaxKind::YIELD_STMT), 1);

    assert_stmt_errs(&[
        (
            "int r = switch (x) { case 1 2; };",
            DiagnosticKind::JExpectedArrow,
        ),
        (
            "int r = switch (x) { case 1 -> @Ann; default -> 0; };",
            DiagnosticKind::JUnexpectedInSwitchExpression,
        ),
        (
            "int r = switch (x) { ; case 1 -> 1; };",
            DiagnosticKind::JUnexpectedInSwitchExpression,
        ),
    ]);
}

#[test]
fn switch_statements_and_body_recovery() {
    let root = parse_stmt_clean(
        "switch (x) {
             case 1, 2 -> run();
             case 3 -> { run(); }
             case 4 -> throw new IllegalStateException();
             case Integer i when ok -> run();
             case null, default -> run();
         }
         switch (y) {
             case 1: case 2: run(); break;
             default: break;
         }",
    );
    assert_eq!(count_kind(&root, SyntaxKind::SWITCH_STMT), 2);
    assert_eq!(count_kind(&root, SyntaxKind::SWITCH_RULE), 5);
    assert_eq!(count_kind(&root, SyntaxKind::SWITCH_CASE), 3);

    assert_stmt_errs(&[
        (
            "switch (x) { case 1 -> if (c) run(); }",
            DiagnosticKind::JUnexpectedInSwitchBody,
        ),
        (
            "switch (x) { case 1 -> return; }",
            DiagnosticKind::JUnexpectedInSwitchBody,
        ),
        (
            "switch (x) { case 1 -> int y = 1; }",
            DiagnosticKind::JUnexpectedInSwitchBody,
        ),
        (
            "switch (x) { case 1 -> }",
            DiagnosticKind::JUnexpectedInSwitchBody,
        ),
        (
            "switch (x) { case 1 break; }",
            DiagnosticKind::JExpectedArrow,
        ),
        ("switch (x) { default }", DiagnosticKind::JExpectedArrow),
        (
            "switch (x) { case 1 @Bad -> run(); }",
            DiagnosticKind::JUnexpectedAfterCaseLabel,
        ),
    ]);

    // resync_in_switch_body skips trailing fault tokens until the next `case` silently.
    let (resync_root, resync_errs) =
        parse_stmt_err("switch (x) { case 1 -> ) garbage tokens case 2: break; default: break; }");
    assert_eq!(resync_errs, vec![DiagnosticKind::JExpectedExpr]);
    assert_eq!(count_kind(&resync_root, SyntaxKind::SWITCH_RULE), 1);
    assert_eq!(count_kind(&resync_root, SyntaxKind::SWITCH_CASE), 2);
}

#[test]
fn control_flow_and_for_loop_statements() {
    let root = parse_stmt_clean(
        "{ ; {} }
         if (a) run(); else if (b) { run(); } else run();
         while (a) run();
         do { run(); } while (a);
         for (int i = 0, j = 10; i < j; i++, j--) {}
         for (a = 1, b = 2; ; ) {}
         for (;;) {}
         for (final @Ann String s : items) {}
         for (int row @Ann [] : matrix) {}
         for (int grid[][] : cube) {}
         synchronized (lock) { run(); }
         outer: while (flag) {
             if (a) continue outer; if (b) continue;
             if (c) break outer; break;
         }
         assert ok; assert ok : \"failed\";
         if (early) return;
         if (bad) throw new RuntimeException();
         return 1;",
    );
    let present = kinds_present(&root);
    for expected in [
        SyntaxKind::BLOCK,
        SyntaxKind::EMPTY_STMT,
        SyntaxKind::IF_STMT,
        SyntaxKind::WHILE_STMT,
        SyntaxKind::DO_WHILE_STMT,
        SyntaxKind::FOR_STMT,
        SyntaxKind::FOR_EACH_STMT,
        SyntaxKind::SYNCHRONIZED_STMT,
        SyntaxKind::LABELED_STMT,
        SyntaxKind::BREAK_STMT,
        SyntaxKind::CONTINUE_STMT,
        SyntaxKind::ASSERT_STMT,
        SyntaxKind::RETURN_STMT,
        SyntaxKind::THROW_STMT,
    ] {
        assert!(present.contains(&expected), "missing {expected:?}");
    }
    assert_eq!(count_kind(&root, SyntaxKind::FOR_STMT), 3);
    assert_eq!(count_kind(&root, SyntaxKind::FOR_EACH_STMT), 3);

    let missing_in = parse_stmt_err("for (String s list) {}").1;
    assert!(
        missing_in.contains(&DiagnosticKind::JExpectedIn),
        "expected JExpectedIn, got {missing_in:?}"
    );

    let (bad_foreach_root, bad_foreach_errs) = parse_stmt_err("for (x : items) {}");
    assert_eq!(bad_foreach_errs, vec![DiagnosticKind::BadForEachVariable]);
    assert_eq!(count_kind(&bad_foreach_root, SyntaxKind::FOR_EACH_STMT), 1);

    assert_stmt_errs(&[
        (
            "for (int i = 0; : list) {}",
            DiagnosticKind::JUnexpectedColonInForEach,
        ),
        (
            "for (int i = 0; i < 10; : ) {}",
            DiagnosticKind::JUnexpectedColonInForEach,
        ),
        (
            "assert @Ann ok;",
            DiagnosticKind::JUnexpectedInAssertStatement,
        ),
        ("assert @ 1;", DiagnosticKind::JExpectedAnnotationName),
        (
            "return @Ann 1;",
            DiagnosticKind::JUnexpectedInReturnStatement,
        ),
        ("throw @Ann e;", DiagnosticKind::JUnexpectedInThrowStatement),
    ]);
}

#[test]
fn try_catch_finally_and_resources() {
    let root = parse_stmt_clean(
        "try { run(); }
         catch (final @Ann IOException | SQLException e) { run(); }
         catch (Exception e) {}
         finally { cleanup(); }
         try (var a = open(); final AutoCloseable b = open(); existing;) { run(); }",
    );
    assert_eq!(count_kind(&root, SyntaxKind::TRY_STMT), 2);
    assert_eq!(count_kind(&root, SyntaxKind::CATCH_CLAUSE), 2);
    assert_eq!(count_kind(&root, SyntaxKind::FINALLY_CLAUSE), 1);
    assert_eq!(count_kind(&root, SyntaxKind::RESOURCE_LIST), 1);
    assert_eq!(count_kind(&root, SyntaxKind::LOCAL_VAR_DECL), 2);

    assert_eq!(
        parse_stmt_err("try (AutoCloseable a) {}").1,
        vec![DiagnosticKind::JExpectedEq]
    );
    assert_eq!(
        parse_stmt_err("try ; {}").1,
        vec![DiagnosticKind::JUnexpectedInTryBlock]
    );
}

#[test]
fn local_declarations_not_a_statement_and_orphaned_clauses() {
    let root = parse_stmt_clean(
        "int a = 1, b[] = {2}, c; final var v = 42;
         class LocalC {} final class FinalLocal {}
         interface LocalI {} enum LocalE { A }
         record LocalR(int x) {} @interface LocalA {}
         a = 2; run(); new Object(); ++a; a--;",
    );
    assert_eq!(count_kind(&root, SyntaxKind::LOCAL_VAR_DECL), 2);
    assert_eq!(count_kind(&root, SyntaxKind::DECLARATOR), 4);
    assert_eq!(count_kind(&root, SyntaxKind::CLASS_DECL), 3);
    assert_eq!(count_kind(&root, SyntaxKind::INTERFACE_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::ENUM_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::RECORD_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::ANNOTATION_DECL), 1);

    let (static_root, static_errs) = parse_stmt_err("if (c) static class Bad {}");
    assert_eq!(static_errs, vec![DiagnosticKind::JUnexpectedInStatement]);
    assert!(has_decl_named(&static_root, SyntaxKind::CLASS_DECL, "Bad"));

    assert_stmt_errs(&[
        ("void x = 1;", DiagnosticKind::JUnexpectedInExpression),
        ("final x = 1;", DiagnosticKind::JMissingTypeInDeclaration),
        ("1 + 2;", DiagnosticKind::JNotAStatement),
        ("x;", DiagnosticKind::JNotAStatement),
        ("int;", DiagnosticKind::JNotAStatement),
        ("String[];", DiagnosticKind::JNotAStatement),
        ("else run();", DiagnosticKind::JElseWithoutIf),
        ("catch (Exception e) {}", DiagnosticKind::JCatchWithoutTry),
        ("finally {}", DiagnosticKind::JFinallyWithoutTry),
        ("case 1: break;", DiagnosticKind::JOrphanedCaseOrDefault),
        ("default: break;", DiagnosticKind::JOrphanedCaseOrDefault),
    ]);
}

#[test]
fn patterns_instanceof_and_record_patterns() {
    let root = parse_stmt_clean(
        "boolean b1 = o instanceof String s;
         boolean b2 = o instanceof int i;
         boolean b3 = o instanceof String;
         boolean b4 = o instanceof @A String;
         boolean b5 = o instanceof final @A String s;
         boolean b6 = o instanceof _;
         boolean b7 = o instanceof R();
         boolean b8 = o instanceof R(int a, S(var b, _));
         boolean b9 = o instanceof Box<String>(String s);
         boolean b10 = o instanceof R(final @A _);
         int r = switch (o) { case _ -> 1; };",
    );
    assert_eq!(count_kind(&root, SyntaxKind::INSTANCEOF_EXPR), 10);
    assert_eq!(count_kind(&root, SyntaxKind::RECORD_PATTERN), 5);
    assert_eq!(count_kind(&root, SyntaxKind::UNNAMED_PATTERN), 4);

    // Annotated bare type keeps @A inside CLASS_TYPE with no MODIFIER_LIST,
    // while an annotated pattern variable places @A inside MODIFIER_LIST.
    let bare_ann = parse_stmt_clean("boolean b = o instanceof @A String;");
    let bare_pat = &find_all(&bare_ann, SyntaxKind::TYPE_PATTERN)[0];
    assert_eq!(count_kind(bare_pat, SyntaxKind::MODIFIER_LIST), 0);
    assert_eq!(count_kind(bare_pat, SyntaxKind::ANNOTATION), 1);

    let var_ann = parse_stmt_clean("boolean b = o instanceof @A String s;");
    let var_pat = &find_all(&var_ann, SyntaxKind::TYPE_PATTERN)[0];
    assert_eq!(count_kind(var_pat, SyntaxKind::MODIFIER_LIST), 1);
    assert_eq!(count_kind(var_pat, SyntaxKind::ANNOTATION), 1);

    assert_stmt_errs(&[
        (
            "boolean b = o instanceof (String s);",
            DiagnosticKind::JExpectedType,
        ),
        (
            "boolean b = o instanceof String s[];",
            DiagnosticKind::JUnexpectedInExpression,
        ),
        (
            "boolean b = o instanceof R(String);",
            DiagnosticKind::JExpectedIdent,
        ),
    ]);
}

#[test]
fn underscore_type_name_pattern_regression() {
    // Regression: `_` followed by a binding name, qualifier, type args, or
    // array dims is a TYPE_PATTERN type name rather than UNNAMED_PATTERN.
    for case in [
        "boolean b = o instanceof _ x;",
        "boolean b = o instanceof _.T y;",
        "boolean b = o instanceof _<T> x;",
        "boolean b = o instanceof _[] x;",
        "boolean b = o instanceof @A _ x;",
        "boolean b = o instanceof final _ x;",
    ] {
        let root = parse_stmt_clean(case);
        assert_eq!(
            count_kind(&root, SyntaxKind::TYPE_PATTERN),
            1,
            "expected TYPE_PATTERN for: {case}"
        );
        assert_eq!(
            count_kind(&root, SyntaxKind::UNNAMED_PATTERN),
            0,
            "unexpected UNNAMED_PATTERN for: {case}"
        );
    }

    let rec_root = parse_stmt_clean("boolean b = o instanceof _();");
    assert_eq!(count_kind(&rec_root, SyntaxKind::RECORD_PATTERN), 1);
    assert_eq!(count_kind(&rec_root, SyntaxKind::UNNAMED_PATTERN), 0);

    // Standalone `_` (including before a `when` guard) remains UNNAMED_PATTERN.
    for unnamed_case in [
        "boolean b = o instanceof _;",
        "boolean b = o instanceof @A _;",
        "int r = switch (o) { case _ when ok -> 1; };",
    ] {
        let root = parse_stmt_clean(unnamed_case);
        assert_eq!(
            count_kind(&root, SyntaxKind::UNNAMED_PATTERN),
            1,
            "expected UNNAMED_PATTERN for: {unnamed_case}"
        );
    }
}

#[test]
fn annotations_values_and_recovery() {
    let root = parse_clean(
        "@Override @pkg.MyAnn @Empty() @Single(\"v\")
         @Named(a = 1, b = \"x\", c = String.class)
         @Outer(inner = @Inner(1), list = {@Inner(\"a\"), @Inner(\"b\")})
         @Arrays(a = {x, y}, b = {x, y,}, c = {}, d = {,})
         class C {}",
    );
    assert_eq!(count_kind(&root, SyntaxKind::ANNOTATION), 10);
    assert_eq!(count_kind(&root, SyntaxKind::ANNOTATION_ELEM), 13);

    for (source, expected) in [
        (
            "@Ann({, a}) class C {}",
            DiagnosticKind::MissingAnnotationArrayElement,
        ),
        ("@Ann(key \"val\") class C {}", DiagnosticKind::JExpectedEq),
        (
            "@Ann(a = 1 b = 2) class C {}",
            DiagnosticKind::JUnexpectedInAnnotationArg,
        ),
        (
            "@Ann(else) class C {}",
            DiagnosticKind::JUnexpectedInAnnotationArg,
        ),
        ("@Ann(a = 1, ) class C {}", DiagnosticKind::JExpectedExpr),
        (
            "@Outer(@) class C {}",
            DiagnosticKind::JExpectedAnnotationName,
        ),
    ] {
        assert_eq!(parse_err(source).1, vec![expected], "case: {source}");
    }
}

#[test]
fn java_depth_exceeded_entries_stay_lossless_and_emit_internal_limit() {
    let max_depth = depth::MAX_DEPTH as usize;
    let n = max_depth + 10;
    let cases = [
        (
            "nested_parens_expr",
            format!("class C {{ int x = {}1{}; }}", "(".repeat(n), ")".repeat(n)),
        ),
        (
            "nested_array_initializers",
            format!(
                "class C {{ int[] x = {}1{}; }}",
                "{".repeat(n),
                "}".repeat(n)
            ),
        ),
        (
            "stray_operator_at_limit",
            format!(
                "class C {{ Object x = {}* 1; }}",
                "() -> ".repeat(max_depth - 1)
            ),
        ),
        (
            "nested_while_stmts",
            format!(
                "class C {{ void f(boolean c) {{ {}; }} }}",
                "while (c) ".repeat(n)
            ),
        ),
        (
            "orphaned_switch_group_at_limit",
            format!(
                "class C {{ void f() {{ {}case 1: break;{} }} }}",
                "{ ".repeat(max_depth - 1),
                " }".repeat(max_depth - 1)
            ),
        ),
        (
            "nested_switch_stmts",
            format!(
                "class C {{ void f(int x) {{ {}break;{} }} }}",
                "switch (x) { case 1: ".repeat(n),
                " }".repeat(n)
            ),
        ),
        (
            "nested_class_bodies",
            format!("{}{}", "class C { ".repeat(n), "}".repeat(n)),
        ),
        (
            "nested_enum_bodies",
            format!("{}{}", "enum E { ; ".repeat(n), "}".repeat(n)),
        ),
        (
            "nested_record_patterns",
            format!(
                "class C {{ boolean f(Object o) {{ return o instanceof {}int x{}; }} }}",
                "R(".repeat(n),
                ")".repeat(n)
            ),
        ),
        (
            "nested_parenthesized_patterns",
            format!(
                "class C {{ boolean f(Object o) {{ return o instanceof {}((((int x)))){}; }} }}",
                "R(".repeat(max_depth - 5),
                ")".repeat(max_depth - 5)
            ),
        ),
        (
            "nested_annotations",
            format!("{}1{} class C {{}}", "@A(".repeat(n), ")".repeat(n)),
        ),
        (
            "nested_annotation_array_values",
            format!("@A({}1{}) class C {{}}", "{".repeat(n), "}".repeat(n)),
        ),
        (
            "nested_type_arguments",
            format!("class C {{ {}String{} x; }}", "L<".repeat(n), ">".repeat(n)),
        ),
    ];

    std::thread::Builder::new()
        .stack_size(DEFAULT_THREAD_STACK)
        .spawn(move || {
            for (label, source) in cases {
                let (_, errs) = parse_err(&source);
                assert!(
                    errs.contains(&DiagnosticKind::JInternalLimit),
                    "{label}: expected JInternalLimit, got {errs:?}"
                );
            }
        })
        .expect("spawn default-stack thread")
        .join()
        .expect("java depth_exceeded entries must not overflow 2 MiB stack");
}
