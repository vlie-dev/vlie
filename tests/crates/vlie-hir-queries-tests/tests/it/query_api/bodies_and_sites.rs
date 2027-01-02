// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::*;

fn new_db() -> vlie_salsa::VlieDatabase {
    vlie_salsa::VlieDatabase::new()
}

#[test]
fn function_body_missing_file_returns_empty_arena() {
    // When the file does not exist in the database, the lowering returns an
    // empty fallback body rather than panicking.
    let db = new_db();
    let func = FunctionLoc::of_member(&db, FileId::new(1), ItemLoc::top_level(0), 0);
    let result = function_body(&db, func);
    // empty_body_with_source_map returns body_expr=None (CST not found — no body at all).
    assert!(
        result.body.body_expr.is_none(),
        "fallback body has no body_expr"
    );
    assert!(
        result.body.exprs.is_empty(),
        "fallback body has empty expr arena"
    );
    assert!(result.body.params.is_empty());
    let violations = validate_body(&result.body);
    assert!(
        violations.is_empty(),
        "fallback body must be arena-consistent"
    );
}

#[test]
fn java_field_body_is_its_own_declarators_initializer() {
    use vlie_salsa::TestDb;
    let (mut db, sf) = TestDb::single_java("class C { static final int A = 1, B = A + 1; int c; }");
    db.seal_workspace();
    let body = |member| {
        let func =
            FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), member);
        let bwsm = function_body(db.db(), func);
        bwsm.body.body_expr.map(|e| bwsm.body.exprs[e].clone())
    };
    assert!(matches!(
        body(0),
        Some(Expr::Literal(vlie_hir_queries::Literal {
            kind: vlie_hir_queries::LiteralKind::Int(1),
            ..
        }))
    ));
    assert!(matches!(body(1), Some(Expr::BinaryOp { .. })));
    assert!(body(2).is_none());
}

#[test]
fn java_literal_initializers_use_translated_unicode_escapes() {
    use vlie_salsa::TestDb;
    let (mut db, sf) = TestDb::single_java(concat!(
        r"class C { int a = 1\u0032; long b = 0x\u0065L; float c = 0x1p\u0032f; ",
        r"double d = 1\u002e5; boolean e = tr\u0075e; boolean f = fal\u0073e; }"
    ));
    db.seal_workspace();
    for (member, expected) in [
        (0, LiteralKind::Int(12)),
        (1, LiteralKind::Long(14)),
        (2, LiteralKind::Float(4.0)),
        (3, LiteralKind::Double(1.5)),
        (4, LiteralKind::Bool(true)),
        (5, LiteralKind::Bool(false)),
    ] {
        let func =
            FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), member);
        let result = function_body(db.db(), func);
        let expr = result.body.body_expr.expect("field initializer");
        let Expr::Literal(literal) = &result.body.exprs[expr] else {
            panic!("literal initializer")
        };
        assert_eq!(literal.kind, expected);
    }
}

/// ADR-0766: each declaration whose annotations give values has a body of
/// them, one statement per value: an array's elements and a nested
/// annotation's values each one, a record's components in a body of their
/// own, and a field declaration's annotations in its first variable's body.
/// No body that reports diagnostics lists them.
#[test]
fn annotation_element_values_are_bodies_of_their_own() {
    use vlie_salsa::TestDb;
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         @interface A { Class<?>[] x() default {}; int y() default 0; B b() default @B(1); }\n\
         @interface B { int value(); }\n\
         @A(x = {String.class, Integer.class}, b = @B(2))\n\
         record R(@A(y = 3) int a) {\n  @A(y = 4) int f, g;\n  \
         @A(y = 5) void m(@A(y = 6) int p) {}\n  @A void none() {}\n}",
    );
    db.seal_workspace();
    let bodies = file_annotation_bodies(db.db(), sf);
    let shape: Vec<(bool, Annotated, usize)> = bodies
        .iter()
        .map(|&func| {
            let bwsm = function_body(db.db(), func);
            let values = match bwsm.body.body_expr.map(|e| &bwsm.body.exprs[e]) {
                Some(Expr::Block { stmts, .. }) => stmts.len(),
                _ => 0,
            };
            (
                func.in_file_scope(db.db()),
                func.annotated(db.db()).unwrap(),
                values,
            )
        })
        .collect();
    assert_eq!(
        shape,
        [
            (false, Annotated::Member(1), 1),
            (false, Annotated::Member(2), 1),
            (true, Annotated::Member(2), 3),
            (false, Annotated::RecordComponents, 1),
            (false, Annotated::Member(0), 1),
            (false, Annotated::Member(1), 0),
            (false, Annotated::Member(2), 2),
        ]
    );
    let listed: Vec<FunctionLoc<'_>> = file_functions(db.db(), sf)
        .into_iter()
        .chain(file_field_initializers(db.db(), sf))
        .collect();
    assert!(bodies.iter().all(|b| !listed.contains(b)));
}

/// The annotation values `func` holds: those on what its body declares, or
/// the whole body of the annotations a class declared in a body has on its
/// parts that are no body of their own.
fn inner_annotation_values<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Vec<ExprId<'db>> {
    let body = &function_body(db, func).body;
    let own = func
        .inner_step(db)
        .is_some_and(|step| step.member == InnerMember::Annotations);
    if !own {
        return body.annotation_arguments().collect();
    }
    let Some(Expr::Block { stmts, .. }) = body.body_expr.map(|e| &body.exprs[e]) else {
        panic!("an annotation body is a block");
    };
    stmts
        .iter()
        .map(|&s| match body.stmts[s] {
            Stmt::Expr(e) => e,
            _ => panic!("a value is an expression"),
        })
        .collect()
}

/// REQ-6891: a Kotlin declaration's annotation body holds the values its
/// whole header gives, and one on what a body declares gives them to that
/// body.
#[test]
fn kotlin_annotation_values_are_in_a_body() {
    use vlie_salsa::TestDb;
    let (mut db, sf) = TestDb::single_kotlin(
        "@file:A(1)\n\
         package p\n\
         annotation class A(vararg val v: Int)\n\
         @A(2) class C<@A(3) T> @A(4) constructor(@A(5) val p: Int) : @A(6) Any() {\n  \
         @A(7) val q: @A(8) Int = 1\n    @A(9) get\n  \
         @[A(10) A(v = [11])] fun f(@A(12) x: List<@A(13) Int>) {\n    \
         @A(14) val l = 1\n    @A(15) fun g() {}\n    @A(16) class L { @A(17) fun h() {} }\n    \
         @A(18) l\n    class M(@A(22) val a: Int) { @A(23) val b = 0 }\n    \
         val o = object { @A(24) val c = 0 }\n  }\n  \
         enum class E { @A(19) X }\n}\n\
         @A(20) typealias L = Int\n@A(21) val t = 0\n@A fun none() {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let ints = |func: FunctionLoc<'_>, values: Vec<ExprId<'_>>| -> Vec<i64> {
        let body = &function_body(db, func).body;
        let mut pending = values;
        pending.reverse();
        let mut out = Vec::new();
        while let Some(value) = pending.pop() {
            match &body.exprs[value] {
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(n),
                }) => out.push(*n),
                Expr::ArrayInit { elements, .. } => pending.extend(elements.iter().rev()),
                _ => panic!("a value is an integer"),
            }
        }
        out
    };
    let own: Vec<(bool, Annotated, Vec<i64>)> = file_annotation_bodies(db, sf)
        .into_iter()
        .map(|func| {
            let body = &function_body(db, func).body;
            let Some(Expr::Block { stmts, .. }) = body.body_expr.map(|e| &body.exprs[e]) else {
                panic!("an annotation body is a block");
            };
            let values = stmts
                .iter()
                .map(|&s| match body.stmts[s] {
                    Stmt::Expr(e) => e,
                    _ => panic!("a value is an expression"),
                })
                .collect();
            (
                func.in_file_scope(db),
                func.annotated(db).unwrap(),
                ints(func, values),
            )
        })
        .collect();
    assert_eq!(
        own.iter().map(|(_, _, v)| v.clone()).collect::<Vec<_>>(),
        [
            vec![1],
            vec![2, 3, 6],
            vec![4, 5],
            vec![7, 8, 9],
            vec![10, 11, 12, 13],
            vec![19],
            vec![20],
            vec![21],
        ],
        "{own:?}"
    );
    assert_eq!(own[0].1, Annotated::Package);
    let mut inside: Vec<i64> = file_functions(db, sf)
        .into_iter()
        .chain(file_field_initializers(db, sf))
        .flat_map(|func| ints(func, inner_annotation_values(db, func)))
        .collect();
    inside.sort_unstable();
    assert_eq!(inside, [14, 15, 16, 17, 18, 22, 23, 24]);
}

/// REQ-6891: an annotation after a Java method's type parameters gives its
/// values to the method's annotation body, and one on a module declaration to
/// the body of the module's annotations.
#[test]
fn java_module_and_result_annotation_values_are_in_a_body() {
    use vlie_salsa::TestDb;
    let count = |source: &str| -> Vec<(bool, Annotated, usize)> {
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();
        let db = db.db();
        file_annotation_bodies(db, sf)
            .into_iter()
            .map(|func| {
                let body = &function_body(db, func).body;
                let values = match body.body_expr.map(|e| &body.exprs[e]) {
                    Some(Expr::Block { stmts, .. }) => stmts.len(),
                    _ => 0,
                };
                (func.in_file_scope(db), func.annotated(db).unwrap(), values)
            })
            .collect()
    };
    assert_eq!(
        count("class C { @A(1) <T> @A(2) String[] m() { return null; } }"),
        [(false, Annotated::Member(0), 2)]
    );
    assert_eq!(
        count("@A(1) @A(2) module m {}"),
        [(true, Annotated::Member(0), 2)]
    );
    assert_eq!(count("@A module m {}"), []);
}

/// The annotations on what a Java body declares give their values to it,
/// and an inner class member's to the member's body.
#[test]
fn java_annotation_values_inside_a_body_are_in_that_body() {
    use vlie_salsa::TestDb;
    let (mut db, sf) = TestDb::single_java(
        "@interface A { int value(); }\n\
         class C { void f(java.util.List<String> xs) {\n  \
         @A(1) int a = 0, b;\n  @A(2) class L { @A(3) int g, h; @A(4) void m(@A(5) int p) {} }\n  \
         for (@A(6) String s : xs) {}\n  \
         try (@A(7) java.io.Closeable r = null) {} catch (@A(8) Exception e) {}\n  \
         java.util.function.IntUnaryOperator u = (@A(9) int p) -> p;\n  \
         record R(@A(10) int c) {}\n  enum E { @A(11) X { @A(12) void m() {} } }\n} }",
    );
    db.seal_workspace();
    let db = db.db();
    let mut inside: Vec<i64> = file_functions(db, sf)
        .into_iter()
        .chain(file_field_initializers(db, sf))
        .flat_map(|func| {
            let bwsm = function_body(db, func);
            let body = &bwsm.body;
            inner_annotation_values(db, func)
                .into_iter()
                .map(|value| match &body.exprs[value] {
                    Expr::Literal(Literal {
                        kind: LiteralKind::Int(n),
                    }) => *n,
                    _ => panic!("a value is an integer"),
                })
                .collect::<Vec<_>>()
        })
        .collect();
    inside.sort_unstable();
    assert_eq!(inside, (1..=12).collect::<Vec<_>>());
}

#[test]
fn function_body_has_scope_root() {
    use vlie_item_tree::{Item, queries::item_tree};
    use vlie_salsa::TestDb;
    let (mut db, sf) = TestDb::single_java("class A { void m() { int x = 1; } }");
    db.seal_workspace();
    let tree = item_tree(db.db(), sf);
    let Item::Class(_cls) = &tree.items[0] else {
        panic!("expected class");
    };
    let func_loc = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), func_loc);
    // Root scope must be Function kind
    let root = bwsm.scopes.get(bwsm.scopes.root);
    assert_eq!(root.map(|scope| scope.kind), Some(ScopeKind::Function));
    // At least the root scope (Function) plus a Block scope for the method body
    assert!(bwsm.scopes.iter().count() >= 2);
}

/// Regression test for a gap found in review: every Java/Kotlin lowering path that
/// produces `Expr::Lambda` must push `ScopeKind::Lambda` around its params/body, so a
/// lambda parameter never leaks into the enclosing scope. Initially only Kotlin's
/// `{ ... -> ... }` literal form did this; Java lambdas, Kotlin anonymous `fun`
/// expressions, and Kotlin local function declarations did not.
#[test]
fn lambda_param_lands_in_lambda_scope_not_enclosing_scope() {
    use vlie_item_tree::queries::item_tree;
    use vlie_salsa::TestDb;

    fn assert_has_lambda_scope(db: &TestDb, sf: vlie_salsa::SourceFile, source_desc: &str) {
        let _ = item_tree(db.db(), sf);
        let func_loc =
            FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
        let bwsm = function_body(db.db(), func_loc);
        assert!(
            bwsm.scopes.iter().any(|(_, s)| s.kind == ScopeKind::Lambda),
            "{source_desc}: expected a Lambda scope, found kinds: {:?}",
            bwsm.scopes.iter().map(|(_, s)| s.kind).collect::<Vec<_>>()
        );
    }

    // Java lambda expression `x -> x + 1`.
    let (mut db, sf) = TestDb::single_java(
        "class A { java.util.function.Function<Integer,Integer> m() { return x -> x + 1; } }",
    );
    db.seal_workspace();
    assert_has_lambda_scope(&db, sf, "Java lambda");

    // Kotlin anonymous function expression `fun(x: Int) = x + 1`.
    let (mut db, sf) = TestDb::single_kotlin("fun m() = fun(x: Int) = x + 1");
    db.seal_workspace();
    assert_has_lambda_scope(&db, sf, "Kotlin anonymous fun");

    // Kotlin local function declaration `fun inner(x: Int) = x + 1`.
    let (mut db, sf) =
        TestDb::single_kotlin("fun m(): Int { fun inner(x: Int) = x + 1\nreturn inner(1) }");
    db.seal_workspace();
    assert_has_lambda_scope(&db, sf, "Kotlin local fun decl");
}

/// The `is_expression` of each `when` in `body`, a Kotlin function's body, in
/// source order.
fn kotlin_whens_used_as_expressions(body: &str) -> Vec<bool> {
    use vlie_salsa::TestDb;

    let (mut db, sf) = TestDb::single_kotlin(&format!("fun m(x: Int): Any? {{\n{body}\n}}"));
    db.seal_workspace();
    let function = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), function);
    let mut whens: Vec<_> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Match { is_expression, .. } => {
                let ptr = bwsm.source_map.expr_source(id)?.as_ref()?;
                Some((ptr.start_in_body(), *is_expression))
            }
            _ => None,
        })
        .collect();
    whens.sort();
    whens.into_iter().map(|(_, used)| used).collect()
}

/// A `when` is an expression where its value is used, which the last statement
/// of a lambda or of a branch of a used expression is too.
#[test]
fn a_kotlin_when_is_an_expression_where_its_value_is_used() {
    let when = "when (x) { else -> 1 }";
    for (body, used) in [
        (format!("val y = {when}"), true),
        (format!("return {when}"), true),
        (format!("run {{ {when} }}"), true),
        (format!("val y = if (x > 0) {{ {when} }} else 2"), true),
        (format!("if ({when} > 0) return 1"), true),
        (format!("for (i in {when}) return 1"), true),
        (format!("{when}\nreturn 1"), false),
        (when.to_string(), false),
        (format!("run {{ {when}\n1 }}"), false),
        (format!("if (x > 0) {{ {when} }}\nreturn 1"), false),
        (format!("while (true) {when}"), false),
        (format!("do {{ {when} }} while (x > 0)"), false),
        (format!("try {{ return 1 }} finally {{ {when} }}"), false),
    ] {
        assert_eq!(kotlin_whens_used_as_expressions(&body), [used], "{body}");
    }
}

/// Regression test: a Java lambda's `Expr::Lambda::param_types` used to be
/// unconditionally empty regardless of how many parameters the lambda
/// declared — `schedule_lambda`'s `all_explicit` check
/// (`param_types.iter().all(|pt| pt.is_some())`) is vacuously true on an
/// empty slice, so every implicit-typed Java lambda parameter (`c -> ...`,
/// the overwhelming majority of real lambdas) silently took the
/// all-types-known path with zero parameters actually bound, instead of
/// inferring its type from the surrounding expected functional-interface
/// type. `param_types` must have one entry per parameter — `None` for an
/// implicit-typed one, `Some` for an explicit one like `(Integer x) -> ...`.
#[test]
fn java_lambda_param_types_has_one_entry_per_parameter() {
    use vlie_item_tree::queries::item_tree;
    use vlie_salsa::TestDb;

    fn lambda_param_types(
        db: &vlie_salsa::VlieDatabase,
        sf: vlie_salsa::SourceFile,
    ) -> Box<[Option<vlie_item_tree::TypeRef>]> {
        let _ = item_tree(db, sf);
        let func_loc = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(0), 0);
        let bwsm = function_body(db, func_loc);
        for (_, expr) in bwsm.body.exprs.iter() {
            if let Expr::Lambda { param_types, .. } = expr {
                return param_types.clone();
            }
        }
        panic!("no lambda found in body");
    }

    // Implicit-typed single param: one `None` entry, not zero entries.
    let (mut db, sf) = TestDb::single_java(
        "class A { java.util.function.Function<Integer,Integer> m() { return x -> x + 1; } }",
    );
    db.seal_workspace();
    let param_types = lambda_param_types(db.db(), sf);
    assert_eq!(
        param_types.len(),
        1,
        "one implicit param, got {param_types:?}"
    );
    assert!(param_types[0].is_none());

    // Explicit-typed single param: the real declared type is captured.
    let (mut db, sf) = TestDb::single_java(
        "class A { java.util.function.Function<Integer,Integer> m() { return (Integer x) -> x + 1; } }",
    );
    db.seal_workspace();
    let param_types = lambda_param_types(db.db(), sf);
    assert_eq!(
        param_types.len(),
        1,
        "one explicit param, got {param_types:?}"
    );
    assert!(param_types[0].is_some());
}

#[test]
fn invalid_inner_body_addresses_have_no_source_anchor() {
    use vlie_salsa::{Db, TestDb};

    fn assert_missing<'db>(
        db: &'db dyn Db,
        parent: FunctionLoc<'db>,
        class: InnerClass,
        member: InnerMember,
    ) {
        let address = parent.child(db, InnerStep { class, member });
        let body = function_body(db, address);
        assert!(body.body.body_expr.is_none(), "{class:?} {member:?}");
        assert!(body.body.exprs.is_empty());
        assert_eq!(body_base_offset(db, address), rowan::TextSize::default());
        assert_eq!(body_offset_in_ancestor(db, address, parent), None);
        assert!(body_syntax(db, address).is_none());
    }

    let (mut java, file) = TestDb::single_java(
        "class C { void f() { class Implicit {} class Explicit { Explicit() {} } \
         Object o = new Object() {}; } }",
    );
    java.seal_workspace();
    let db = java.db();
    let parent = file_functions(db, file)
        .into_iter()
        .find(|f| f.member(db) == Some(0))
        .unwrap();
    let body = function_body(db, parent);
    let local = |name| {
        InnerClass::Local(
            body.body
                .local_classes
                .iter()
                .position(|c| c.name == name)
                .unwrap() as u32,
        )
    };
    let implicit = parent.child(
        db,
        InnerStep {
            class: local("Implicit"),
            member: InnerMember::DefaultConstructor,
        },
    );
    assert!(is_default_constructor(db, implicit));
    assert!(body_syntax(db, implicit).is_some());
    assert_missing(
        db,
        parent,
        local("Explicit"),
        InnerMember::DefaultConstructor,
    );
    assert_missing(
        db,
        parent,
        InnerClass::Anonymous(0),
        InnerMember::DefaultConstructor,
    );
    assert_missing(db, parent, local("Implicit"), InnerMember::ClassInit);
    assert_missing(db, parent, local("Implicit"), InnerMember::Property(0));

    let (mut kotlin, file) =
        TestDb::single_kotlin("fun f() { class Local { val p = 1; val q: Int get() = 2 } }");
    kotlin.seal_workspace();
    let db = kotlin.db();
    let parent = file_functions(db, file)[0];
    let class = InnerClass::Local(0);
    for member in [
        InnerMember::ClassInit,
        InnerMember::Property(0),
        InnerMember::Accessor {
            property: 1,
            setter: false,
        },
    ] {
        let address = parent.child(db, InnerStep { class, member });
        assert!(
            body_base_offset(db, address) > rowan::TextSize::default(),
            "{member:?}"
        );
        assert!(body_syntax(db, address).is_some(), "{member:?}");
    }
    for member in [
        InnerMember::DefaultConstructor,
        InnerMember::Property(u32::MAX),
        InnerMember::Accessor {
            property: 0,
            setter: false,
        },
        InnerMember::Accessor {
            property: 1,
            setter: true,
        },
        InnerMember::Accessor {
            property: u32::MAX,
            setter: false,
        },
    ] {
        assert_missing(db, parent, class, member);
    }
}
