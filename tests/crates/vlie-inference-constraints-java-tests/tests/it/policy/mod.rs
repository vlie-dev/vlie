// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the Java inference policy through its public functions, one file
//! for each rule group of JLS 18.

use vlie_declaration_index::{ClassViewKey, resolve_type_id};
use vlie_inference_constraints::{
    Bound, BoundKind, BoundSource, Constraint, InferencePolicy, InferenceSession, Reduced, Rel,
};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind,
};

mod bounds;
mod capture_bound;
mod eager;
mod fresh;
mod glb;
mod ground;
mod incorporation;
mod reduction;
mod resolution;
mod scheduling;
mod structure;
mod unchecked;
mod upper_bounds;

/// The classes of `java.lang` the policy reads, and the wrappers.
const JAVA_LANG: &str = "package java.lang;
    public class Object {}
    public interface Comparable<T> {}
    public interface CharSequence {}
    public interface Cloneable {}
    public final class String implements Comparable<String>, CharSequence {}
    public abstract class Number {}
    public final class Integer extends Number implements Comparable<Integer> {}
    public final class Long extends Number implements Comparable<Long> {}
    public final class Short extends Number {}
    public final class Byte extends Number {}
    public final class Float extends Number {}
    public final class Double extends Number {}
    public final class Boolean {}
    public final class Character {}
    public class Throwable {}
    public class Exception extends Throwable {}
    public class RuntimeException extends Exception {}";

const ZOO: &str = "class Animal {}
    class Dog extends Animal {}
    class Cat extends Animal {}
    interface Runner {}
    interface Swimmer {}
    class Duck extends Animal implements Runner, Swimmer {}
    class Box<T> {}
    class Crate<U> extends Box<U> {}
    class RawBox extends Crate {}
    class DogBox<X> extends Box<Dog> {}
    class Pair<A, B> {}
    class Outer<O> { class Inner {} }";

/// A workspace of `java.lang` and `source`.
fn workspace(source: &str) -> TestDb {
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG);
    db.add_java(source);
    db.seal_workspace();
    db
}

fn zoo() -> TestDb {
    workspace(ZOO)
}

/// The view of a Java file, which the first of each workspace is.
fn view(db: &dyn Db) -> ClassViewKey<'_> {
    ClassViewKey::of_file(db, FileId::new(0))
}

/// The class `name` of the source, or else of `java.lang`.
fn class_id<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    resolve_type_id(db, "", name)
        .or_else(|| resolve_type_id(db, "java.lang", name))
        .unwrap_or_else(|| panic!("no class {name}"))
}

fn of_kind<'db>(db: &'db dyn Db, kind: TypeKind<'db>) -> Type<'db> {
    Type::new(db, kind, Nullability::NotNull)
}

/// The class type `name` without arguments: a raw type for a generic class.
fn class<'db>(db: &'db dyn Db, name: &str) -> Type<'db> {
    generic(db, name, &[])
}

fn generic<'db>(db: &'db dyn Db, name: &str, args: &[TypeArg<'db>]) -> Type<'db> {
    of_kind(
        db,
        TypeKind::Applied {
            base: class_id(db, name),
            args: args.into(),
            outer: None,
        },
    )
}

/// `name<args>`, each argument a type.
fn of<'db>(db: &'db dyn Db, name: &str, args: &[Type<'db>]) -> Type<'db> {
    let args: Vec<TypeArg<'db>> = args.iter().copied().map(TypeArg::Invariant).collect();
    generic(db, name, &args)
}

/// The class type `outer.name`, for the class `name` that `outer` declares.
fn member_of<'db>(db: &'db dyn Db, outer: &str, name: &str) -> TypeKind<'db> {
    TypeKind::Applied {
        base: TypeId::new(
            db,
            class_id(db, outer).origin(db),
            FqName::from_segments("", &[outer, name]),
        ),
        args: Box::new([]),
        outer: None,
    }
}

/// `Outer<argument>.Inner`.
fn inner_of<'db>(db: &'db dyn Db, argument: TypeArg<'db>) -> Type<'db> {
    let mut kind = member_of(db, "Outer", "Inner");
    if let TypeKind::Applied { outer, .. } = &mut kind {
        *outer = Some(generic(db, "Outer", &[argument]));
    }
    of_kind(db, kind)
}

fn array<'db>(db: &'db dyn Db, element: Type<'db>) -> Type<'db> {
    of_kind(db, TypeKind::Array(element))
}

fn intersection<'db>(db: &'db dyn Db, parts: &[Type<'db>]) -> Type<'db> {
    of_kind(db, TypeKind::Intersection(parts.into()))
}

fn function<'db>(db: &'db dyn Db, params: &[Type<'db>], ret: Type<'db>) -> Type<'db> {
    of_kind(
        db,
        TypeKind::Function {
            receiver: None,
            params: params.into(),
            ret,
            suspend: false,
        },
    )
}

/// The type variable `owner` declares at `index`.
fn type_variable<'db>(db: &'db dyn Db, owner: &str, index: u16) -> Type<'db> {
    let owner = class_id(db, owner);
    of_kind(db, TypeKind::TypeParam { owner, index })
}

/// The type variable of a method whose declaration can't be read.
fn unreadable_variable(db: &dyn Db) -> Type<'_> {
    let owner = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["m"]));
    of_kind(db, TypeKind::TypeParam { owner, index: 0 })
}

/// The capture at `site` of a `Box` argument, `? extends upper`.
fn capture<'db>(db: &'db dyn Db, upper: Type<'db>, site: CaptureSite) -> Type<'db> {
    of_kind(
        db,
        TypeKind::Captured {
            owner: class_id(db, "Box"),
            index: 0,
            upper,
            lower: None,
            site,
            siblings: Box::default(),
        },
    )
}

/// `t` with the platform nullability at every depth, which a resolved Java
/// type has.
fn platform<'db>(db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
    t.with_nullability_stripped(db)
}

/// A session with `N` variables, and the types that denote them.
fn session<const N: usize>(db: &dyn Db) -> (InferenceSession<'_>, [InferVarId; N], [Type<'_>; N]) {
    let mut sess = InferenceSession::new(view(db));
    let ids = std::array::from_fn(|_| sess.new_var(InferVarFlavour::Invocation));
    let types = ids.map(|id| sess.var_type(db, id));
    (sess, ids, types)
}

const SOURCE: BoundSource = BoundSource::Argument(0);

fn lower(ty: Type<'_>) -> Bound<'_> {
    Bound::lower(ty, SOURCE)
}

fn upper(ty: Type<'_>) -> Bound<'_> {
    Bound::upper(ty, SOURCE)
}

fn equal(ty: Type<'_>) -> Bound<'_> {
    Bound::equal(ty, SOURCE)
}

/// What one constraint reduces to.
#[derive(Debug, PartialEq)]
struct Reduction<'db> {
    holds: bool,
    bounds: Vec<(InferVarId, BoundKind, Type<'db>)>,
    unchecked: bool,
}

impl<'db> Reduction<'db> {
    /// A constraint that holds with `bounds`, by no unchecked conversion.
    fn to(bounds: &[(InferVarId, BoundKind, Type<'db>)]) -> Self {
        Self {
            holds: true,
            bounds: bounds.to_vec(),
            unchecked: false,
        }
    }

    /// A constraint that holds by an unchecked conversion, which bounds
    /// nothing.
    fn by_unchecked_conversion() -> Self {
        Self {
            holds: true,
            bounds: Vec::new(),
            unchecked: true,
        }
    }

    fn is_false(&self) -> bool {
        !self.holds && !self.unchecked
    }
}

fn reduce<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    lhs: Type<'db>,
    rel: Rel,
    rhs: Type<'db>,
) -> Reduction<'db> {
    let constraint = Constraint {
        lhs,
        rhs,
        rel,
        source: SOURCE,
    };
    let mut out = Reduced::default();
    let mut unchecked = false;
    let holds = JavaPolicy.reduce_with(db, sess, constraint, &mut out, &mut unchecked);
    assert!(out.forks.is_empty(), "Java reduction has no fork points");
    Reduction {
        holds,
        bounds: out
            .bounds
            .iter()
            .map(|(id, b)| (*id, b.kind, b.ty))
            .collect(),
        unchecked,
    }
}

/// The bounds `id` carries, in the order of lower, upper and equal ones.
fn bounds_of<'db>(sess: &InferenceSession<'db>, id: InferVarId) -> Vec<(BoundKind, Type<'db>)> {
    let var = sess.var(id).expect("a variable of the session");
    var.bounds.all().map(|b| (b.kind, b.ty)).collect()
}

fn solution<'db>(sess: &InferenceSession<'db>, id: InferVarId) -> Option<Type<'db>> {
    sess.var(id).and_then(|v| v.instantiation)
}

const RELATIONS: [Rel; 4] = [
    Rel::Subtype,
    Rel::SubtypeUnchecked,
    Rel::Equal,
    Rel::Compatible,
];
