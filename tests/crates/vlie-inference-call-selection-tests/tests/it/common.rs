// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared in-memory fixtures and builders for `vlie-inference-call-selection` unit tests.

use smol_str::SmolStr;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, InnerClass, ParameterlessLambda, function_body};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::expression_walk::ExprWalk;
use vlie_inference_context::state::{
    CallCandidates, Candidate, CandidateResult, OwnTypeParams, TypeArgFit,
};
use vlie_inference_flow_facts::NarrowingVec;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::import_map::file_import_map;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

/// Minimal [`ExprWalk`] substitute for isolated unit tests.
#[derive(Copy, Clone)]
pub struct StubWalk;

impl<'db> ExprWalk<'db> for StubWalk {
    fn infer_expr(_ctx: &mut InferenceContext<'db>, _root: ExprId<'db>) -> InferTy<'db> {
        unreachable!("StubWalk::infer_expr should not be called")
    }

    fn walk_body(_ctx: &mut InferenceContext<'db>) {
        unreachable!("StubWalk::walk_body should not be called")
    }

    fn retype_poly_argument_in_place(
        _ctx: &mut InferenceContext<'db>,
        _arg_id: ExprId<'db>,
        _target: Type<'db>,
    ) -> Option<Type<'db>> {
        None
    }

    fn post_call_args(_ctx: &mut InferenceContext<'db>, _expr_id: ExprId<'db>) {}

    fn infer_operator_call(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: ExprId<'db>,
        _convention: ConventionName,
        _args: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        None
    }

    fn infer_kotlin_callable_ref(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: Option<ExprId<'db>>,
        _type_ref: Option<&TypeRef>,
        _method_name: &str,
    ) -> InferTy<'db> {
        unreachable!("StubWalk::infer_kotlin_callable_ref should not be called")
    }

    fn record_implicit_it_at_class(
        _ctx: &mut InferenceContext<'db>,
        _class: InnerClass,
    ) -> Option<ParameterlessLambda<'db>> {
        None
    }

    fn most_specific_extension_property(
        _ctx: &InferenceContext<'db>,
        names: &[ResolvedName<'db>],
        _dispatch: Option<Type<'db>>,
        _receiver: Type<'db>,
    ) -> Option<ResolvedName<'db>> {
        names.first().cloned()
    }

    fn operator_callback_candidates(
        _ctx: &InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _method_name: &str,
        _args: &[ExprId<'db>],
        _operand: ExprId<'db>,
        _receiver: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        unreachable!("StubWalk::operator_callback_candidates should not be called")
    }

    fn narrowings_of(
        _ctx: &InferenceContext<'db>,
        _condition: ExprId<'db>,
    ) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
        (NarrowingVec::new(), NarrowingVec::new())
    }
}

/// Minimal Java standard library stubs.
pub fn add_java_lang_stubs(db: &mut TestDb) {
    db.add_java(
        "package java.lang;\n\
         public class Object {\n\
             public String toString() { return null; }\n\
             public boolean equals(Object o) { return false; }\n\
             public int hashCode() { return 0; }\n\
         }\n\
         public interface CharSequence { int length(); }\n\
         public interface Comparable<T> { int compareTo(T o); }\n\
         public final class String extends Object implements CharSequence, Comparable<String> {\n\
             public String() {}\n\
             public String(String s) {}\n\
             public int compareTo(String o) { return 0; }\n\
             public int length() { return 0; }\n\
         }\n\
         public abstract class Number extends Object {}\n\
         public final class Integer extends Number implements Comparable<Integer> {\n\
             public int compareTo(Integer o) { return 0; }\n\
         }\n\
         public final class Long extends Number {}\n\
         public final class Double extends Number {}\n\
         public final class Boolean extends Object {}\n\
         public interface Runnable { void run(); }\n\
         public class Throwable {}\n\
         public class Exception extends Throwable {}\n\
         public class RuntimeException extends Exception {}\n",
    );
    db.add_java(
        "package java.util;\n\
         public interface Collection<E> { int size(); boolean add(E e); }\n\
         public interface List<E> extends Collection<E> { E get(int i); E set(int i, E e); }\n\
         public interface Map<K, V> { V get(Object k); V put(K k, V v); int size(); default V getOrDefault(Object k, V d) { return d; } }\n\
         public class ArrayList<E> implements List<E> {\n\
             public ArrayList() {}\n\
             public ArrayList(int cap) {}\n\
             public int size() { return 0; }\n\
             public boolean add(E e) { return true; }\n\
             public E get(int i) { return null; }\n\
             public E set(int i, E e) { return null; }\n\
         }\n",
    );
    db.add_java(
        "package java.util.function;\n\
         @FunctionalInterface public interface Supplier<T> { T get(); }\n\
         @FunctionalInterface public interface Consumer<T> { void accept(T t); }\n\
         @FunctionalInterface public interface Function<T, R> { R apply(T t); }\n\
         @FunctionalInterface public interface BiFunction<T, U, R> { R apply(T t, U u); }\n",
    );
}

/// Minimal Kotlin stdlib stubs.
pub fn add_kotlin_stdlib_stubs(db: &mut TestDb) {
    db.add_kotlin(
        "package kotlin\n\
         open class Any {\n\
             open fun equals(other: Any?): Boolean = false\n\
             open fun hashCode(): Int = 0\n\
             open fun toString(): String = \"\"\n\
         }\n\
         class Unit\n\
         class Nothing\n\
         class Boolean : Any()\n\
         abstract class Number : Any()\n\
         class Byte : Number()\n\
         class Short : Number()\n\
         class Int : Number()\n\
         class Long : Number()\n\
         class Float : Number()\n\
         class Double : Number()\n\
         class Char : Any()\n\
         class String : Any(), java.lang.CharSequence { val length: Int = 0 }\n\
         class Array<T> : Any() { val size: Int = 0 }\n\
         enum class DeprecationLevel { WARNING, ERROR, HIDDEN }\n\
         annotation class Deprecated(val message: String, val level: DeprecationLevel = DeprecationLevel.WARNING)\n\
         annotation class SinceKotlin(val version: String)\n\
         interface Function<out R>\n\
         interface Function0<out R> : Function<R> { operator fun invoke(): R }\n\
         interface Function1<in P1, out R> : Function<R> { operator fun invoke(p1: P1): R }\n\
         interface Function2<in P1, in P2, out R> : Function<R> { operator fun invoke(p1: P1, p2: P2): R }\n",
    );
    db.add_kotlin(
        "package kotlin.collections\n\
         interface Collection<out E> { val size: Int }\n\
         interface MutableCollection<E> : Collection<E> { fun add(element: E): Boolean }\n\
         interface List<out E> : Collection<E> { operator fun get(index: Int): E }\n\
         interface MutableList<E> : List<E>, MutableCollection<E> { operator fun set(index: Int, element: E): E }\n\
         interface Map<K, out V> { val size: Int; operator fun get(key: K): V? }\n\
         interface MutableMap<K, V> : Map<K, V> { fun put(key: K, value: V): V? }\n",
    );
    db.add_kotlin(
        "package kotlin.reflect\n\
         interface KProperty<out V>\n\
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

/// Builds an array type `elem[]`.
pub fn array_ty<'db>(db: &'db dyn Db, elem: Type<'db>) -> Type<'db> {
    Type::new(db, TypeKind::Array(elem), Nullability::Unknown)
}

/// Builds a function type `(params) -> ret` with optional receiver and suspend flag.
pub fn fn_ty<'db>(
    db: &'db dyn Db,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
    ret: Type<'db>,
    suspend: bool,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Function {
            receiver,
            params: params.into(),
            ret,
            suspend,
        },
        Nullability::NotNull,
    )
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

/// Builds an [`OwnTypeParams`] record for testing generic candidates.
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
