// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a written use of a typealias expands to, in its resolved form and as a
//! tree of names. The expected types are those that kotlinc gives each use.

use vlie_declarations_kotlin::{MAX_TYPE_REF_NODES, expand_type_alias};
use vlie_item_tree::{Name, PrimitiveType, TypeRef, WildcardBound};
use vlie_type_model::Nullability;

use crate::expansion_support::{Aliases, assert_expansions, written};

const CLASSES: &str = "package p\n\
    class A\n\
    class B\n\
    class Box<T>\n\
    class Pair<T, U>\n\
    class Outer<T> {\n\
        inner class Inner<U> { inner class Deep<V> }\n\
        class Nested<N>\n\
    }\n";

fn with_classes(declarations: &str) -> String {
    format!("{CLASSES}{declarations}")
}

/// An argument's projection moves to the invariant position it replaces, and
/// joins an equal projection that is there. kotlinc reports the others, `in`
/// for an `out` position for one, so nothing is known about that argument.
#[test]
fn an_argument_brings_its_projection_to_the_position_it_replaces() {
    assert_expansions(
        &with_classes(
            "typealias Inv<T> = Box<T>\n\
             typealias Out<T> = Box<out T>\n\
             typealias In<T> = Box<in T>\n\
             typealias Any1<T> = Pair<T, *>\n",
        ),
        &[
            ("Inv<p.A>", "p.Box<p.A>"),
            ("Inv<out p.A>", "p.Box<out p.A>"),
            ("Inv<in p.A>", "p.Box<in p.A>"),
            ("Inv<*>", "p.Box<*>"),
            ("Out<p.A>", "p.Box<out p.A>"),
            ("Out<out p.A>", "p.Box<out p.A>"),
            ("Out<in p.A>", "p.Box<*>"),
            ("Out<*>", "p.Box<*>"),
            ("In<p.A>", "p.Box<in p.A>"),
            ("In<in p.A>", "p.Box<in p.A>"),
            ("In<out p.A>", "p.Box<*>"),
            ("In<*>", "p.Box<*>"),
            ("Any1<in p.A>", "p.Pair<in p.A, *>"),
        ],
    );
}

/// The projection stays at the argument that holds the parameter, and doesn't
/// move to the arguments around it.
#[test]
fn a_projection_stays_at_the_innermost_argument() {
    assert_expansions(
        &with_classes(
            "typealias Nest<T> = Box<Box<T>>\n\
             typealias NestOut<T> = Box<out Box<T>>\n\
             typealias Inv<T> = Box<T>\n\
             typealias Twice<T> = Inv<Inv<T>>\n\
             typealias TwiceOut<T> = Inv<out Inv<T>>\n",
        ),
        &[
            ("Nest<out p.A>", "p.Box<p.Box<out p.A>>"),
            ("Nest<*>", "p.Box<p.Box<*>>"),
            ("NestOut<in p.A>", "p.Box<out p.Box<in p.A>>"),
            ("Twice<in p.A>", "p.Box<p.Box<in p.A>>"),
            ("TwiceOut<*>", "p.Box<out p.Box<*>>"),
        ],
    );
}

/// `T?` is nullable for every argument, under a projection as well, and a star
/// projection stays one.
#[test]
fn a_nullable_position_makes_the_projected_type_nullable() {
    assert_expansions(
        &with_classes(
            "typealias Opt<T> = Box<T?>\n\
             typealias OptOut<T> = Box<out T?>\n\
             typealias Plain<T> = Box<T>\n",
        ),
        &[
            ("Opt<p.A>", "p.Box<p.A?>"),
            ("Opt<p.A?>", "p.Box<p.A?>"),
            ("Opt<out p.A>", "p.Box<out p.A?>"),
            ("Opt<in p.A>", "p.Box<in p.A?>"),
            ("Opt<*>", "p.Box<*>"),
            ("Opt<() -> p.A>", "p.Box<(() -> p.A)?>"),
            ("OptOut<out p.A>", "p.Box<out p.A?>"),
            ("OptOut<p.A?>", "p.Box<out p.A?>"),
            ("Plain<p.A?>", "p.Box<p.A?>"),
            ("Plain<out p.A?>", "p.Box<out p.A?>"),
        ],
    );
}

/// `Alias?` makes the whole type nullable, and none of its arguments.
#[test]
fn a_nullable_use_makes_only_the_outermost_type_nullable() {
    assert_expansions(
        &with_classes(
            "typealias Inv<T> = Box<T>\n\
             typealias Maybe<T> = Box<T>?\n\
             typealias Call<T> = (T) -> B\n\
             typealias Plain = A\n",
        ),
        &[
            ("Inv<p.A>?", "p.Box<p.A>?"),
            ("Maybe<p.A>", "p.Box<p.A>?"),
            ("Maybe<p.A>?", "p.Box<p.A>?"),
            ("Call<p.A>?", "((p.A) -> p.B)?"),
            ("Plain?", "p.A?"),
            ("Plain", "p.A"),
        ],
    );
}

/// `T & Any` keeps the projection of its argument outside the intersection, and
/// a nullable position takes the `& Any` away: `(T & Any)?` is `T?`.
#[test]
fn a_definitely_non_null_position_keeps_the_projection_outside() {
    assert_expansions(
        &with_classes(
            "typealias Def<T> = Box<T & Any>\n\
             typealias DefOut<T> = Box<out T & Any>\n\
             typealias Opt<T> = Box<T?>\n\
             typealias OptOfDef<T> = Opt<T & Any>\n",
        ),
        &[
            ("Def<p.A>", "p.Box<(p.A & Any)>"),
            ("Def<p.A?>", "p.Box<(p.A? & Any)>"),
            ("Def<out p.A>", "p.Box<out (p.A & Any)>"),
            ("Def<in p.A>", "p.Box<in (p.A & Any)>"),
            ("Def<*>", "p.Box<*>"),
            ("DefOut<out p.A>", "p.Box<out (p.A & Any)>"),
            ("DefOut<in p.A>", "p.Box<*>"),
            ("OptOfDef<p.A>", "p.Box<p.A?>"),
            ("OptOfDef<out p.A>", "p.Box<out p.A?>"),
        ],
    );
}

/// The type parameter of a function reaches a nullable position as `T?` also
/// when the use writes `T & Any`.
#[test]
fn a_definitely_non_null_argument_becomes_nullable_in_a_nullable_position() {
    let aliases = Aliases::new(&[&with_classes(
        "typealias Opt<T> = Box<T?>\n\
         typealias Plain<T> = Box<T>\n\
         fun <S> nullable(): Opt<S & Any> = TODO()\n\
         fun <S> projected(): Opt<out S & Any> = TODO()\n\
         fun <S> plain(): Plain<S & Any> = TODO()\n",
    )]);
    for (function, expected) in [
        ("nullable", "p.Box<S?>"),
        ("projected", "p.Box<out S?>"),
        ("plain", "p.Box<(S & Any)>"),
    ] {
        let expanded = aliases.expanded(&aliases.result_of(function));
        // The written parameter has no nullability of its own.
        assert_eq!(expanded.replace('!', ""), expected, "{function}");
    }
}

/// A function type is its function class: nothing can be passed for a starred
/// parameter, and a starred result can be anything. `in` at a parameter and
/// `out` at the result only repeat the variance of the class.
#[test]
fn a_projected_argument_reads_as_a_part_of_a_function_type() {
    assert_expansions(
        &with_classes(
            "typealias Handler<T> = (T) -> Unit\n\
             typealias Source<T> = () -> T\n\
             typealias Build<T> = T.() -> B\n\
             typealias Ctx<T> = context(T) () -> B\n\
             typealias Wait<T> = suspend (T?) -> T?\n\
             typealias Strict<T> = (T & Any) -> B\n\
             typealias Nested<T> = ((T) -> B) -> B\n\
             typealias InBox<T> = (Box<T>) -> B\n",
        ),
        &[
            ("Handler<p.A>", "(p.A) -> kotlin.Unit"),
            ("Handler<in p.A>", "(p.A) -> kotlin.Unit"),
            ("Handler<*>", "(kotlin.Nothing) -> kotlin.Unit"),
            ("Source<out p.A>", "() -> p.A"),
            ("Source<*>", "() -> kotlin.Any?"),
            ("Build<p.A>", "p.A.() -> p.B"),
            ("Build<*>", "kotlin.Nothing.() -> p.B"),
            ("Ctx<p.A>", "context(p.A) () -> p.B"),
            ("Ctx<*>", "context(kotlin.Nothing) () -> p.B"),
            ("Wait<p.A>", "suspend (p.A?) -> p.A?"),
            ("Wait<*>", "suspend (kotlin.Nothing) -> kotlin.Any?"),
            ("Strict<*>", "(kotlin.Nothing) -> p.B"),
            ("Nested<*>", "((kotlin.Nothing) -> p.B) -> p.B"),
            ("InBox<*>", "(p.Box<*>) -> p.B"),
            ("InBox<out p.A>", "(p.Box<out p.A>) -> p.B"),
        ],
    );
}

/// An inner class keeps the arguments of each class around it, and a nested
/// class has none to keep.
#[test]
fn an_inner_class_keeps_the_arguments_of_the_classes_around_it() {
    assert_expansions(
        &with_classes(
            "typealias Of<T> = Outer<T>.Inner<B>\n\
             typealias Mid<T> = Outer<A>.Inner<T>.Deep<B>\n\
             typealias All<T, U, V> = Outer<T>.Inner<U>.Deep<V>\n\
             typealias Flat<T> = Outer.Nested<T>\n",
        ),
        &[
            ("Of<p.A>", "p.Outer<p.A>.Inner<p.B>"),
            ("Of<out p.A>", "p.Outer<out p.A>.Inner<p.B>"),
            ("Of<*>?", "p.Outer<*>.Inner<p.B>?"),
            ("Mid<p.B>", "p.Outer<p.A>.Inner<p.B>.Deep<p.B>"),
            ("All<p.A, p.B, *>", "p.Outer<p.A>.Inner<p.B>.Deep<*>"),
            ("Flat<p.A>", "p.Outer.Nested<p.A>"),
        ],
    );
}

/// A class of the root package has no qualifier, and its members one segment.
#[test]
fn a_root_package_class_has_no_package_segment() {
    assert_expansions(
        "class Top<T> { inner class Part<U>; class Flat }\n\
         typealias Whole<T> = Top<T>\n\
         typealias Piece<T> = Top<T>.Part<T>\n\
         typealias Member = Top.Flat\n",
        &[
            ("Whole<Top.Flat>", "Top<Top.Flat>"),
            ("Piece<Top.Flat>", "Top<Top.Flat>.Part<Top.Flat>"),
            ("Member", "Top.Flat"),
        ],
    );
}

/// Each parameter takes the argument at its own position, wherever the type
/// names it, and an argument with the name of a parameter isn't replaced again.
#[test]
fn arguments_replace_parameters_by_position_at_the_same_time() {
    assert_expansions(
        &with_classes(
            "typealias Swap<T, U> = Pair<U, T>\n\
             typealias Same<T> = Pair<T, Box<T>>\n\
             typealias Unused<T> = A\n\
             typealias Again<T, U> = Swap<U, T>\n\
             typealias Rotated<T, U> = Swap<Box<U>, T>\n",
        ),
        &[
            ("Swap<p.A, p.B>", "p.Pair<p.B, p.A>"),
            ("Same<p.A>", "p.Pair<p.A, p.Box<p.A>>"),
            ("Unused<p.B>", "p.A"),
            ("Again<p.A, p.B>", "p.Pair<p.A, p.B>"),
            ("Rotated<p.A, p.B>", "p.Pair<p.A, p.Box<p.B>>"),
        ],
    );
    let aliases = Aliases::new(&[&with_classes(
        "typealias Swap<T, U> = Pair<U, T>\n\
         class T\n\
         class U\n\
         fun swapped(): Swap<T, U> = TODO()\n",
    )]);
    let expanded = aliases.expanded(&aliases.result_of("swapped"));
    assert_eq!(expanded, "p.Pair<U, T>");
}

/// kotlinc reports a wrong number of arguments. A parameter without one has no
/// type, and the rest of the type stays.
#[test]
fn only_a_parameter_without_an_argument_has_no_type() {
    assert_expansions(
        &with_classes(
            "typealias Both<T, U> = Pair<T, U>\n\
             typealias Inv<T> = Box<T>\n\
             typealias Call<T, U> = (T) -> U\n",
        ),
        &[
            ("Both<p.A>", "p.Pair<p.A, <error>>"),
            ("Call<p.A>", "(p.A) -> <error>"),
            ("Inv<p.A, p.B>", "p.Box<p.A>"),
        ],
    );
}

/// An alias of a bare type parameter is an error in Kotlin. It stands for its
/// argument, and a star projection is no type to stand for.
#[test]
fn an_alias_of_its_parameter_stands_for_the_argument() {
    assert_expansions(
        &with_classes(
            "typealias Id<T> = T\n\
             typealias MaybeId<T> = T?\n\
             typealias NonNull<T> = T & Any\n",
        ),
        &[
            ("Id<p.A>", "p.A"),
            ("Id<p.A>?", "p.A?"),
            ("Id<out p.A>", "p.A"),
            ("Id<*>", "<error>"),
            ("Id<*>?", "<error>"),
            ("MaybeId<p.A>", "p.A?"),
            ("NonNull<p.A?>", "(p.A? & Any)"),
            ("NonNull<p.A>?", "p.A?"),
        ],
    );
}

/// A test or a cast may name a generic alias without arguments. The class stays
/// without them, so that inference can complete it.
#[test]
fn a_generic_alias_without_arguments_names_the_bare_class() {
    let aliases = Aliases::new(&[&with_classes(
        "typealias Inv<T> = Box<T>\n\
         typealias Of<T> = Outer<T>.Inner<T>\n\
         typealias Id<T> = T\n\
         typealias Call<T> = (T) -> B\n\
         typealias Closed = Box<A>\n\
         fun inv(): Inv = TODO()\n\
         fun maybe(): Inv? = TODO()\n\
         fun of(): Of = TODO()\n\
         fun id(): Id = TODO()\n\
         fun call(): Call = TODO()\n\
         fun closed(): Closed = TODO()\n",
    )]);
    for (function, expected) in [
        ("inv", "p.Box"),
        ("maybe", "p.Box?"),
        ("of", "p.Outer.Inner"),
        ("id", "<error>"),
        ("call", "(<error>) -> p.B"),
        ("closed", "p.Box<p.A>"),
    ] {
        let expanded = aliases.expanded(&aliases.result_of(function));
        assert_eq!(expanded, expected, "{function}");
    }
}

/// A type that names no alias has no expansion.
#[test]
fn only_a_named_alias_expands() {
    let aliases = Aliases::new(&[&with_classes(
        "typealias Plain = A\n\
         fun plain(): Plain = TODO()\n\
         fun direct(): A = TODO()\n\
         fun function(): () -> Plain = TODO()\n\
         fun missing(): Missing = TODO()\n",
    )]);
    for (function, expected) in [
        ("plain", Some("p.A")),
        ("direct", None),
        ("function", None),
        ("missing", None),
    ] {
        let ty = aliases.result_of(function);
        let expanded = expand_type_alias(aliases.db(), aliases.file(), &ty);
        assert_eq!(
            expanded.as_ref().map(written).as_deref(),
            expected,
            "{function}"
        );
    }
}

fn leaf() -> TypeRef {
    named("A", Vec::new())
}

fn named(name: &str, args: Vec<TypeRef>) -> TypeRef {
    TypeRef::Named {
        qualifier: [Name::new("p")].into(),
        name: Name::new(name),
        type_args: args.into(),
        qualifier_args: Box::default(),
        nullable: Nullability::NotNull,
    }
}

/// A type of `nodes` nodes whose root is a class.
fn sized(nodes: usize) -> TypeRef {
    named("Box", vec![leaf(); nodes - 1])
}

/// Each form that a written argument can have, with exactly `nodes` nodes.
fn argument_forms(nodes: usize) -> Vec<(&'static str, TypeRef)> {
    let boxed = |nodes| Box::new(sized(nodes));
    let list = |nodes| vec![leaf(); nodes].into_boxed_slice();
    let function = |context, receiver, params| TypeRef::Function {
        context,
        receiver,
        params,
        ret: Box::new(leaf()),
        suspend: false,
        nullable: Nullability::NotNull,
    };
    let filled = |last: TypeRef| {
        let mut args = vec![leaf(); nodes - 2];
        args.push(last);
        named("Box", args)
    };
    vec![
        ("type arguments", sized(nodes)),
        (
            "qualifier arguments",
            TypeRef::Named {
                qualifier: [Name::new("p"), Name::new("Outer")].into(),
                name: Name::new("Inner"),
                type_args: Box::default(),
                qualifier_args: [Box::default(), list(nodes - 1)].into(),
                nullable: Nullability::NotNull,
            },
        ),
        (
            "an array",
            TypeRef::Array {
                element: boxed(nodes - 1),
                nullable: Nullability::NotNull,
            },
        ),
        (
            "a non-null type",
            TypeRef::DefinitelyNonNull(boxed(nodes - 1)),
        ),
        (
            "an annotated type",
            TypeRef::Annotated {
                annotations: Box::default(),
                outward: 0,
                inner: boxed(nodes - 1),
            },
        ),
        (
            "context parameters",
            function(list(nodes - 2), None, Box::default()),
        ),
        (
            "a receiver",
            function(Box::default(), Some(boxed(nodes - 2)), Box::default()),
        ),
        (
            "parameters",
            function(Box::default(), None, list(nodes - 2)),
        ),
        (
            "a projection",
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, boxed(nodes - 1))),
            },
        ),
        ("an intersection", TypeRef::Intersection(list(nodes - 1))),
        (
            "a star projection",
            filled(TypeRef::Wildcard { bound: None }),
        ),
        (
            "a primitive type",
            filled(TypeRef::Primitive(PrimitiveType::Int)),
        ),
        (
            "a type variable",
            filled(TypeRef::TypeVariable {
                name: Name::new("T"),
                nullable: Nullability::NotNull,
            }),
        ),
        ("an unknown type", filled(TypeRef::Error)),
    ]
}

/// Each node of an argument counts toward the size of the expanded type, in
/// whatever form the use wrote it.
#[test]
fn an_expansion_by_name_holds_at_most_the_node_limit() {
    let aliases = Aliases::new(&[&with_classes("typealias Inv<T> = Box<T>\n")]);
    let expand = |arg: TypeRef| {
        let used = named("Inv", vec![arg]);
        expand_type_alias(aliases.db(), aliases.file(), &used).expect("an alias")
    };
    // The class around the argument takes one node.
    for (form, arg) in argument_forms(MAX_TYPE_REF_NODES - 1) {
        assert_eq!(expand(arg.clone()), named("Box", vec![arg]), "{form} fits");
    }
    for (form, arg) in argument_forms(MAX_TYPE_REF_NODES) {
        assert_eq!(expand(arg), TypeRef::Error, "{form} is one node too large");
    }
    for (form, arg) in argument_forms(MAX_TYPE_REF_NODES + 1) {
        assert_eq!(expand(arg), TypeRef::Error, "{form} is too large by itself");
    }
}

/// An argument counts once for each place that it is copied to, so one that no
/// place takes can have any size.
#[test]
fn an_argument_counts_once_for_each_copy() {
    let aliases = Aliases::new(&[&with_classes(
        "typealias Twice<T> = Pair<T, T>\n\
         typealias Never<T> = A\n",
    )]);
    let expand = |alias: &str, arg: TypeRef| {
        let used = named(alias, vec![arg]);
        expand_type_alias(aliases.db(), aliases.file(), &used).expect("an alias")
    };
    let half = (MAX_TYPE_REF_NODES - 1) / 2;
    assert_eq!(
        expand("Twice", sized(half)),
        named("Pair", vec![sized(half), sized(half)])
    );
    assert_eq!(expand("Twice", sized(half + 1)), TypeRef::Error);
    assert_eq!(expand("Never", sized(2 * MAX_TYPE_REF_NODES)), leaf());
}

/// The tree of names of a resolved type holds at most the same number of nodes.
/// The resolved type shares what repeats, so it has no error.
#[test]
fn a_type_that_shares_its_parts_has_no_tree_above_the_limit() {
    use std::fmt::Write as _;
    let mut declarations = String::from(
        "class Three<T, U, V>\n\
         class Four<T, U, V, W>\n\
         typealias D0 = A\n\
         typealias Def<T> = Box<T & Any>\n",
    );
    // `Dn` is a tree of 2^(n+1) - 1 nodes, and `D11` is one below the limit.
    for level in 1..=12 {
        let inner = level - 1;
        writeln!(
            declarations,
            "typealias D{level} = Pair<D{inner}, D{inner}>"
        )
        .expect("a string");
    }
    let rows = [
        ("D11", true),
        ("D12", false),
        ("Box<D11>", true),
        ("Box<Box<D11>>", false),
        ("Box<out D10>", true),
        ("Box<out D11>", false),
        ("Box<in D10>", true),
        ("Box<in D11>", false),
        ("Three<D10, D10, *>", true),
        ("Four<D10, D10, *, *>", false),
        ("() -> D11", true),
        ("(A) -> D11", false),
        ("(D11) -> A", false),
        ("D11.() -> A", false),
        ("context(D11) () -> A", false),
        ("Outer<D11>.Inner<A>", false),
        ("Outer<D10>.Inner<D10>", true),
        ("Def<D10>", true),
        ("Def<D11>", false),
    ];
    for (index, (ty, _)) in rows.iter().enumerate() {
        writeln!(declarations, "typealias Use{index} = {ty}").expect("a string");
    }
    let aliases = Aliases::new(&[&with_classes(&declarations)]);
    for (index, (ty, fits)) in rows.iter().enumerate() {
        let body = aliases.body(&format!("Use{index}"));
        assert_eq!(body.error_kind(), None, "{ty} resolves");
        let tree = body.to_type_ref(aliases.db());
        assert_eq!(tree != TypeRef::Error, *fits, "{ty}");
    }
}
