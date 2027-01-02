// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{DefId, DefKind, Expr};
use vlie_test_mocks::TestDb;

const DECLARATIONS: &str = r#"
package p

open class Shape {
    var inherited: Int = 0
}

class Point : Shape() {
    val x: Int = 1
    var y: Int = 2
}

fun Point.norm(): Int = 1
val Point.length: Int get() = 1
"#;

/// The kind and name of the source member `def` identifies.
fn member(db: &dyn vlie_salsa::Db, def: DefId<'_>) -> String {
    let (kind, id) = match def.kind {
        DefKind::Function(id) => ("fun", id),
        DefKind::Property(id) => ("property", id),
        DefKind::Field(id) => ("field", id),
        _ => return "not a member".to_owned(),
    };
    let name = vlie_declaration_index::type_decl(db, id.owner)
        .member(db, id.index)
        .map(|member| member.name.to_string())
        .unwrap_or_default();
    let owner = id.owner.fqn(db).class_path.join(".");
    format!("{kind} {owner}.{name}")
}

#[test]
fn kotlin_extension_references_resolve_to_their_declarations() {
    let uses = r#"
package p

fun calls(point: Point) {
    point.norm()
    point.length
}

fun Point.bare() {
    norm()
    length
    x
    y = 3
    y += 1
    inherited
    inherited = 4
}

fun inLambda(point: Point) {
    point.configure { x; y = 3; inherited; inherited = 4 }
}

fun Point.configure(block: Point.() -> Unit) {}
"#;
    let mut db = TestDb::new();
    db.add_kotlin(DECLARATIONS);
    let (file, _) = db.add_kotlin(uses);
    db.seal_workspace();
    let db = db.db();
    let mut paths = Vec::new();
    let mut calls = Vec::new();
    let mut fields = Vec::new();
    for func in vlie_hir_queries::file_functions(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let result = vlie_inference_bodies::inference(db, func);
        for (expr, data) in body.body.exprs.iter() {
            if let (Expr::Path(path), Some(def)) = (data, result.path_resolutions.get(expr))
                && !matches!(def.kind, DefKind::Local { .. })
            {
                paths.push(format!("{}: {}", path.segments[0], member(db, *def)));
            }
            if let Some(def) = result.call_resolutions.get(expr) {
                calls.push(member(db, *def));
            }
            if let Some(def) = result.field_resolutions.get(expr) {
                fields.push(member(db, *def));
            }
        }
    }
    paths.sort_unstable();
    calls.sort_unstable();
    assert_eq!(
        paths,
        [
            "inherited: property Shape.inherited",
            "inherited: property Shape.inherited",
            "inherited: property Shape.inherited",
            "inherited: property Shape.inherited",
            "length: property File0Kt.length",
            "x: property Point.x",
            "x: property Point.x",
            "y: property Point.y",
            "y: property Point.y",
            "y: property Point.y",
        ]
    );
    assert_eq!(
        calls,
        [
            "fun File0Kt.norm",
            "fun File0Kt.norm",
            "fun File1Kt.configure",
        ]
    );
    assert_eq!(fields, ["property File0Kt.length"]);
}

#[test]
fn inapplicable_explicit_import_extension_falls_back_to_default_import() {
    let stdlib = r#"
package kotlin

inline fun <T> T.apply(block: T.() -> Unit): T {
    block()
    return this
}
"#;
    let viewer = r#"
package a.text

interface Doc
class Viewer {
    fun hide() {}
}
fun Viewer.apply(doc: Doc) {}
"#;
    let uses = r#"
package a.ui

import a.text.Viewer
import a.text.apply

fun use() {
    Viewer().apply { hide() }
}
"#;
    let mut db = TestDb::new();
    db.add_kotlin(stdlib);
    db.add_kotlin(viewer);
    let (file, _) = db.add_kotlin(uses);
    db.seal_workspace();
    let db = db.db();

    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .next()
        .expect("use function");
    let result = vlie_inference_bodies::inference(db, func);
    assert!(
        result.diagnostics.is_empty(),
        "expected Viewer().apply {{ hide() }} to resolve via default-imported kotlin.apply, got diagnostics: {:?}",
        result.diagnostics
    );
    let calls: Vec<String> = result
        .call_resolutions
        .values()
        .map(|def| member(db, *def))
        .collect();
    assert!(
        calls.iter().any(|call| call == "fun Viewer.hide"),
        "expected hide() inside apply lambda to resolve to Viewer.hide, got calls: {calls:?}"
    );
}

/// An `invoke` of a function type isn't `infix`, so kotlinc refuses the infix
/// call of a value, and still types it by the value it selects. An `infix`
/// function declared further out takes the call instead.
#[test]
fn a_refused_infix_call_of_a_value_keeps_its_callee_and_result() {
    let source = r#"
class Target
fun ofValue(target: Target, action: Target.(Int) -> String) {
    target action 1
}
infix fun Target.declared(value: Int): Int = value
fun ofFunction(target: Target, declared: Target.(Int) -> String) {
    target declared 1
}
"#;
    let (db, file) = TestDb::single_kotlin(source);
    let db = db.db();
    let printer = vlie_inference_bodies::TypePrinter::new(db);
    let mut calls = Vec::new();
    for func in vlie_hir_queries::file_functions(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let result = vlie_inference_bodies::inference(db, func);
        for (expr, data) in body.body.exprs.iter() {
            if matches!(data, Expr::Call { .. }) {
                let ty = printer.display_type(result.expr_types.get(expr).expect("call type"));
                let codes: Vec<_> = result.diagnostics.iter().map(|d| d.kind.code()).collect();
                calls.push((ty, result.value_callee(expr).is_some(), codes));
            }
        }
    }
    assert_eq!(
        calls,
        [
            ("String".to_string(), true, vec!["K06004"]),
            ("Int".to_string(), false, vec![]),
        ]
    );
}
