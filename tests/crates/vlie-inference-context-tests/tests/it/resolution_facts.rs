// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which `switch` statements are enhanced by the type of their selector (JLS
//! 14.11.2), as a finished inference and as the running walk know the type.

use la_arena::RawIdx;
use vlie_hir_queries::Expr;
use vlie_hir_queries::ExprId;
use vlie_hir_queries::ExprTypeMap;
use vlie_hir_queries::InferenceResult;
use vlie_hir_queries::file_functions;
use vlie_hir_queries::function_body;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::resolution_facts::switch_is_enhanced_in;
use vlie_name_resolution::ResolutionFacts;
use vlie_salsa::Db;
use vlie_salsa::DeclOrigin;
use vlie_salsa::FqName;
use vlie_salsa::SourceFile;
use vlie_salsa::TestDb;
use vlie_salsa::TypeId;
use vlie_type_model::CaptureBounds;
use vlie_type_model::CaptureSite;
use vlie_type_model::InferTy;
use vlie_type_model::Nullability;
use vlie_type_model::PrimitiveType;
use vlie_type_model::Type;
use vlie_type_model::TypeKind;

use crate::hooks::infer_bodies_with;
use crate::support::context;
use crate::support::context_of;
use crate::support::expr_where;
use crate::support::java;

const SWITCH: &str = "
    class Host { void m() { switch (selector()) { case 1: } } }
    enum Color { RED }
    sealed interface Shape permits Square {}
    record Square() implements Shape {}
    class Box<T> {}";

fn fixture() -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let (file, _) = db.add_java(SWITCH);
    for name in ["Long", "Object", "Integer"] {
        db.add_java(&format!("package java.lang; public class {name} {{}}"));
    }
    db.seal_workspace();
    (db, file)
}

/// The `switch` of the body and its selector.
fn switch<'db>(ctx: &InferenceContext<'db>) -> (ExprId<'db>, ExprId<'db>) {
    let switch = expr_where(ctx, |expr| matches!(expr, Expr::Match { .. }));
    let Expr::Match { scrutinee, .. } = ctx.bwsm.body.exprs[switch] else {
        panic!("the expression is a switch");
    };
    (switch, scrutinee)
}

/// A finished inference that knows the type of `expr` alone.
fn inferred<'db>(expr: ExprId<'db>, ty: Type<'db>) -> InferenceResult<'db> {
    let index = u32::from(expr.into_raw()) as usize;
    let mut slots = vec![None; index + 1];
    slots[index] = Some(ty);
    let mut result = InferenceResult::empty();
    result.expr_types = ExprTypeMap::from_slots(slots);
    result
}

/// The class `name` of `package`, with the origin the workspace gives it.
fn class<'db>(db: &'db dyn Db, package: &str, name: &str) -> Type<'db> {
    let index = vlie_declaration_index::workspace_type_index(db);
    let base = index
        .lookup(package, name)
        .first()
        .copied()
        .unwrap_or_else(|| {
            TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments(package, &[name]),
            )
        });
    let kind = TypeKind::Applied {
        base,
        args: Box::new([]),
        outer: None,
    };
    Type::new(db, kind, Nullability::NotNull)
}

fn capture<'db>(db: &'db dyn Db, upper: Type<'db>) -> Type<'db> {
    let TypeKind::Applied { base, .. } = class(db, "", "Box").kind(db) else {
        panic!("a class type");
    };
    let bounds = CaptureBounds {
        index: 0,
        upper,
        lower: None,
    };
    let site = CaptureSite::Receiver;
    Type::capture_group(db, *base, site, &[bounds], Nullability::Unknown)[0]
}

/// JLS 14.11.2: a statement is enhanced unless its selector has type `char`,
/// `byte`, `short`, `int`, one of their boxes, `String` or an enum type. A
/// type that isn't known enhances nothing.
#[test]
fn a_selector_outside_the_legacy_types_enhances_its_switch() {
    let (db, file) = fixture();
    let db = db.db();
    let mut ctx = context(db, file, 0);
    let (switch, selector) = switch(&ctx);
    let primitive = |kind| Type::new_primitive(db, kind);
    let array = TypeKind::Array(primitive(PrimitiveType::Int));
    let variable = TypeKind::TypeParam {
        owner: TypeId::new(db, DeclOrigin::Error, FqName::from_segments("", &["m"])),
        index: 0,
    };
    for (ty, expected) in [
        (primitive(PrimitiveType::Char), false),
        (primitive(PrimitiveType::Byte), false),
        (primitive(PrimitiveType::Short), false),
        (primitive(PrimitiveType::Int), false),
        (primitive(PrimitiveType::Long), true),
        (primitive(PrimitiveType::Float), true),
        (primitive(PrimitiveType::Double), true),
        (primitive(PrimitiveType::Boolean), true),
        (class(db, "java.lang", "Character"), false),
        (class(db, "java.lang", "Byte"), false),
        (class(db, "java.lang", "Short"), false),
        (class(db, "java.lang", "Integer"), false),
        (class(db, "java.lang", "String"), false),
        (class(db, "java.lang", "Long"), true),
        (class(db, "java.lang", "Object"), true),
        (class(db, "", "Color"), false),
        (class(db, "", "Shape"), true),
        (class(db, "", "Square"), true),
        (Type::new(db, array, Nullability::Unknown), true),
        (class(db, "gone", "Gone"), false),
        (Type::new_error(db), false),
        (Type::new(db, variable, Nullability::Unknown), false),
        (capture(db, class(db, "", "Shape")), true),
        (capture(db, class(db, "java.lang", "String")), false),
        (capture(db, capture(db, class(db, "", "Shape"))), true),
    ] {
        let known = inferred(selector, ty);
        assert_eq!(
            switch_is_enhanced_in(db, ctx.func, switch, &known),
            expected,
            "{ty:?} in a result"
        );
        ctx.in_progress
            .expr_tys
            .insert(selector, InferTy::Resolved(ty));
        assert_eq!(
            ctx.resolution_facts()
                .switch_is_enhanced(db, ctx.func, switch),
            expected,
            "{ty:?} in the walk"
        );
    }
}

#[test]
fn the_walk_reads_a_literal_and_a_variable_as_far_as_they_are_known() {
    let (db, file) = fixture();
    let db = db.db();
    let mut ctx = context(db, file, 0);
    let (switch, selector) = switch(&ctx);
    let open = ctx.table.fresh_var();
    let solved = ctx.table.fresh_var();
    let long = InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Long));
    assert!(ctx.table.unify(db, solved.clone(), long));
    for (ty, expected) in [
        (InferTy::IntLiteral, false),
        (InferTy::LongLiteral, true),
        (InferTy::DoubleLiteral, true),
        (open, false),
        (solved, true),
    ] {
        ctx.in_progress.expr_tys.insert(selector, ty.clone());
        let facts = ctx.resolution_facts();
        assert_eq!(
            facts.switch_is_enhanced(db, ctx.func, switch),
            expected,
            "{ty:?}"
        );
    }
}

#[test]
fn a_switch_is_not_enhanced_before_its_selector_has_a_type() {
    let (db, file) = fixture();
    let db = db.db();
    let ctx = context(db, file, 0);
    let (switch, _) = switch(&ctx);
    let facts = ctx.resolution_facts();
    assert!(!facts.switch_is_enhanced(db, ctx.func, switch));
    let nothing = InferenceResult::empty();
    assert!(!switch_is_enhanced_in(db, ctx.func, switch, &nothing));
}

#[test]
fn only_a_switch_of_the_body_is_enhanced() {
    let (db, file) = fixture();
    let db = db.db();
    let mut ctx = context(db, file, 0);
    let (_, selector) = switch(&ctx);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    ctx.in_progress
        .expr_tys
        .insert(selector, InferTy::Resolved(long));
    let known = inferred(selector, long);
    let count = u32::try_from(ctx.bwsm.body.exprs.len()).expect("a short body");
    let outside = ExprId::from_raw(RawIdx::from_u32(count));
    for other in [selector, outside] {
        let facts = ctx.resolution_facts();
        assert!(!facts.switch_is_enhanced(db, ctx.func, other), "{other:?}");
        assert!(
            !switch_is_enhanced_in(db, ctx.func, other, &known),
            "{other:?}"
        );
    }
}

/// The body of an anonymous class asks the body that creates it, which another
/// inference types.
#[test]
fn a_switch_of_an_enclosing_body_is_read_from_the_inference_of_that_body() {
    let (db, file) = java(
        "class Host { void m() {
             switch (selector()) { case 1: }
             new Object() { void inner() {} };
         } }",
    );
    let db = db.db();
    let outer = context(db, file, 0);
    let (switch, selector) = switch(&outer);
    let inner = file_functions(db, file)
        .into_iter()
        .find(|body| *body != outer.func && body.parent(db) == outer.func)
        .expect("the method of the anonymous class");
    let mut inner = context_of(db, file, inner);
    let facts = inner.resolution_facts();
    assert!(!facts.switch_is_enhanced(db, outer.func, switch));

    infer_bodies_with(|db, body| {
        let body = function_body(db, body);
        let selector = body.body.exprs.iter().find_map(|(_, expr)| match expr {
            Expr::Match { scrutinee, .. } => Some(*scrutinee),
            _ => None,
        });
        let long = Type::new_primitive(db, PrimitiveType::Long);
        selector.map_or_else(InferenceResult::empty, |selector| inferred(selector, long))
    });
    assert!(facts.switch_is_enhanced(db, outer.func, switch));

    // What the walk of the inner body knows under the same number is another
    // expression's type.
    let int = Type::new_primitive(db, PrimitiveType::Int);
    inner
        .in_progress
        .expr_tys
        .insert(selector, InferTy::Resolved(int));
    let facts = inner.resolution_facts();
    assert!(facts.switch_is_enhanced(db, outer.func, switch));
}
