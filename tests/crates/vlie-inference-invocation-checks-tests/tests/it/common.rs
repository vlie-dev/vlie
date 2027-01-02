// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared in-memory fixtures and builders for `vlie-inference-invocation-checks` unit tests.

use smol_str::SmolStr;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, function_body};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, CandidateResult, TypeArgFit};
use vlie_name_resolution::ResolvedName;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

/// Minimal Java `java.lang` declarations needed for subtype, array, and AutoCloseable checks.
pub fn add_java_lang_stubs(db: &mut TestDb) {
    db.add_java(
        "package java.lang;\n\
         public class Object { public String toString() { return null; } }\n\
         public final class String extends Object {}\n\
         public class Number extends Object {}\n\
         public final class Integer extends Number {}\n\
         public final class Long extends Number {}\n\
         public final class Double extends Number {}\n\
         public final class Boolean extends Object {}\n\
         public final class Character extends Object {}\n\
         public final class Byte extends Number {}\n\
         public final class Short extends Number {}\n\
         public interface CharSequence {}\n\
         public interface AutoCloseable { void close() throws Exception; }\n\
         public class Throwable {}\n\
         public class Exception extends Throwable {}\n\
         public class RuntimeException extends Exception {}\n",
    );
}

/// Minimal Kotlin stdlib declarations needed for Kotlin nullability and SAM tests.
pub fn add_kotlin_stdlib_stubs(db: &mut TestDb) {
    db.add_kotlin(
        "package kotlin\n\
         open class Any\n\
         class Unit\n\
         class Nothing\n\
         class Boolean : Any()\n\
         class Int : Any()\n\
         class Long : Any()\n\
         class String : Any()\n\
         class Array<T> : Any()\n\
         interface Function<out R>\n\
         interface Function0<out R> : Function<R> { operator fun invoke(): R }\n\
         interface Function1<in P1, out R> : Function<R> { operator fun invoke(p1: P1): R }\n\
         enum class DeprecationLevel { WARNING, ERROR, HIDDEN }\n\
         annotation class Deprecated(val message: String, val level: DeprecationLevel = DeprecationLevel.WARNING)\n",
    );
}

/// Constructs an [`InferenceContext`] for the given top-level type and member index.
pub fn context_for<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    top_level: u32,
    member_index: u32,
) -> InferenceContext<'db> {
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        ItemLoc::top_level(top_level),
        member_index,
    );
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

/// Builds a non-generic applied class type `base<args...>` with the given nullability.
pub fn applied_ty<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer: None,
        },
        nullability,
    )
}

/// Resolves a class by package and simple/nested name or panics with context.
pub fn resolve_class<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id(db, pkg, name)
        .unwrap_or_else(|| panic!("expected class `{pkg}.{name}`"))
}

/// Finds the first expression in `ctx`'s body matching `predicate`.
pub fn find_expr<'db>(
    ctx: &InferenceContext<'db>,
    predicate: impl Fn(&Expr<'db>) -> bool,
) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| predicate(expr).then_some(id))
        .expect("expected matching expression in body")
}

/// Finds all expressions in `ctx`'s body matching `predicate`, in arena order.
pub fn find_all_exprs<'db>(
    ctx: &InferenceContext<'db>,
    predicate: impl Fn(&Expr<'db>) -> bool,
) -> Vec<ExprId<'db>> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| predicate(expr).then_some(id))
        .collect()
}

/// Builds a basic [`Candidate`] for testing `invocation_checks` helpers.
pub fn make_candidate<'db>(
    name: ResolvedName<'db>,
    method_name: &str,
    params: Vec<Type<'db>>,
    ret: Type<'db>,
) -> Candidate<'db> {
    Candidate {
        name,
        method_name: SmolStr::new(method_name),
        type_params: None,
        params,
        kotlin_mapping: None,
        result: CandidateResult::declared(ret),
        varargs: false,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: TypeArgFit::Fits,
        dispatch: None,
        called_on: None,
        extended: None,
    }
}

/// Finds the member index of a method named `method_name` on `owner`.
pub fn member_index_named<'db>(db: &'db dyn Db, owner: TypeId<'db>, method_name: &str) -> u32 {
    let decl = vlie_declaration_index::type_decl(db, owner);
    decl.members(db)
        .iter()
        .find(|m| m.name.as_str() == method_name)
        .map(|m| m.member_index)
        .unwrap_or_else(|| panic!("expected member `{method_name}` on `{owner:?}`"))
}
