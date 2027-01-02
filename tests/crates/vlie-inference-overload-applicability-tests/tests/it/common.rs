// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared in-memory fixtures and builders for `vlie-inference-overload-applicability` unit tests.

use smol_str::SmolStr;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, function_body};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, CandidateResult, OwnTypeParams, TypeArgFit};
use vlie_name_resolution::ResolvedName;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

/// Minimal Java `java.lang` and `java.util` stubs for overload and inference tests.
pub fn add_java_lang_stubs(db: &mut TestDb) {
    db.add_java(
        "package java.lang;\n\
         public class Object {\n\
             public String toString() { return null; }\n\
             public boolean equals(Object o) { return false; }\n\
             public int hashCode() { return 0; }\n\
             public final Class<?> getClass() { return null; }\n\
         }\n\
         public final class Class<T> extends Object {}\n\
         public interface CharSequence {}\n\
         public interface Comparable<T> { int compareTo(T o); }\n\
         public final class String extends Object implements CharSequence, Comparable<String> {\n\
             public int compareTo(String o) { return 0; }\n\
             public int length() { return 0; }\n\
             public static String valueOf(int i) { return null; }\n\
             public static String valueOf(Object o) { return null; }\n\
         }\n\
         public abstract class Number extends Object {}\n\
         public final class Integer extends Number implements Comparable<Integer> {\n\
             public int compareTo(Integer o) { return 0; }\n\
         }\n\
         public final class Long extends Number {}\n\
         public final class Double extends Number {}\n\
         public final class Float extends Number {}\n\
         public final class Short extends Number {}\n\
         public final class Byte extends Number {}\n\
         public final class Character extends Object {}\n\
         public final class Boolean extends Object {}\n\
         public interface Runnable { void run(); }\n\
         public class Throwable {}\n\
         public class Exception extends Throwable {}\n\
         public class RuntimeException extends Exception {}\n",
    );
    db.add_java(
        "package java.util;\n\
         public interface Collection<E> { int size(); }\n\
         public interface List<E> extends Collection<E> { E get(int i); boolean add(E e); }\n\
         public interface Set<E> extends Collection<E> {}\n\
         public class ArrayList<E> implements List<E> {\n\
             public ArrayList() {}\n\
             public ArrayList(int cap) {}\n\
             public int size() { return 0; }\n\
             public E get(int i) { return null; }\n\
             public boolean add(E e) { return true; }\n\
         }\n",
    );
}

/// Minimal Kotlin stdlib stubs for extension, receiver, and constraint tests.
pub fn add_kotlin_stdlib_stubs(db: &mut TestDb) {
    db.add_kotlin(
        "package kotlin\n\
         open class Any\n\
         class Unit\n\
         class Nothing\n\
         class Boolean : Any()\n\
         class Byte : Any()\n\
         class Short : Any()\n\
         class Int : Any()\n\
         class Long : Any()\n\
         class Float : Any()\n\
         class Double : Any()\n\
         class Char : Any()\n\
         class String : Any()\n\
         class Array<T> : Any()\n\
         interface Function<out R>\n\
         interface Function0<out R> : Function<R> { operator fun invoke(): R }\n\
         interface Function1<in P1, out R> : Function<R> { operator fun invoke(p1: P1): R }\n\
         interface Function2<in P1, in P2, out R> : Function<R> { operator fun invoke(p1: P1, p2: P2): R }\n",
    );
    db.add_kotlin(
        "package kotlin.reflect\n\
         interface KCallable<out R>\n\
         interface KFunction<out R> : KCallable<R>, kotlin.Function<R>\n\
         interface KFunction0<out R> : KFunction<R>, kotlin.Function0<R>\n\
         interface KFunction1<in P1, out R> : KFunction<R>, kotlin.Function1<P1, R>\n\
         interface KProperty<out V> : KCallable<V>\n\
         interface KProperty0<out V> : KProperty<V>\n\
         interface KProperty1<T, out V> : KProperty<V>\n",
    );
}

/// Constructs an [`InferenceContext`] for the given top-level item and member index.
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

/// Builds an applied class type `base<args...>` with the given nullability.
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

/// Builds a primitive type.
pub fn prim_ty<'db>(db: &'db dyn Db, prim: PrimitiveType) -> Type<'db> {
    Type::new(db, TypeKind::Primitive(prim), Nullability::NotNull)
}

/// Builds a Java `void` / `TypeKind::Unit` type.
pub fn unit_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new(db, TypeKind::Unit, Nullability::NotNull)
}

/// Builds an array type `elem[]`.
pub fn array_ty<'db>(db: &'db dyn Db, elem: Type<'db>) -> Type<'db> {
    Type::new(db, TypeKind::Array(elem), Nullability::Unknown)
}

/// Resolves a class by package and name or panics.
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

/// Finds all expressions matching `predicate` sorted by source start offset.
pub fn find_all_exprs_sorted<'db>(
    ctx: &InferenceContext<'db>,
    predicate: impl Fn(&Expr<'db>) -> bool,
) -> Vec<ExprId<'db>> {
    let mut found: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| predicate(expr).then_some(id))
        .collect();
    found.sort_by_key(|&id| ctx.expr_diagnostic_range(id).start());
    found
}

/// Finds the member index of the first member named `method_name` on `owner`.
pub fn member_index_named<'db>(db: &'db dyn Db, owner: TypeId<'db>, method_name: &str) -> u32 {
    let decl = vlie_declaration_index::type_decl(db, owner);
    decl.members(db)
        .iter()
        .find(|m| m.name.as_str() == method_name)
        .map(|m| m.member_index)
        .unwrap_or_else(|| panic!("expected member `{method_name}` on `{owner:?}`"))
}

/// Finds all member indices named `method_name` on `owner`.
pub fn member_indices_named<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<u32> {
    let decl = vlie_declaration_index::type_decl(db, owner);
    decl.members(db)
        .iter()
        .filter(|m| m.name.as_str() == method_name)
        .map(|m| m.member_index)
        .collect()
}

/// Builds a non-generic [`Candidate`] with sensible defaults.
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

/// Builds an [`OwnTypeParams`] record for testing generic candidates and extensions.
pub fn make_own_type_params<'db>(
    owner: TypeId<'db>,
    names: &[&str],
    bounds: Vec<Vec<Type<'db>>>,
) -> OwnTypeParams<'db> {
    OwnTypeParams {
        owner,
        names: names.iter().map(|n| SmolStr::new(*n)).collect(),
        bounds,
        rigid_params: None,
    }
}
