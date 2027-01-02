// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a pattern variable and a local class change what a name in a Java
//! constant expression means, where that depends on facts the caller has: a
//! `switch` statement its selector's type makes enhanced (JLS 14.11.2) can
//! keep a pattern variable in scope after an `if` (JLS 6.3.2), and the
//! variable hides a constant field.

use std::sync::Arc;

use vlie_core::Language;
use vlie_hir_queries::{
    Expr, ExprId, FunctionLoc, InnerClass, InnerMember, InnerStep, function_body,
};
use vlie_name_resolution::constant::{
    OnDemandConstants, body_constants, body_constants_with, constant_value_with,
    constants_of_body_with, constants_of_file_positioned_body_with, is_restricting_guard_with,
};
use vlie_name_resolution::{ResolutionFacts, WrittenFacts, file_import_map};
use vlie_salsa::{Db, VlieDatabase};
use vlie_type_model::constant::Constant as C;

use crate::constant_probe::{initializer, java_db, method};

/// Facts that take every `switch` statement as enhanced.
struct Enhanced;

impl<'db> ResolutionFacts<'db> for Enhanced {
    fn switch_is_enhanced(&self, _: &'db dyn Db, _: FunctionLoc<'db>, _: ExprId<'db>) -> bool {
        true
    }
}

/// `v` reads the field where the `if` lets the method go on without `s`.
const SOURCE: &str = "class C {
    static final int s = 1;
    void m(Object o) {
        if (!(o instanceof Integer s)) { switch (o) { case E.A -> { return; } } }
        Object v = s + 1;
        Object w = 2 + 2;
        final int k = s;
        class K { void run() { Object captured = k; Object direct = s; Object own = 3; } }
    }
    void plain() { Object v = s + 1; class K { void run() { Object own = s + 2; } } }
}";

/// Every way to ask for the constants of `func` under `facts` gives `name`
/// the same value.
fn value<'db>(
    db: &'db VlieDatabase,
    func: FunctionLoc<'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
) -> Option<C> {
    let body = function_body(db, func);
    let expr = initializer(&body.body, name);
    let fim = file_import_map(db, db.lookup_file(func.file(db)).unwrap());
    let all = body_constants_with(db, func, &body, facts);
    let value = all.get(expr).cloned();
    let fresh = constants_of_body_with(db, func, &body, facts);
    assert_eq!(fresh.get(expr).cloned(), value, "{name}: a body of its own");
    let one = constant_value_with(db, func, &body, &fim, expr, facts);
    assert_eq!(one, value, "{name}: by itself");
    let demanded = OnDemandConstants::with_facts(db, func, &body, &fim, facts).eval(expr);
    assert_eq!(demanded, value, "{name}: on demand");
    value
}

fn run_of_k<'db>(db: &'db VlieDatabase, method: FunctionLoc<'db>) -> FunctionLoc<'db> {
    method.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(0),
        },
    )
}

#[test]
fn a_pattern_variable_in_force_hides_a_constant_field() {
    let db = java_db(&[SOURCE]);
    let db = db.db();
    let func = method(db, "C", "m");
    for (name, written, enhanced) in [
        ("v", Some(2), None),
        ("w", Some(4), Some(4)),
        ("k", Some(1), None),
    ] {
        assert_eq!(
            value(db, func, name, &WrittenFacts),
            written.map(C::Int),
            "{name}: the switch completes"
        );
        assert_eq!(
            value(db, func, name, &Enhanced),
            enhanced.map(C::Int),
            "{name}: the switch is enhanced"
        );
    }
}

/// A local class reads the variables around it under the same facts, those
/// of the body that declares it included.
#[test]
fn a_local_class_captures_under_the_same_facts() {
    let db = java_db(&[SOURCE]);
    let db = db.db();
    let func = run_of_k(db, method(db, "C", "m"));
    for (name, written, enhanced) in [
        ("captured", Some(1), None),
        ("direct", Some(1), None),
        ("own", Some(3), Some(3)),
    ] {
        assert_eq!(
            value(db, func, name, &WrittenFacts),
            written.map(C::Int),
            "{name}: the switch completes"
        );
        assert_eq!(
            value(db, func, name, &Enhanced),
            enhanced.map(C::Int),
            "{name}: the switch is enhanced"
        );
    }
}

/// A body whose names no fact can change answers from the kept constants.
#[test]
fn facts_leave_a_body_with_no_pattern_variable_to_the_kept_constants() {
    let db = java_db(&[SOURCE]);
    let db = db.db();
    for (func, kept) in [
        (method(db, "C", "plain"), true),
        (method(db, "C", "m"), false),
        (run_of_k(db, method(db, "C", "plain")), false),
    ] {
        let body = function_body(db, func);
        let found = body_constants_with(db, func, &body, &Enhanced);
        assert_eq!(Arc::ptr_eq(&found, &body_constants(db, func)), kept);
    }
    let plain = method(db, "C", "plain");
    assert_eq!(value(db, plain, "v", &Enhanced), Some(C::Int(2)));
    let inner = run_of_k(db, plain);
    assert_eq!(value(db, inner, "own", &Enhanced), Some(C::Int(3)));
}

/// A guard restricts its case unless it is the constant `true`
/// (JLS 14.11.1).
#[test]
fn a_guard_restricts_unless_it_is_the_constant_true() {
    let db = java_db(&[
        "class C { static final boolean YES = true; boolean x; void m() {
        Object a = true; Object b = YES; Object c = YES || false; Object d = false;
        Object e = x; Object f = 1; Object g = 1 < 2;
    } }",
    ]);
    let db = db.db();
    let func = method(db, "C", "m");
    let body = function_body(db, func);
    let fim = file_import_map(db, db.lookup_file(func.file(db)).unwrap());
    let restricts = |guard| is_restricting_guard_with(db, func, &body, &fim, guard, &WrittenFacts);
    assert!(!restricts(None), "no guard");
    for (name, expected) in [
        ("a", false),
        ("b", false),
        ("c", false),
        ("d", true),
        ("e", true),
        ("f", true),
        ("g", false),
    ] {
        let guard = initializer(&body.body, name);
        assert_eq!(restricts(Some(guard)), expected, "{name}");
    }
}

/// A local class is in scope from its declaration on (JLS 6.3), so a name
/// before it means the member class. Positions count from the base the caller
/// gives, which is how a body with the positions of a file is read.
#[test]
fn a_qualifier_means_the_class_declared_before_it() {
    let db = java_db(&[
        "class C { static class K { static final int A = 1; } void m() {
        Object before = K.A;
        class K { static final int A = 2; }
        Object after = K.A;
    } }",
    ]);
    let db = db.db();
    let func = method(db, "C", "m");
    let body = function_body(db, func);
    let [before, after] = ["before", "after"].map(|name| initializer(&body.body, name));
    let kept = body_constants(db, func);
    assert_eq!(kept.get(before), Some(&C::Int(1)));
    assert_eq!(kept.get(after), Some(&C::Int(2)));

    let start = |expr| {
        let ptr = body.source_map.expr_source(expr).unwrap().as_ref().unwrap();
        ptr.start_in_body()
    };
    let at_base = |base| {
        let constants =
            constants_of_file_positioned_body_with(db, func, &body, base, &WrittenFacts);
        [before, after].map(|expr| constants.get(expr).cloned())
    };
    assert_eq!(
        at_base(rowan::TextSize::new(0)),
        [Some(C::Int(1)), Some(C::Int(2))]
    );
    assert_eq!(
        at_base(start(after)),
        [Some(C::Int(1)), Some(C::Int(1))],
        "a base at the last name puts it at the start of the body"
    );
}

/// The constants of a Java body are those of no other language.
#[test]
fn a_body_of_another_language_has_no_java_constants() {
    let mut db = java_db(&[]);
    let (file, _) = db.add_file_at("src/A.kt", "val a = 1\n", Language::Kotlin);
    db.seal_workspace();
    let db = db.db();
    let (func, body) = crate::constant_probe::property(db, file, "a");
    let expr = body.body.body_expr.unwrap();
    assert!(matches!(body.body.exprs[expr], Expr::Literal(_)));
    assert_eq!(body_constants(db, func).get(expr), None);
}
