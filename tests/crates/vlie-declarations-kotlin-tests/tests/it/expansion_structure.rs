// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The resolved form of an expanded type as a value: equality, hash, size,
//! depth, nullability and the class it names.

use std::hash::{BuildHasher, BuildHasherDefault};
use std::sync::Arc;

use rustc_hash::FxHasher;
use vlie_declarations_kotlin::{
    AliasError, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg,
};
use vlie_item_tree::{Name, PrimitiveType};
use vlie_salsa::TypeId;
use vlie_type_model::Nullability;

use crate::expansion_support::{Aliases, show, written};

type Ty<'db> = Arc<ExpandedAliasType<'db>>;

fn hash(ty: &ExpandedAliasType<'_>) -> u64 {
    BuildHasherDefault::<FxHasher>::default().hash_one(ty)
}

/// The two classes that the types of a test name.
struct Classes<'db> {
    a: TypeId<'db>,
    b: TypeId<'db>,
}

fn two_classes() -> Aliases {
    Aliases::new(&["package p\nclass A\nclass B\ntypealias First = A\ntypealias Second = B\n"])
}

impl<'db> Classes<'db> {
    fn of(aliases: &'db Aliases) -> Self {
        let class = |alias| aliases.body(alias).class_id().expect("a class");
        Self {
            a: class("First"),
            b: class("Second"),
        }
    }
}

fn class<'db>(type_id: TypeId<'db>, args: Vec<ExpandedTypeArg<'db>>) -> Ty<'db> {
    class_in(type_id, args, None, Nullability::NotNull)
}

fn class_in<'db>(
    type_id: TypeId<'db>,
    args: Vec<ExpandedTypeArg<'db>>,
    outer: Option<Ty<'db>>,
    nullable: Nullability,
) -> Ty<'db> {
    Arc::new(ExpandedAliasType::Class {
        type_id,
        args: args.into(),
        outer,
        nullable,
    })
}

fn param<'db>(index: u16, name: &str, nullable: Nullability) -> Ty<'db> {
    Arc::new(ExpandedAliasType::AliasParam {
        index,
        name: Name::new(name),
        nullable,
    })
}

fn enclosing<'db>(owner: TypeId<'db>, index: u16, name: &str, nullable: Nullability) -> Ty<'db> {
    Arc::new(ExpandedAliasType::EnclosingTypeParam {
        owner,
        index,
        name: Name::new(name),
        nullable,
    })
}

fn function<'db>(
    context: Vec<Ty<'db>>,
    receiver: Option<Ty<'db>>,
    params: Vec<Ty<'db>>,
    ret: Ty<'db>,
) -> ExpandedFunctionType<'db> {
    ExpandedFunctionType {
        context: context.into(),
        receiver,
        params: params.into(),
        ret,
        suspend: false,
        nullable: Nullability::NotNull,
    }
}

fn of_function(function: ExpandedFunctionType<'_>) -> Ty<'_> {
    Arc::new(ExpandedAliasType::Function(Arc::new(function)))
}

fn array<'db>(element: Ty<'db>, nullable: Nullability) -> Ty<'db> {
    Arc::new(ExpandedAliasType::Array { element, nullable })
}

fn primitive<'db>(primitive: PrimitiveType) -> Ty<'db> {
    Arc::new(ExpandedAliasType::Primitive(primitive))
}

fn non_null(inner: Ty<'_>) -> Ty<'_> {
    Arc::new(ExpandedAliasType::DefinitelyNonNull(inner))
}

fn error<'db>(error: AliasError) -> Ty<'db> {
    Arc::new(ExpandedAliasType::Error(error))
}

/// Types that all differ from each other, each from the one it stands beside in
/// one part only.
fn distinct_types<'db>(classes: &Classes<'db>) -> Vec<(&'static str, Ty<'db>)> {
    use ExpandedTypeArg::{Contravariant, Covariant, Invariant, Star};
    use Nullability::{NotNull, Nullable, Unknown};
    let &Classes { a, b } = classes;
    let a_type = || class(a, vec![]);
    let b_type = || class(b, vec![]);
    let plain = || function(vec![], None, vec![a_type()], b_type());
    vec![
        ("a class", a_type()),
        ("another class", b_type()),
        ("a nullable class", class_in(a, vec![], None, Nullable)),
        ("a platform class", class_in(a, vec![], None, Unknown)),
        (
            "an enclosing type",
            class_in(a, vec![], Some(b_type()), NotNull),
        ),
        (
            "another enclosing type",
            class_in(a, vec![], Some(a_type()), NotNull),
        ),
        ("an argument", class(a, vec![Invariant(b_type())])),
        ("another argument", class(a, vec![Invariant(a_type())])),
        ("an `out` argument", class(a, vec![Covariant(b_type())])),
        ("an `in` argument", class(a, vec![Contravariant(b_type())])),
        ("a star argument", class(a, vec![Star])),
        ("two star arguments", class(a, vec![Star, Star])),
        (
            "two arguments",
            class(a, vec![Invariant(a_type()), Invariant(b_type())]),
        ),
        (
            "the arguments the other way",
            class(a, vec![Invariant(b_type()), Invariant(a_type())]),
        ),
        ("a parameter", param(0, "T", NotNull)),
        ("another position", param(1, "T", NotNull)),
        ("another name", param(0, "U", NotNull)),
        ("a nullable parameter", param(0, "T", Nullable)),
        ("an enclosing parameter", enclosing(a, 0, "T", NotNull)),
        ("of another class", enclosing(b, 0, "T", NotNull)),
        ("at another position", enclosing(a, 1, "T", NotNull)),
        ("with another name", enclosing(a, 0, "U", NotNull)),
        ("a nullable one", enclosing(a, 0, "T", Nullable)),
        ("a function", of_function(plain())),
        (
            "a suspend function",
            of_function(ExpandedFunctionType {
                suspend: true,
                ..plain()
            }),
        ),
        (
            "a nullable function",
            of_function(ExpandedFunctionType {
                nullable: Nullable,
                ..plain()
            }),
        ),
        (
            "a receiver",
            of_function(function(vec![], Some(a_type()), vec![], b_type())),
        ),
        (
            "another receiver",
            of_function(function(vec![], Some(b_type()), vec![], b_type())),
        ),
        (
            "a context parameter",
            of_function(function(vec![a_type()], None, vec![], b_type())),
        ),
        (
            "another context parameter",
            of_function(function(vec![b_type()], None, vec![], b_type())),
        ),
        (
            "no parameter",
            of_function(function(vec![], None, vec![], b_type())),
        ),
        (
            "another parameter",
            of_function(function(vec![], None, vec![b_type()], b_type())),
        ),
        (
            "another result",
            of_function(function(vec![], None, vec![a_type()], a_type())),
        ),
        ("an array", array(a_type(), NotNull)),
        ("another element", array(b_type(), NotNull)),
        ("a nullable array", array(a_type(), Nullable)),
        ("a primitive type", primitive(PrimitiveType::Int)),
        ("another primitive type", primitive(PrimitiveType::Long)),
        ("a non-null type", non_null(param(0, "T", NotNull))),
        ("another non-null type", non_null(param(1, "T", NotNull))),
        ("an unresolved type", error(AliasError::Unresolved)),
        ("a recursive type", error(AliasError::Recursive)),
        ("a type above the limit", error(AliasError::LimitExceeded)),
    ]
}

/// Two types are equal exactly when each part of them is, and a hash reads each
/// part that equality does.
#[test]
fn equality_and_hash_read_each_part_of_a_type() {
    let aliases = two_classes();
    let classes = Classes::of(&aliases);
    let (types, copies) = (distinct_types(&classes), distinct_types(&classes));
    for (left, (left_name, left_type)) in types.iter().enumerate() {
        for (right, (right_name, right_type)) in copies.iter().enumerate() {
            assert_eq!(
                left_type == right_type,
                left == right,
                "{left_name} and {right_name}"
            );
            assert_eq!(
                hash(left_type) == hash(right_type),
                left == right,
                "the hashes of {left_name} and {right_name}"
            );
        }
    }
}

/// Each form of type that has `inner` as a part.
fn forms_around<'db>(class_id: TypeId<'db>, inner: &Ty<'db>) -> [Ty<'db>; 9] {
    use ExpandedTypeArg::{Contravariant, Covariant, Invariant};
    let inner = || Arc::clone(inner);
    let leaf = || class(class_id, vec![]);
    [
        class(class_id, vec![Invariant(inner())]),
        class(class_id, vec![Covariant(inner())]),
        class(class_id, vec![Contravariant(inner())]),
        class_in(class_id, vec![], Some(inner()), Nullability::NotNull),
        of_function(function(vec![inner()], None, vec![], leaf())),
        of_function(function(vec![], Some(inner()), vec![inner()], leaf())),
        of_function(function(vec![], None, vec![], inner())),
        array(inner(), Nullability::NotNull),
        non_null(inner()),
    ]
}

/// A difference below the first level counts as well, in each place.
#[test]
fn equality_and_hash_read_nested_parts() {
    let aliases = two_classes();
    let classes = Classes::of(&aliases);
    let holding = |class_id| {
        let inner = ExpandedTypeArg::Covariant(class(class_id, vec![]));
        forms_around(classes.a, &class(classes.a, vec![inner]))
    };
    let (with_a, again, with_b) = (holding(classes.a), holding(classes.a), holding(classes.b));
    for (index, form) in again.iter().enumerate() {
        assert_eq!(form, &with_a[index], "form {index} of equal parts");
        assert_eq!(hash(form), hash(&with_a[index]), "form {index}");
        assert_ne!(form, &with_b[index], "form {index} of different parts");
        assert_ne!(hash(form), hash(&with_b[index]), "form {index}");
    }
}

/// A graph that doubles at each of its levels, built apart from any other.
fn doubling<'db>(class_id: TypeId<'db>, leaf: Ty<'db>, levels: usize) -> Ty<'db> {
    (0..levels).fold(leaf, |ty, _| {
        let arg = || ExpandedTypeArg::Invariant(Arc::clone(&ty));
        class(class_id, vec![arg(), arg()])
    })
}

/// Each shared node is read once. A walk of the written type would visit 2^60
/// nodes here, and never end.
#[test]
fn a_shared_graph_is_read_once_for_each_node() {
    const LEVELS: usize = 60;
    let aliases = two_classes();
    let Classes { a, b } = Classes::of(&aliases);
    let first = doubling(a, class(a, vec![]), LEVELS);
    let second = doubling(a, class(a, vec![]), LEVELS);
    let other = doubling(a, class(b, vec![]), LEVELS);
    assert_eq!(first, second);
    assert_ne!(first, other);
    assert_eq!(hash(&first), hash(&second));
    assert_ne!(hash(&first), hash(&other));
    assert_eq!(first.unique_node_count(), LEVELS + 1);
    assert_eq!(first.max_depth(), LEVELS);
}

/// A type with a shared part is equal to one that holds two copies of it.
#[test]
fn sharing_is_no_part_of_equality() {
    let aliases = two_classes();
    let Classes { a, .. } = Classes::of(&aliases);
    let leaf = class(a, vec![]);
    let arg = ExpandedTypeArg::Invariant;
    let shared = class(a, vec![arg(Arc::clone(&leaf)), arg(leaf)]);
    let copied = class(a, vec![arg(class(a, vec![])), arg(class(a, vec![]))]);
    assert_eq!(shared, copied);
    assert_eq!(hash(&shared), hash(&copied));
    assert_eq!(
        (shared.unique_node_count(), copied.unique_node_count()),
        (2, 3)
    );
}

/// The depth is the length of the longest way down, through each kind of part.
#[test]
fn the_depth_and_the_size_count_each_kind_of_part() {
    let aliases = two_classes();
    let Classes { a, .. } = Classes::of(&aliases);
    let leaf = || class(a, vec![]);
    let deep = || class(a, vec![ExpandedTypeArg::Contravariant(leaf())]);
    for (case, ty, depth, size) in [
        ("a class", leaf(), 0, 1),
        (
            "a star argument",
            class(a, vec![ExpandedTypeArg::Star]),
            0,
            1,
        ),
        ("an argument", deep(), 1, 2),
        (
            "the longer of two",
            class(
                a,
                vec![
                    ExpandedTypeArg::Invariant(leaf()),
                    ExpandedTypeArg::Covariant(deep()),
                    ExpandedTypeArg::Invariant(leaf()),
                ],
            ),
            2,
            5,
        ),
        (
            "an enclosing type",
            class_in(a, vec![], Some(deep()), Nullability::NotNull),
            2,
            3,
        ),
        (
            "a context parameter",
            of_function(function(vec![deep()], None, vec![], leaf())),
            2,
            4,
        ),
        (
            "a receiver",
            of_function(function(vec![], Some(deep()), vec![], leaf())),
            2,
            4,
        ),
        (
            "a parameter",
            of_function(function(vec![], None, vec![deep()], leaf())),
            2,
            4,
        ),
        (
            "a result",
            of_function(function(vec![], None, vec![], deep())),
            2,
            3,
        ),
        ("an element", array(deep(), Nullability::NotNull), 2, 3),
        ("a non-null type", non_null(deep()), 2, 3),
        ("an error", error(AliasError::Unresolved), 0, 1),
        ("a primitive type", primitive(PrimitiveType::Int), 0, 1),
    ] {
        assert_eq!(ty.max_depth(), depth, "the depth of {case}");
        assert_eq!(ty.unique_node_count(), size, "the size of {case}");
    }
}

/// A type made nullable changes only at its root, and one that is nullable
/// already, or can't be, stays the same node.
#[test]
fn a_nullable_form_changes_only_the_root() {
    use Nullability::{NotNull, Nullable, Unknown};
    let aliases = two_classes();
    let Classes { a, .. } = Classes::of(&aliases);
    let leaf = || class(a, vec![]);
    let with_arg = |nullable| {
        class_in(
            a,
            vec![ExpandedTypeArg::Invariant(leaf())],
            Some(leaf()),
            nullable,
        )
    };
    let of_nullable = |nullable| {
        of_function(ExpandedFunctionType {
            nullable,
            ..function(vec![], None, vec![leaf()], leaf())
        })
    };
    for (case, from, to) in [
        ("a class", with_arg(NotNull), with_arg(Nullable)),
        ("a platform class", with_arg(Unknown), with_arg(Nullable)),
        (
            "a parameter",
            param(1, "T", NotNull),
            param(1, "T", Nullable),
        ),
        (
            "an enclosing parameter",
            enclosing(a, 1, "T", NotNull),
            enclosing(a, 1, "T", Nullable),
        ),
        ("a function", of_nullable(NotNull), of_nullable(Nullable)),
        ("an array", array(leaf(), NotNull), array(leaf(), Nullable)),
        (
            "a non-null type",
            non_null(param(0, "T", NotNull)),
            param(0, "T", Nullable),
        ),
    ] {
        assert_eq!(from.or_nullable(Nullable), to, "{case}");
        for unchanged in [NotNull, Unknown] {
            let same = from.or_nullable(unchanged);
            assert!(Arc::ptr_eq(&from, &same), "{case} in a {unchanged:?} place");
        }
        let again = to.or_nullable(Nullable);
        assert!(Arc::ptr_eq(&to, &again), "{case} that is nullable");
    }
    for (case, ty) in [
        ("a primitive type", primitive(PrimitiveType::Int)),
        ("an error", error(AliasError::Recursive)),
    ] {
        assert!(Arc::ptr_eq(&ty, &ty.or_nullable(Nullable)), "{case}");
    }
}

/// Only a class type, also one with `& Any`, is of a class, and only an error
/// at the root is the error of the type.
#[test]
fn a_type_names_its_class_or_its_error() {
    let aliases = two_classes();
    let Classes { a, .. } = Classes::of(&aliases);
    let leaf = || class(a, vec![]);
    let failed = || error(AliasError::Unresolved);
    for (case, ty, class_id, kind) in [
        ("a class", leaf(), Some(a), None),
        (
            "a nullable class",
            leaf().or_nullable(Nullability::Nullable),
            Some(a),
            None,
        ),
        ("a non-null class", non_null(leaf()), Some(a), None),
        (
            "a non-null parameter",
            non_null(param(0, "T", Nullability::NotNull)),
            None,
            None,
        ),
        (
            "a parameter",
            param(0, "T", Nullability::NotNull),
            None,
            None,
        ),
        (
            "a function",
            of_function(function(vec![], None, vec![], leaf())),
            None,
            None,
        ),
        ("an array", array(leaf(), Nullability::NotNull), None, None),
        ("an error", failed(), None, Some(AliasError::Unresolved)),
        (
            "a class of an error",
            class(a, vec![ExpandedTypeArg::Invariant(failed())]),
            Some(a),
            None,
        ),
    ] {
        assert_eq!(ty.class_id(), class_id, "the class of {case}");
        assert_eq!(ty.error_kind(), kind, "the error of {case}");
    }
}

/// A Java superclass can have an array or a primitive type in its arguments,
/// which no Kotlin source writes, and an inner class that Kotlin inherits
/// through it keeps them in the type around it.
#[test]
fn a_java_supertype_brings_arrays_and_primitives() {
    let mut db = vlie_salsa::TestDb::new();
    db.add_java("package j; public class Base<T> { public class Part<U> {} }");
    db.add_java("package j; public class Ints extends Base<int[]> {}");
    let aliases = Aliases::in_db(
        db,
        &["package p\n\
           class A\n\
           class Box<T>\n\
           class Sub : j.Ints() {\n\
               typealias Used<T> = Part<T>\n\
               typealias Applied = Used<A>\n\
           }\n"],
    );
    for (alias, expected) in [
        ("Sub.Used", "j.Base<int[]>.Part<T>"),
        ("Sub.Applied", "j.Base<int[]>.Part<p.A>"),
    ] {
        let body = aliases.body(alias);
        assert_eq!(show(aliases.db(), &body), expected, "{alias}");
        let tree = body.to_type_ref(aliases.db());
        assert_eq!(written(&tree), expected, "{alias}, as a tree of names");
    }
}
