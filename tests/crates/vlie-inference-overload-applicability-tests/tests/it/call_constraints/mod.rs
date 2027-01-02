// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Comprehensive unit tests for `vlie_inference_overload_applicability::call_constraints`.

use vlie_hir_queries::ExprId;
use vlie_inference_constraints::{CompletionMode, KotlinCompletionMode};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_overload_applicability::call_constraints::{Exceptions, NestedCall, Problem};
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{CaptureSite, Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, member_index_named,
    resolve_class,
};

mod argument_pairs_and_modes;
mod closing_and_denotability;
mod java_exceptions_and_callbacks;
mod java_f_bounds_and_captures;
mod java_nested_and_eager;
mod java_solving_and_retry;
mod kotlin_functional_and_suspend;
mod kotlin_solving_and_modes;

/// Creates a Java [`TestDb`] populated with `java.lang`, `java.util`,
/// `java.io`, `java.sql`, `java.util.function`, and reusable test types,
/// returning the database and the `test.Main` source file.
pub(super) fn java_db() -> (TestDb, SourceFile) {
    let mut db = TestDb::default();
    add_java_lang_stubs(&mut db);
    db.add_java(
        "package java.io;\n\
         public class IOException extends Exception {}\n\
         public class FileNotFoundException extends IOException {}\n",
    );
    db.add_java(
        "package java.sql;\n\
         public class SQLException extends Exception {}\n",
    );
    db.add_java(
        "package java.util.function;\n\
         public interface Function<T, R> { R apply(T t); }\n\
         public interface BiFunction<T, U, R> { R apply(T t, U u); }\n\
         public interface Supplier<T> { T get(); }\n\
         public interface Consumer<T> { void accept(T t); }\n\
         public interface Predicate<T> { boolean test(T t); }\n",
    );
    db.add_java(
        "package test;\n\
         import java.io.IOException;\n\
         import java.util.Collection;\n\
         public class Box<T> { public T value; }\n\
         public class Pair<A, B> { public A first; public B second; }\n\
         public class BoundedNumBox<N extends Number> { public N value; }\n\
         public class SelfBuilder<B extends SelfBuilder<B>> {}\n\
         public class RawSub<X> extends Box<String> {}\n\
         public interface TagA {}\n\
         public interface TagB {}\n\
         public class BothTags implements TagA, TagB {}\n\
         public class OtherBothTags implements TagA, TagB {}\n\
         public class Outer<X> { public class Inner<Y> {} }\n\
         public interface ThrowingSupplier<T, E extends Throwable> { T get() throws E; }\n\
         public interface ThrowingFunction<T, R, E extends Throwable> { R apply(T t) throws E; }\n\
         public interface DualThrowing<E extends Throwable> { void run() throws IOException, E; }\n\
         public interface MultiAbstract<T> { T first(T x); T second(T x); }\n\
         public class Helper {\n\
             public <T> T id(T x) { return x; }\n\
             public <A, B> Pair<A, B> pair(A a, B b) { return null; }\n\
             public <R extends Collection<V>, V> R collect(R r) { return r; }\n\
         }\n",
    );
    let (main_sf, _) = db.add_java(
        "package test;\n\
         public class Main {\n\
             void run() {\n\
                 int e0 = 0;\n\
                 int e1 = 1;\n\
                 int e2 = 2;\n\
                 int e3 = 3;\n\
                 int e4 = 4;\n\
                 int e5 = 5;\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    (db, main_sf)
}

/// Builds an [`InferenceContext`] for `test.Main.run` in a Java [`TestDb`].
pub(super) fn java_ctx<'db>(db: &'db dyn Db, main_sf: SourceFile) -> InferenceContext<'db> {
    let main_cls = resolve_class(db, "test", "Main");
    let run_idx = member_index_named(db, main_cls, "run");
    context_for(db, main_sf, 0, run_idx)
}

/// Creates a Kotlin [`TestDb`] populated with `kotlin`, `kotlin.coroutines`,
/// `kotlin.internal`, `kotlin.collections`, `kotlin.reflect`, SAM interfaces,
/// `FunctionN` subclasses, and `reified`/`@OnlyInputTypes` generic methods.
pub(super) fn kotlin_db() -> (TestDb, SourceFile) {
    let mut db = TestDb::default();
    add_kotlin_stdlib_stubs(&mut db);
    db.add_kotlin(
        "package kotlin.coroutines\n\
         interface SuspendFunction0<out R> : kotlin.Function<R>\n\
         interface SuspendFunction1<in P1, out R> : kotlin.Function<R>\n\
         interface SuspendFunction2<in P1, in P2, out R> : kotlin.Function<R>\n",
    );
    db.add_kotlin(
        "package kotlin.internal\n\
         annotation class OnlyInputTypes\n",
    );
    db.add_kotlin(
        "package kotlin.collections\n\
         interface List<out E>\n\
         interface MutableList<E> : List<E>\n",
    );
    db.add_kotlin(
        "package test\n\
         open class Animal\n\
         class Dog : Animal()\n\
         class Cat : Animal()\n\
         class Box<T>(val value: T)\n\
         class Pair<out A, out B>(val first: A, val second: B)\n\
         class Producer<out T>\n\
         class Consumer<in T>\n\
         class Outer<X> { inner class Inner<Y> }\n\
         fun interface KtSam<T, R> { fun apply(t: T): R }\n\
         fun interface KtExtSam<T, R> { fun T.apply(): R }\n\
         fun interface KtSuspendSam<T, R> { suspend fun apply(t: T): R }\n\
         fun interface KtUnitSam<T> { fun accept(t: T) }\n\
         interface KtPlainIface<T, R> { fun apply(t: T): R }\n\
         class SubFn1 : kotlin.Function1<String, Int> {\n\
             override fun invoke(p1: String): Int = 0\n\
         }\n\
         class GenericFnOwner<F : kotlin.Function1<String, Int>, G : SubFn1, H : F>\n\
         class KtGenericMethods {\n\
             inline fun <reified T> reifiedId(x: T): T = x\n\
             fun <@kotlin.internal.OnlyInputTypes T> onlyInput(a: T, b: T): T = a\n\
             fun <T, R> twoParams(x: T): R = TODO()\n\
         }\n",
    );
    let (main_sf, _) = db.add_kotlin(
        "package test\n\
         class Main {\n\
             fun run() {\n\
                 val e0 = 0\n\
                 val e1 = 1\n\
                 val e2 = 2\n\
                 val e3 = 3\n\
                 val e4 = 4\n\
                 val e5 = 5\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    (db, main_sf)
}

/// Builds an [`InferenceContext`] for `test.Main.run` in a Kotlin [`TestDb`].
pub(super) fn kotlin_ctx<'db>(db: &'db dyn Db, main_sf: SourceFile) -> InferenceContext<'db> {
    let main_cls = resolve_class(db, "test", "Main");
    let run_idx = member_index_named(db, main_cls, "run");
    context_for(db, main_sf, 0, run_idx)
}

/// Returns all expression IDs in `ctx`'s body sorted by source start offset.
pub(super) fn body_exprs<'db>(ctx: &InferenceContext<'db>) -> Vec<ExprId<'db>> {
    let mut ids: Vec<_> = ctx.bwsm.body.exprs.iter().map(|(id, _)| id).collect();
    ids.sort_by_key(|&id| ctx.expr_diagnostic_range(id).start());
    ids
}

/// Builds a bare Java class type (`Nullability::Unknown`).
pub(super) fn jcls<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> Type<'db> {
    let base = resolve_class(db, pkg, name);
    applied_ty(db, base, &[], Nullability::Unknown)
}

/// Builds a parameterized Java class type (`Nullability::Unknown`).
pub(super) fn japp<'db>(
    db: &'db dyn Db,
    pkg: &str,
    name: &str,
    args: &[TypeArg<'db>],
) -> Type<'db> {
    let base = resolve_class(db, pkg, name);
    applied_ty(db, base, args, Nullability::Unknown)
}

/// Builds a bare Kotlin non-null class type (`Nullability::NotNull`).
pub(super) fn kcls<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> Type<'db> {
    let base = resolve_class(db, pkg, name);
    applied_ty(db, base, &[], Nullability::NotNull)
}

/// Builds a parameterized Kotlin non-null class type (`Nullability::NotNull`).
pub(super) fn kapp<'db>(
    db: &'db dyn Db,
    pkg: &str,
    name: &str,
    args: &[TypeArg<'db>],
) -> Type<'db> {
    let base = resolve_class(db, pkg, name);
    applied_ty(db, base, args, Nullability::NotNull)
}

/// Builds a `TypeKind::TypeParam` placeholder owned by `owner` at `index`.
pub(super) fn tparam<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(db, TypeKind::TypeParam { owner, index }, nullability)
}

/// Shorthand for `TypeArg::Invariant`.
pub(super) fn inv<'db>(ty: Type<'db>) -> TypeArg<'db> {
    TypeArg::Invariant(ty)
}

/// Shorthand for `TypeArg::Covariant`.
pub(super) fn cov<'db>(ty: Type<'db>) -> TypeArg<'db> {
    TypeArg::Covariant(ty)
}

/// Shorthand for `TypeArg::Contravariant`.
pub(super) fn contra<'db>(ty: Type<'db>) -> TypeArg<'db> {
    TypeArg::Contravariant(ty)
}

/// Builds a non-suspend `TypeKind::Function` without a receiver.
pub(super) fn fn_ty<'db>(db: &'db dyn Db, params: &[Type<'db>], ret: Type<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: params.into(),
            ret,
            suspend: false,
        },
        Nullability::NotNull,
    )
}

/// Builds a `suspend` `TypeKind::Function` without a receiver.
pub(super) fn suspend_fn_ty<'db>(
    db: &'db dyn Db,
    params: &[Type<'db>],
    ret: Type<'db>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: params.into(),
            ret,
            suspend: true,
        },
        Nullability::NotNull,
    )
}

/// Builds a `TypeKind::Function` with optional receiver and suspend flag.
pub(super) fn ext_fn_ty<'db>(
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

/// Builds a `TypeKind::Intersection` type.
pub(super) fn inter_ty<'db>(
    db: &'db dyn Db,
    parts: &[Type<'db>],
    nullability: Nullability,
) -> Type<'db> {
    Type::new(db, TypeKind::Intersection(parts.into()), nullability)
}

/// Builds a `TypeKind::Flexible` type.
pub(super) fn flex_ty<'db>(db: &'db dyn Db, lower: Type<'db>, upper: Type<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Flexible { lower, upper },
        Nullability::Unknown,
    )
}

/// Builds a non-cyclic `TypeKind::Captured` type with empty siblings.
pub(super) fn cap_ty<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
    site: CaptureSite,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site,
            siblings: Box::new([]),
        },
        nullability,
    )
}

/// Builds a Java `Problem` with `CompletionMode::Full` and empty extras.
pub(super) fn java_problem<'db>(
    owner: TypeId<'db>,
    declared_bounds: Vec<Vec<Type<'db>>>,
    pairs: Vec<(Type<'db>, Type<'db>)>,
    return_target: Option<(Type<'db>, Type<'db>)>,
) -> Problem<'db> {
    Problem {
        call: None,
        owner,
        declared_bounds,
        pairs,
        return_target,
        recorded: Vec::new(),
        exact: Vec::new(),
        mode: CompletionMode::Full,
        exceptions: Exceptions::default(),
    }
}

/// Builds a Kotlin `Problem` with `CompletionMode::Kotlin(Full)` and empty extras.
pub(super) fn kotlin_problem<'db>(
    owner: TypeId<'db>,
    declared_bounds: Vec<Vec<Type<'db>>>,
    pairs: Vec<(Type<'db>, Type<'db>)>,
    return_target: Option<(Type<'db>, Type<'db>)>,
) -> Problem<'db> {
    Problem {
        call: None,
        owner,
        declared_bounds,
        pairs,
        return_target,
        recorded: Vec::new(),
        exact: Vec::new(),
        mode: CompletionMode::Kotlin(KotlinCompletionMode::Full),
        exceptions: Exceptions::default(),
    }
}

/// Builds a [`NestedCall`] with empty `joined`, `throws`, `exact`, `recorded`, and `pending`.
pub(super) fn nested_call<'db>(
    call: ExprId<'db>,
    owner: TypeId<'db>,
    declared_bounds: Vec<Vec<Type<'db>>>,
    pairs: Vec<(Type<'db>, Type<'db>)>,
    ret: Type<'db>,
) -> NestedCall<'db> {
    NestedCall {
        call,
        owner,
        declared_bounds,
        pairs,
        joined: Vec::new(),
        ret,
        throws: Vec::new(),
        exact: Vec::new(),
        recorded: Vec::new(),
        pending: Vec::new(),
    }
}
