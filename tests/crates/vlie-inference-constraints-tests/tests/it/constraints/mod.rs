// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural reduction, one step at a time: a policy here answers each
//! derived constraint itself and records it, so a test sees what one
//! constraint reduces to and nothing else.

use std::cell::RefCell;

use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::constraints::{ReductionOptions, reduce_structural};
use vlie_inference_constraints::{
    Bound, BoundSource, Constraint, InferVar, InferencePolicy, InferenceSession, Reduced, Rel,
    Resolution, StepSet,
};
use vlie_salsa::{Db, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};

mod arrays_and_functions;
mod captures;
mod class_types;
mod containment;
mod intersections;
mod resolution;
mod star_bound_arguments;
mod star_bounds;
mod type_variables;
mod variables;

/// The switches the Java policy sets.
const JAVA: ReductionOptions = ReductionOptions {
    declaration_site_variance: false,
    strict_wildcard_containment: true,
    skip_nested_functional_return: true,
};

/// The switches the Kotlin policy sets.
const KOTLIN: ReductionOptions = ReductionOptions {
    declaration_site_variance: true,
    strict_wildcard_containment: false,
    skip_nested_functional_return: false,
};

/// The two languages' switches, each with the name a failure shows.
const LANGUAGES: [(&str, ReductionOptions); 2] = [("Java", JAVA), ("Kotlin", KOTLIN)];

/// The source of every constraint [`step`] reduces.
const SOURCE: BoundSource = BoundSource::Argument(3);

/// A derived constraint.
type Derived<'db> = (Type<'db>, Rel, Type<'db>);

/// Records each constraint it is asked to reduce, and refuses those a test
/// names.
#[derive(Default)]
struct Recorder<'db> {
    refused: Vec<Derived<'db>>,
    seen: RefCell<Vec<Constraint<'db>>>,
}

impl<'db> InferencePolicy<'db> for Recorder<'db> {
    fn initial_bounds(
        &self,
        _db: &'db dyn Db,
        _var: &InferVar<'db>,
        _declared: &[Type<'db>],
    ) -> Vec<Bound<'db>> {
        Vec::new()
    }

    fn reduce(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        _out: &mut Reduced<'db>,
    ) -> bool {
        self.seen.borrow_mut().push(c);
        !self.refused.contains(&(c.lhs, c.rel, c.rhs))
    }

    fn next_to_fix(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
    ) -> Option<(InferVarId, StepSet)> {
        None
    }

    fn resolve(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        _var: &InferVar<'db>,
        _steps: StepSet,
    ) -> Resolution<'db> {
        Resolution::NoBound
    }

    fn approximate(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        _var: &InferVar<'db>,
        t: Type<'db>,
    ) -> Type<'db> {
        t
    }
}

/// What `lhs rel rhs` reduces to in one step: whether it can hold, and the
/// constraints it asks for. Each of them keeps the source of the first.
fn step<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    options: ReductionOptions,
    (lhs, rel, rhs): Derived<'db>,
) -> (bool, Vec<Derived<'db>>) {
    step_refusing(db, sess, options, (lhs, rel, rhs), &[])
}

/// [`step`], each constraint of `refused` being one that can't hold.
fn step_refusing<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    options: ReductionOptions,
    (lhs, rel, rhs): Derived<'db>,
    refused: &[Derived<'db>],
) -> (bool, Vec<Derived<'db>>) {
    let policy = Recorder {
        refused: refused.to_vec(),
        seen: RefCell::default(),
    };
    let mut out = Reduced::default();
    let constraint = Constraint {
        lhs,
        rhs,
        rel,
        source: SOURCE,
    };
    let mut unchecked = false;
    let holds = reduce_structural(
        &policy,
        db,
        sess,
        constraint,
        options,
        &mut out,
        &mut unchecked,
    );
    assert!(
        out.bounds.is_empty(),
        "only a policy records bounds: {out:?}"
    );
    assert!(!unchecked, "only a policy finds a conversion unchecked");
    let seen = policy.seen.take();
    assert!(seen.iter().all(|c| c.source == SOURCE), "{seen:?}");
    let derived = seen.into_iter().map(|c| (c.lhs, c.rel, c.rhs)).collect();
    (holds, derived)
}

/// A session with one open variable, and the variable's type.
fn open_variable<'db>(db: &'db dyn Db) -> (InferenceSession<'db>, Type<'db>) {
    let mut sess = InferenceSession::new(ClassViewKey::POOL);
    let id = sess.new_var(InferVarFlavour::Invocation);
    let alpha = sess.var_type(db, id);
    (sess, alpha)
}

/// The library classes a reduction knows by name, and a few it doesn't.
const JAVA_LIBRARY: [&str; 4] = [
    "package java.lang;
     public class Object {}
     public interface Cloneable {}
     public interface Runnable {}
     public interface Comparable<T> {}
     public interface Iterable<T> {}
     public class Number {}
     public class Integer extends Number implements Comparable<Integer> {}
     public class String implements Comparable<String> {}",
    "package java.io;
     public interface Serializable {}",
    "package java.util;
     public interface Collection<E> extends Iterable<E> {}
     public interface List<E> extends Collection<E> {}
     public class ArrayList<E> implements List<E> {}",
    "package p;
     public class Box<T> {}
     public class Sub<T> extends Box<T> {}
     public class Tag {}
     public class Leaf extends Box<Tag> {}
     public class Pair<A, B> {}
     public class Broken<T> extends Absent<T> {}",
];

const KOTLIN_LIBRARY: [&str; 2] = [
    "package kotlin.collections
     interface Iterable<out T>
     interface Collection<out E> : Iterable<E>
     interface List<out E> : Collection<E>
     interface MutableList<E> : List<E>",
    "package k
     open class Animal
     class Cat : Animal()
     class Producer<out T>
     class Consumer<in T>
     class Cell<T>",
];

/// A workspace of the library classes and the Java sources `java` and Kotlin
/// sources `kotlin`.
fn workspace(java: &[&str], kotlin: &[&str]) -> TestDb {
    let mut db = TestDb::new();
    for source in JAVA_LIBRARY.iter().chain(java) {
        db.add_java(source);
    }
    for source in KOTLIN_LIBRARY.iter().chain(kotlin) {
        db.add_kotlin(source);
    }
    db.seal_workspace();
    db
}

/// The workspace class `name`, whose package is all in lower case. A nested
/// class follows the one it is in.
fn class<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    let start = name.find(char::is_uppercase).expect("a class name");
    let mut nesting = name[start..].split('.');
    let outermost = nesting.next().expect("a class name");
    let outermost = vlie_declaration_index::workspace_type_index(db)
        .lookup(&name[..start - 1], outermost)
        .first()
        .copied();
    nesting
        .fold(outermost, |class, nested| {
            vlie_declaration_index::declaration_resolver::nested_type_in(
                db,
                ClassViewKey::POOL,
                class?,
                nested,
            )
        })
        .unwrap_or_else(|| panic!("{name} is a class of the workspace"))
}

fn applied<'db>(
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    outer: Option<Type<'db>>,
) -> TypeKind<'db> {
    TypeKind::Applied {
        base,
        args: args.into(),
        outer,
    }
}

fn non_null<'db>(db: &'db dyn Db, kind: TypeKind<'db>) -> Type<'db> {
    Type::new(db, kind, Nullability::NotNull)
}

/// The non-null class type `name<args>`.
fn of<'db>(db: &'db dyn Db, name: &str, args: &[TypeArg<'db>]) -> Type<'db> {
    non_null(db, applied(class(db, name), args, None))
}

/// The non-null class type `name` with no type argument.
fn plain<'db>(db: &'db dyn Db, name: &str) -> Type<'db> {
    of(db, name, &[])
}

/// `name<arg>`, `arg` a type.
fn with<'db>(db: &'db dyn Db, name: &str, arg: Type<'db>) -> Type<'db> {
    of(db, name, &[TypeArg::Invariant(arg)])
}

/// The type variable at `index` of the class `owner`.
fn param<'db>(db: &'db dyn Db, owner: &str, index: u16) -> Type<'db> {
    let owner = class(db, owner);
    non_null(db, TypeKind::TypeParam { owner, index })
}

fn array<'db>(db: &'db dyn Db, element: Type<'db>) -> Type<'db> {
    non_null(db, TypeKind::Array(element))
}

fn int<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_primitive(db, PrimitiveType::Int)
}

/// `(params) -> ret`.
fn function<'db>(db: &'db dyn Db, params: &[Type<'db>], ret: Type<'db>) -> Type<'db> {
    let kind = TypeKind::Function {
        receiver: None,
        params: params.into(),
        ret,
        suspend: false,
    };
    non_null(db, kind)
}

fn intersection<'db>(db: &'db dyn Db, parts: &[Type<'db>]) -> Type<'db> {
    non_null(db, TypeKind::Intersection(parts.into()))
}

/// A capture of `p.Box`'s argument, told from another by `site`.
fn capture<'db>(
    db: &'db dyn Db,
    site: u32,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
) -> Type<'db> {
    let kind = TypeKind::Captured {
        owner: class(db, "p.Box"),
        index: 0,
        upper,
        lower,
        site: CaptureSite::Expression(site),
        siblings: Box::default(),
    };
    non_null(db, kind)
}

/// `kotlin.Any?`, what a star projection of an unbounded parameter reads as.
fn any_nullable<'db>(db: &'db dyn Db) -> Type<'db> {
    vlie_type_views::kotlin_view::builtin(db, ClassViewKey::POOL, "Any").or_null(db)
}
