// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A workspace with the collection interfaces of Java and Kotlin, the context
//! of a function in it, types written as text, and what was reported.

use std::ops::Range;

use rowan::TextRange;
use vlie_declaration_index::resolve_type_id_in_view;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId, body_base_offset, file_functions, function_body};
use vlie_inference_context::context::InferenceContext;
use vlie_name_resolution::file_import_map;
use vlie_salsa::{Db, Language, SourceFile, TestDb, TypeId};
use vlie_type_model::{
    InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind, WarningEnhancementOrigin,
};

/// The classes of `java.lang` and `java.util` the tests name.
const JAVA_LIBRARY: [&str; 12] = [
    "package java.lang; public class Object { public String toString() { return null; } }",
    "package java.lang; public interface Iterable<T> { java.util.Iterator<T> iterator(); }",
    "package java.util; public interface Iterator<E> { boolean hasNext(); E next(); \
     default void remove() {} default void forEachRemaining(Object action) {} }",
    "package java.util; public interface ListIterator<E> extends Iterator<E> { E previous(); \
     void set(E e); }",
    "package java.util; public interface Collection<E> extends Iterable<E> { int size(); \
     boolean add(E e); boolean remove(Object o); Object stream(); void clear(); }",
    "package java.util; public interface List<E> extends Collection<E> { E get(int index); \
     void add(int index, E e); E set(int index, E e); E remove(int index); \
     default void addFirst(E e) {} default void sort(Object c) {} }",
    "package java.util; public interface Set<E> extends Collection<E> {}",
    "package java.util; public interface Map<K, V> { V get(Object key); V put(K key, V value); \
     default V getOrDefault(Object key, V other) { return other; } \
     default void replaceAll(Object f) {} }",
    "package java.util; public class ArrayList<E> implements List<E> {}",
    "package java.lang; public class Thread {}",
    "package lib; public interface Source { String get(); }",
    "package lib; public interface Sink { void put(String value); }",
];

/// The declarations of `kotlin` and `kotlin.collections` the tests name.
pub const KOTLIN_LIBRARY: [&str; 3] = [
    "package kotlin
     open class Any { open fun toString(): String = \"\"; open fun hashCode(): Int = 0
         open fun equals(other: Any?): Boolean = false }
     interface CharSequence { val length: Int }
     class String : CharSequence { override val length: Int get() = 0 }
     open class Number
     class Int : Number() { operator fun plus(other: Int): Int = other }
     class Boolean { operator fun not(): Boolean = this }
     class Array<T>
     object Unit",
    "package kotlin.collections
     interface Iterator<out T> { operator fun next(): T; operator fun hasNext(): Boolean }
     interface ListIterator<out T> : Iterator<T> { fun previous(): T }
     interface Iterable<out T> { operator fun iterator(): Iterator<T> }
     interface Collection<out E> : Iterable<E> { val size: Int; fun isEmpty(): Boolean
         operator fun contains(element: E): Boolean }
     interface List<out E> : Collection<E> { operator fun get(index: Int): E
         fun listIterator(): ListIterator<E>; fun listIterator(index: Int): ListIterator<E>
         fun subList(fromIndex: Int, toIndex: Int): List<E> }
     interface Set<out E> : Collection<E>
     interface Map<K, out V> { val size: Int; operator fun get(key: K): V? }",
    "package kotlin.collections
     interface MutableIterator<out T> : Iterator<T> { fun remove() }
     interface MutableListIterator<T> : ListIterator<T>, MutableIterator<T> { fun set(e: T) }
     interface MutableIterable<out T> : Iterable<T>
     interface MutableCollection<E> : Collection<E>, MutableIterable<E> {
         fun add(element: E): Boolean }
     interface MutableList<E> : List<E>, MutableCollection<E> {
         fun add(index: Int, element: E); fun removeAt(index: Int): E }
     interface MutableSet<E> : Set<E>, MutableCollection<E>
     interface MutableMap<K, V> : Map<K, V> { fun put(key: K, value: V): V? }",
];

/// A sealed workspace whose last file holds the function under test, `test`.
pub struct Code {
    pub db: TestDb,
    pub file: SourceFile,
    java: bool,
}

impl Code {
    /// The Kotlin file `source` and the library classes.
    pub fn kotlin(source: &str) -> Self {
        Self::with_files(&KOTLIN_LIBRARY, source)
    }

    /// The Kotlin files `files` and the Java library before the one `source`.
    pub fn with_files(files: &[&str], source: &str) -> Self {
        let mut db = TestDb::new();
        for class in JAVA_LIBRARY {
            db.add_java(class);
        }
        for file in files {
            db.add_kotlin(file);
        }
        let (file, _) = db.add_kotlin(source);
        db.seal_workspace();
        Self {
            db,
            file,
            java: false,
        }
    }

    /// The Java file `source` and the library classes.
    pub fn java(source: &str) -> Self {
        let mut db = TestDb::new();
        for class in JAVA_LIBRARY {
            db.add_java(class);
        }
        for file in KOTLIN_LIBRARY {
            db.add_kotlin(file);
        }
        let (file, _) = db.add_file_lang(source, Language::Java);
        db.seal_workspace();
        Self {
            db,
            file,
            java: true,
        }
    }

    /// A fresh context of the last function of the file that has a body with
    /// an expression and isn't declared in another one: the first in Java,
    /// where the constructor a class is given comes last.
    pub fn context(&self) -> InferenceContext<'_> {
        let db = self.db.db();
        let function = file_functions(db, self.file)
            .into_iter()
            .filter(|function| function.inner(db).is_empty())
            .filter(|&function| !function_body(db, function).body.exprs.is_empty())
            .reduce(|first, last| if self.java { first } else { last })
            .expect("a function");
        InferenceContext::new(
            db,
            function,
            function_body(db, function),
            file_import_map(db, self.file),
        )
    }
}

/// The type `text` writes, as the function of `ctx` reads its classes.
///
/// A class is named as in Kotlin, or `j.List` for `java.util.List`. After its
/// arguments `?` makes it nullable and `!` a platform type. In front of it
/// `@Nullable`, `@NotNull` and `@Unmodifiable` give the platform type the
/// enhancement such an annotation has in `warn` mode, and `arg` the one an
/// explicit nullable type argument has. `error` is a type that didn't resolve
/// and `var` an open variable of a call.
pub fn ty<'db>(ctx: &InferenceContext<'db>, text: &str) -> Type<'db> {
    let db = ctx.db;
    let text = text.trim();
    let origin = |explicit: bool| match explicit {
        true => WarningEnhancementOrigin::ExplicitTypeArgument,
        false => WarningEnhancementOrigin::JavaAnnotation,
    };
    let (marks, rest) = marks(text);
    if !marks.is_empty() {
        let base = ty(ctx, &format!("{rest}!"));
        let read_only = marks.contains(&"@Unmodifiable");
        let mut enhanced = match read_only {
            true => {
                let name = rest
                    .strip_prefix("j.")
                    .or_else(|| rest.strip_prefix("Mutable"));
                ty(ctx, &format!("{}!", name.unwrap_or(rest)))
            }
            false => base,
        };
        if marks.contains(&"@Nullable") || marks.contains(&"arg") {
            enhanced = at(db, enhanced, Nullability::Nullable);
        } else if marks.contains(&"@NotNull") {
            enhanced = at(db, enhanced, Nullability::NotNull);
        }
        return base.with_warning_enhancement(db, enhanced, origin(marks.contains(&"arg")));
    }
    if let Some(inner) = text.strip_suffix('?') {
        return at(db, ty(ctx, inner), Nullability::Nullable);
    }
    if let Some(inner) = text.strip_suffix('!') {
        return at(db, ty(ctx, inner), Nullability::Unknown);
    }
    if let Some(inner) = text
        .strip_prefix('(')
        .and_then(|text| text.strip_suffix(')'))
    {
        return ty(ctx, inner);
    }
    if text == "error" {
        return Type::new_error(db);
    }
    if text == "var" {
        let variable = TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::Invocation,
        };
        return Type::new(db, variable, Nullability::NotNull);
    }
    if text == "Nothing" {
        return Type::new_never(db, Nullability::NotNull);
    }
    if let Some(ret) = text.strip_prefix("() -> ") {
        let function = TypeKind::Function {
            receiver: None,
            params: Box::default(),
            ret: ty(ctx, ret),
            suspend: false,
        };
        return Type::new(db, function, Nullability::NotNull);
    }
    let (name, args) = match text.split_once('<') {
        Some((name, args)) => (name, args.strip_suffix('>').expect("a closing `>`")),
        None => (text, ""),
    };
    let kind = TypeKind::Applied {
        base: class(ctx, name),
        args: arguments(args)
            .into_iter()
            .map(|arg| match arg.trim().split_once(' ') {
                Some(("in", bound)) => TypeArg::Contravariant(ty(ctx, bound)),
                Some(("out", bound)) => TypeArg::Covariant(ty(ctx, bound)),
                _ => TypeArg::Invariant(ty(ctx, arg)),
            })
            .collect(),
        outer: None,
    };
    Type::new(db, kind, Nullability::NotNull)
}

/// The marks in front of the type `text`, and the type.
fn marks(mut text: &str) -> (Vec<&str>, &str) {
    let mut marks = Vec::new();
    while let Some((mark, rest)) = text.split_once(' ')
        && (mark.starts_with('@') || mark == "arg")
    {
        marks.push(mark);
        text = rest;
    }
    (marks, text)
}

/// The arguments in `text`, split at the commas outside of angle brackets.
fn arguments(text: &str) -> Vec<&str> {
    let mut depth = 0_i32;
    text.split(|c: char| {
        depth += i32::from(c == '<') - i32::from(c == '>');
        c == ',' && depth == 0
    })
    .filter(|arg| !arg.is_empty())
    .collect()
}

/// `ty` with `nullability` at its top, without an enhancement.
fn at<'db>(db: &'db dyn Db, ty: Type<'db>, nullability: Nullability) -> Type<'db> {
    Type::new(db, ty.kind(db).clone(), nullability)
}

/// The class `name`, `j.` in front of it for one of `java.util`.
pub fn class<'db>(ctx: &InferenceContext<'db>, name: &str) -> TypeId<'db> {
    let found = |package, name| resolve_type_id_in_view(ctx.db, ctx.view, package, name);
    match name.rsplit_once('.') {
        Some(("j", "Iterable")) => found("java.lang", "Iterable"),
        Some(("j", name)) => found("java.util", name),
        Some((package, name)) => found(package, name),
        None => ["kotlin", "kotlin.collections", "java.lang", ""]
            .into_iter()
            .find_map(|package| found(package, name)),
    }
    .unwrap_or_else(|| panic!("no class `{name}`"))
}

/// The class of the top-level declarations of `file`.
pub fn facade<'db>(ctx: &InferenceContext<'db>, file: SourceFile) -> TypeId<'db> {
    let path = file.path(ctx.db);
    let stem = path
        .rsplit('/')
        .next()
        .and_then(|name| name.strip_suffix(".kt"));
    let source = file.content(ctx.db);
    let package = source
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("package "));
    class(
        ctx,
        &format!(
            "{}.{}Kt",
            package.unwrap_or_default().trim(),
            stem.expect("a Kotlin file")
        ),
    )
}

/// What was reported in the function of `ctx`: each kind with the source it
/// stands at and its arguments.
pub fn reported(ctx: &InferenceContext<'_>) -> Vec<String> {
    (ctx.in_progress.diagnostics.iter())
        .map(|diagnostic| {
            let at = written(ctx, diagnostic.range);
            let args = diagnostic.args.join(" / ");
            format!("{} `{at}` {args}", short(diagnostic.kind))
        })
        .collect()
}

fn short(kind: DiagnosticKind) -> &'static str {
    match kind {
        DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations => "type",
        DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations => "null",
        DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations => "mutability",
        DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava => "argument",
        other => other.code(),
    }
}

/// The source at `range`, which counts from the start of the function.
fn written<'db>(ctx: &InferenceContext<'db>, range: TextRange) -> &'db str {
    let file = ctx.func.file(ctx.db);
    let source = ctx.db.lookup_file(file).expect("its file").content(ctx.db);
    source[Range::<usize>::from(range + body_base_offset(ctx.db, ctx.func))].trim()
}

/// The body's expression written `source`, the outermost when several are.
pub fn expr<'db>(ctx: &InferenceContext<'db>, source: &str) -> ExprId<'db> {
    (ctx.bwsm.body.exprs.iter())
        .map(|(expr, _)| expr)
        .rfind(|&expr| written(ctx, ctx.expr_range(expr)) == source)
        .unwrap_or_else(|| panic!("no expression `{source}`"))
}

/// The outermost function literal of the body.
pub fn literal<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    (ctx.bwsm.body.exprs.iter())
        .filter(|(_, expr)| matches!(expr, Expr::Lambda { .. }))
        .map(|(literal, _)| literal)
        .max_by_key(|&literal| ctx.expr_range(literal).len())
        .expect("a function literal")
}

/// The source of each of `exprs`.
pub fn sources<'db>(ctx: &InferenceContext<'db>, exprs: &[ExprId<'db>]) -> Vec<&'db str> {
    (exprs.iter())
        .map(|&expr| written(ctx, ctx.expr_range(expr)))
        .collect()
}
