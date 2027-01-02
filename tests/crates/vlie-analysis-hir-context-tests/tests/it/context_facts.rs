// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts a check reads through its context: what the body writes, where
//! it stands in the file, and what inference found for each expression.

use vlie_analysis_hir_context::{HirContext, HirFileContext};
use vlie_core::Language;
use vlie_declaration_index::type_decl;
use vlie_hir_queries::{
    DefId, DefKind, Expr, ExprTypeMap, InferenceResult, Stmt, file_functions, function_body,
};
use vlie_inference_bodies::inference;
use vlie_type_model::{Type, TypeKind};

use crate::support::{expr, in_body, single, text};

#[test]
fn a_context_names_the_body_it_is_about() {
    for (language, source) in [
        (Language::Java, "class A { void f() {} void g() {} }"),
        (Language::Kotlin, "fun f() {}\nfun g() {}"),
        (Language::KotlinScript, "fun f() {}\nfun g() {}"),
    ] {
        let (db, file) = single(language, source);
        let functions = file_functions(db.db(), file);
        for (index, &func) in functions.iter().enumerate() {
            in_body(&db, file, index, |cx| {
                assert!(cx.file() == file, "{language:?}");
                assert_eq!(cx.language(), language);
                let at = vlie_hir_queries::body_base_offset(cx.db(), cx.func());
                assert_eq!(at, vlie_hir_queries::body_base_offset(db.db(), func));
            });
        }
    }
}

#[test]
fn a_context_reads_the_model_it_is_given() {
    let (db, file) = single(
        Language::Kotlin,
        "fun f(a: Int): Int { val b = a; return b }",
    );
    let db = db.db();
    let func = file_functions(db, file)[0];
    let body = function_body(db, func);
    let inferred = inference(db, func);
    let shared = HirFileContext::new(db, file);
    let cx = HirContext::new(db, func, &shared, &body, &inferred, HirContext::input_graph);
    assert!(std::ptr::eq(cx.body(), &body.body));
    assert!(std::ptr::eq(cx.scopes(), &body.scopes));
    assert!(std::ptr::eq(cx.source_map(), &body.source_map));
    assert!(std::ptr::eq(cx.inference(), inferred.as_ref()));
    assert!(cx.func() == func);
    for (id, written) in body.body.exprs.iter() {
        assert!(std::ptr::eq(cx.expr(id), written));
    }
    for (id, written) in body.body.stmts.iter() {
        assert!(std::ptr::eq(cx.stmt(id), written));
    }
}

/// A body holds ranges from its own start; a check reads those of the file.
#[test]
fn a_range_is_the_one_of_the_file_wherever_the_body_stands() {
    let source = "// größe 😀\nfun first() { 1 }\nfun second() { val x = \"é\" + 2; use(x) }";
    let (db, file) = single(Language::Kotlin, source);
    in_body(&db, file, 1, |cx| {
        let sum = expr(cx, "\"é\" + 2");
        let end = source.find("\"é\" + 2").unwrap() + "\"é\" + 2".len();
        let range = cx.expr_range(sum).unwrap();
        assert_eq!(usize::from(range.end()), end);
        let two = expr(cx, "2");
        assert_eq!(cx.expr_diagnostic_range(two), cx.expr_range(two).unwrap());
        let statements: Vec<&str> = cx
            .body()
            .stmts
            .iter()
            .filter_map(|(id, _)| cx.stmt_range(id))
            .map(|range| text(cx, range))
            .collect();
        assert!(statements.contains(&"val x = \"é\" + 2"), "{statements:?}");
        let declared = cx.body().stmts.iter().find_map(|(id, stmt)| {
            matches!(stmt, Stmt::Let { .. }).then(|| text(cx, cx.stmt_range(id).unwrap()))
        });
        assert_eq!(declared, Some("val x = \"é\" + 2"));
    });
}

/// The calls a destructuring stands for are written nowhere, and a report
/// about one still points into the declaration.
#[test]
fn an_expression_the_source_does_not_write_is_reported_where_it_comes_from() {
    let source = "fun f(p: P) { use(0); val (one, two) = p }";
    let (db, file) = single(Language::Kotlin, source);
    in_body(&db, file, 0, |cx| {
        let calls: Vec<_> = cx
            .body()
            .exprs
            .iter()
            .filter(|(_, expr)| match expr {
                Expr::Call { method_name, .. } => method_name.starts_with("component"),
                _ => false,
            })
            .map(|(id, _)| id)
            .collect();
        assert_eq!(calls.len(), 2);
        let declaration = source.find("val (").unwrap();
        for call in calls {
            assert_eq!(cx.expr_range(call), None);
            let range = cx.expr_diagnostic_range(call);
            assert!(!range.is_empty());
            assert!(
                usize::from(range.start()) >= declaration,
                "{}",
                text(cx, range)
            );
        }
    });
}

#[test]
fn the_type_of_an_expression_is_known_or_absent() {
    let source = "class A { void f(int a, int b) { use(a + 1, b > 1, gone); } }";
    let (db, file) = single(Language::Java, source);
    in_body(&db, file, 0, |cx| {
        let int = cx.type_of(expr(cx, "a + 1"));
        assert!(int.is_some());
        assert!(cx.type_of(expr(cx, "a")) == int);
        let truth = cx.type_of(expr(cx, "b > 1"));
        assert!(truth.is_some() && truth != int);
        let known = |ty: Type<'_>| ty != Type::new_error(cx.db());
        assert!(!cx.type_of(expr(cx, "gone")).is_some_and(known));
    });
}

#[test]
fn an_absent_type_and_an_error_type_remain_distinct() {
    let (db, file) = single(Language::Kotlin, "fun f() = 1");
    let db = db.db();
    let func = file_functions(db, file)[0];
    let body = function_body(db, func);
    let id = body.body.body_expr.expect("the function result");
    let shared = HirFileContext::new(db, file);
    let mut inferred = InferenceResult::empty();
    {
        let cx = HirContext::new(db, func, &shared, &body, &inferred, HirContext::input_graph);
        assert!(cx.type_of(id).is_none());
    }

    let index = id.into_raw().into_u32() as usize;
    let error = Type::new_error(db);
    let mut slots = vec![None; index + 1];
    slots[index] = Some(error);
    inferred.expr_types = ExprTypeMap::from_slots(slots);
    let cx = HirContext::new(db, func, &shared, &body, &inferred, HirContext::input_graph);
    assert!(cx.type_of(id) == Some(error));
}

/// A value of a wildcard's type has the members of the wildcard's bound.
#[test]
fn a_captured_type_reads_as_its_upper_bound() {
    let source = "class A {
        static class Top {} static class Box<T> { T value; }
        void f(Box<? extends Top> box, Top top) { use(box.value, top); }
    }";
    let (db, file) = single(Language::Java, source);
    let index = (0..file_functions(db.db(), file).len())
        .find(|&index| in_body(&db, file, index, |cx| !cx.body().params.is_empty()))
        .expect("the method with parameters");
    in_body(&db, file, index, |cx| {
        let value = expr(cx, "box.value");
        let raw = cx.inference().expr_types.get(value).unwrap();
        assert!(
            raw.captured_upper(cx.db()).is_some(),
            "inference captures it"
        );
        let top = cx.type_of(expr(cx, "top"));
        assert!(top.is_some());
        assert!(cx.type_of(value) == top);
    });
}

/// The name of the member a resolution leads to.
fn member(db: &dyn vlie_salsa::Db, found: Option<DefId<'_>>) -> Option<String> {
    let (kind, id) = match found?.kind {
        DefKind::Function(id) => ("method", id),
        DefKind::Field(id) => ("field", id),
        DefKind::Property(id) => ("property", id),
        _ => return Some("no member".to_owned()),
    };
    let decl = type_decl(db, id.owner);
    let name = decl.member(db, id.index).expect("the member exists").name;
    Some(format!("{kind} {name}"))
}

#[test]
fn each_kind_of_use_has_a_resolution_of_its_own() {
    let source = "class A { int size; int run() { return 1; }
        void f(A other) { use(run(), other.run(), size, other.size, lost(), lack, other.none); } }";
    let (db, file) = single(Language::Java, source);
    in_body(&db, file, 1, |cx| {
        let at = |written: &str| {
            let id = expr(cx, written);
            let name = |found| member(cx.db(), found);
            [
                name(cx.call_resolution(id)),
                name(cx.path_resolution(id)),
                name(cx.field_resolution(id)),
            ]
        };
        let run = Some("method run".to_owned());
        let size = Some("field size".to_owned());
        assert_eq!(at("run()"), [run.clone(), None, None]);
        assert_eq!(at("other.run()"), [run, None, None]);
        assert_eq!(at("size"), [None, size.clone(), None]);
        assert_eq!(at("other.size"), [None, None, size]);
        for unresolved in ["lost()", "lack", "other.none"] {
            assert_eq!(at(unresolved), [None, None, None], "{unresolved}");
        }
    });
}

#[test]
fn implicit_receivers_come_innermost_first() {
    let source = "class A { fun a() {} }
class B { fun b() {}
    fun A.both() { use(1) }
    inner class C { fun c() { use(2) } }
}
fun A.top() { use(3) }
fun none() { use(4) }
fun with(a: A, run: A.() -> Unit) {}
fun outer(a: A) { with(a) { use(5) }; use(6) }";
    let (db, file) = single(Language::Kotlin, source);
    let names = |written: &str| {
        (0..file_functions(db.db(), file).len())
            .find_map(|index| {
                in_body(&db, file, index, |cx| {
                    let id =
                        cx.body().exprs.iter().map(|(id, _)| id).find(|&id| {
                            cx.expr_range(id).is_some_and(|r| text(cx, r) == written)
                        })?;
                    let receivers = cx.implicit_receivers(id);
                    // The receivers of a body are computed once and read again.
                    assert!(cx.implicit_receivers(id) == receivers);
                    let name = |ty: &Type<'_>| match ty.kind(cx.db()) {
                        TypeKind::Applied { base, .. } => base.fqn(cx.db()).class_path.join("."),
                        _ => "no class".to_owned(),
                    };
                    Some(receivers.iter().map(name).collect::<Vec<_>>())
                })
            })
            .expect(written)
    };
    assert_eq!(names("1"), ["A", "B"]);
    assert_eq!(names("2"), ["B.C", "B"]);
    assert_eq!(names("3"), ["A"]);
    assert!(names("4").is_empty());
    assert_eq!(names("5"), ["A"]);
    assert!(names("6").is_empty());
}

/// Every body of a file reads and fills the one opt-in table of the file.
#[test]
fn the_bodies_of_a_file_share_its_opt_in_facts() {
    let (db, file) = single(Language::Kotlin, "fun f() {}\nfun g() {}");
    let db = db.db();
    let shared = HirFileContext::new(db, file);
    let other = HirFileContext::new(db, file);
    let functions = file_functions(db, file);
    let model = |index: usize| {
        let func = functions[index];
        (func, function_body(db, func), inference(db, func))
    };
    let (f, g) = (model(0), model(1));
    let context = |shared, (func, body, inferred)| {
        HirContext::new(db, func, shared, body, inferred, HirContext::input_graph)
    };
    let first = context(&shared, (f.0, &f.1, &f.2));
    let second = context(&shared, (g.0, &g.1, &g.2));
    let apart = context(&other, (g.0, &g.1, &g.2));
    assert!(second.opt_in_facts().borrow().file_markers.is_none());
    first.opt_in_facts().borrow_mut().file_markers = Some(Default::default());
    assert!(second.opt_in_facts().borrow().file_markers.is_some());
    assert!(apart.opt_in_facts().borrow().file_markers.is_none());
}
