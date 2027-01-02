// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the arguments of a typealias take the place of its parameters in the
//! shared graph of its type: what is kept, what is shared and what is counted.

use std::fmt::Write as _;
use std::sync::Arc;

use vlie_declarations_kotlin::{
    AliasError, ExpandedAliasType, ExpandedTypeArg, MAX_ALIAS_EXPANSION_NODES,
};
use vlie_type_model::Nullability;

use crate::expansion_support::{Aliases, show};

const CLASSES: &str = "package p\n\
    class A\n\
    class B\n\
    class Box<T>\n\
    class Pair<T, U>\n\
    class Wide<T>\n";

fn aliases(declarations: &str) -> Aliases {
    Aliases::new(&[&format!("{CLASSES}{declarations}")])
}

/// The type in the invariant argument `index` of the class `ty`.
fn argument<'a, 'db>(
    ty: &'a ExpandedAliasType<'db>,
    index: usize,
) -> &'a Arc<ExpandedAliasType<'db>> {
    let ExpandedAliasType::Class { args, .. } = ty else {
        panic!("a class: {ty:?}");
    };
    let ExpandedTypeArg::Invariant(ty) = &args[index] else {
        panic!("an invariant argument: {:?}", args[index]);
    };
    ty
}

/// An application that gives each parameter to itself changes nothing, so it
/// shares the type of the alias it applies. Any other one builds a new type.
#[test]
fn an_application_to_the_same_parameters_shares_the_type() {
    let aliases = aliases(
        "typealias Base<T, U> = Pair<Box<T>, Box<U>>\n\
         typealias Same<T, U> = Base<T, U>\n\
         typealias Swapped<T, U> = Base<U, T>\n\
         typealias Renamed<X, Y> = Base<X, Y>\n\
         typealias Lifted<T, U> = Base<T?, U>\n\
         typealias Projected<T, U> = Base<out T, U>\n\
         typealias Partial<T> = Base<T>\n\
         typealias Closed = Pair<A, B>\n\
         typealias ClosedAgain = Closed\n",
    );
    let base = aliases.body("Base");
    assert!(Arc::ptr_eq(&base, &aliases.body("Same")), "the same type");
    for (alias, expected) in [
        ("Swapped", "p.Pair<p.Box<U>, p.Box<T>>"),
        ("Renamed", "p.Pair<p.Box<X>, p.Box<Y>>"),
        ("Lifted", "p.Pair<p.Box<T?>, p.Box<U>>"),
        ("Projected", "p.Pair<p.Box<out T>, p.Box<U>>"),
        ("Partial", "p.Pair<p.Box<T>, p.Box<<error>>>"),
    ] {
        let body = aliases.body(alias);
        assert!(!Arc::ptr_eq(&base, &body), "{alias} has its own type");
        assert_eq!(show(aliases.db(), &body), expected, "{alias}");
    }
    let (closed, again) = (aliases.body("Closed"), aliases.body("ClosedAgain"));
    assert!(Arc::ptr_eq(&closed, &again), "nothing to replace");
}

/// A nullable use of an alias copies its root and shares everything below.
#[test]
fn a_nullable_use_copies_only_the_root() {
    let aliases = aliases(
        "typealias Base<T> = Box<Box<T>>\n\
         typealias Maybe<T> = Base<T>?\n\
         typealias MaybeAgain<T> = Maybe<T>?\n",
    );
    let (base, maybe) = (aliases.body("Base"), aliases.body("Maybe"));
    assert_eq!(show(aliases.db(), &maybe), "p.Box<p.Box<T>>?");
    assert!(Arc::ptr_eq(argument(&base, 0), argument(&maybe, 0)));
    assert!(
        Arc::ptr_eq(&maybe, &aliases.body("MaybeAgain")),
        "a nullable type made nullable is the same type"
    );
}

/// One argument in many places is one node, and its nullable form another.
#[test]
fn each_place_of_a_parameter_shares_the_argument() {
    let aliases = aliases(
        "typealias Two<T> = Pair<T, T>\n\
         typealias Mixed<T> = Pair<Pair<T, T?>, Pair<T?, T>>\n\
         typealias UseTwo = Two<Box<A>>\n\
         typealias UseMixed = Mixed<Box<A>>\n",
    );
    let two = aliases.body("UseTwo");
    assert!(Arc::ptr_eq(argument(&two, 0), argument(&two, 1)));
    assert_eq!(two.unique_node_count(), 3);

    let mixed = aliases.body("UseMixed");
    assert_eq!(
        show(aliases.db(), &mixed),
        "p.Pair<p.Pair<p.Box<p.A>, p.Box<p.A>?>, p.Pair<p.Box<p.A>?, p.Box<p.A>>>"
    );
    let (first, second) = (argument(&mixed, 0), argument(&mixed, 1));
    assert!(Arc::ptr_eq(argument(first, 0), argument(second, 1)));
    assert!(!Arc::ptr_eq(argument(first, 0), argument(first, 1)));
}

/// The same application twice in one type is made once. A different argument or
/// a nullable use is another application.
#[test]
fn a_repeated_application_is_made_once() {
    let aliases = aliases(
        "typealias Inner<T> = Pair<T, Box<T>>\n\
         typealias Same = Pair<Inner<A>, Inner<A>>\n\
         typealias Other = Pair<Inner<A>, Inner<B>>\n\
         typealias Maybe = Pair<Inner<A>, Inner<A>?>\n",
    );
    for (alias, shared, expected) in [
        (
            "Same",
            true,
            "p.Pair<p.Pair<p.A, p.Box<p.A>>, p.Pair<p.A, p.Box<p.A>>>",
        ),
        (
            "Other",
            false,
            "p.Pair<p.Pair<p.A, p.Box<p.A>>, p.Pair<p.B, p.Box<p.B>>>",
        ),
        (
            "Maybe",
            false,
            "p.Pair<p.Pair<p.A, p.Box<p.A>>, p.Pair<p.A, p.Box<p.A>>?>",
        ),
    ] {
        let body = aliases.body(alias);
        assert_eq!(show(aliases.db(), &body), expected, "{alias}");
        let same = Arc::ptr_eq(argument(&body, 0), argument(&body, 1));
        assert_eq!(same, shared, "{alias}");
    }
}

/// A chain of aliases that each name the one before twice doubles the written
/// type at every step, and adds one node to the graph.
#[test]
fn a_doubling_chain_adds_one_node_for_each_step() {
    let mut source = String::from("typealias L0<T> = Box<T>\n");
    for level in 1..=24 {
        let inner = level - 1;
        writeln!(
            source,
            "typealias L{level}<T> = Pair<L{inner}<T>, L{inner}<T>>"
        )
        .expect("a string");
    }
    source.push_str("typealias Used = L24<A>\n");
    let aliases = aliases(&source);
    for level in [1, 12, 24] {
        let body = aliases.body(&format!("L{level}"));
        // The parameter, its box, and one pair for each step.
        assert_eq!(body.unique_node_count(), level + 2, "L{level}");
        assert_eq!(body.max_depth(), level + 1, "L{level}");
    }
    assert_eq!(aliases.body("Used").unique_node_count(), 26);
}

/// The nodes that an application makes count toward the limit of the type that
/// it is in, in each form of type.
#[test]
fn an_application_makes_at_most_the_node_limit() {
    // Each form has two nodes, and one place for the parameter.
    for form in [
        "Box<Box<T>>",
        "Box<Box<out T>>",
        "Box<() -> T>",
        "Box<(T) -> A>",
        "Box<T?>",
        "Box<T & Any>",
    ] {
        let nodes_of_form = match form {
            // The result type `A` is one more.
            "Box<(T) -> A>" => 3,
            _ => 2,
        };
        let count = (MAX_ALIAS_EXPANSION_NODES - 8) / (2 * nodes_of_form);
        let wide = |count: usize| {
            let args = vec![form; count].join(", ");
            format!("typealias Generic<T> = Wide<{args}>\n")
        };
        let uses = "typealias Once = Generic<Box<A>>\n\
                    typealias Thrice = Wide<Generic<Box<A>>, Generic<Box<B>>, Generic<B>>\n";
        let aliases = aliases(&format!("{}{uses}", wide(count)));
        assert_eq!(aliases.body("Once").error_kind(), None, "{form} once");
        assert_eq!(
            aliases.body("Thrice").error_kind(),
            Some(AliasError::LimitExceeded),
            "{form} three times"
        );
    }
}

/// The parameters of an enclosing class and the errors inside a type are no
/// parameters of the alias, so an application keeps them.
#[test]
fn an_application_keeps_what_is_no_parameter() {
    let aliases = Aliases::new(&["package p\n\
        class A\n\
        class Box<T>\n\
        class Pair<T, U>\n\
        class Outer<E> {\n\
            inner class Inner<U>\n\
            typealias Own<T> = Pair<Inner<T>, Missing>\n\
            typealias Used = Own<A>\n\
            typealias Maybe<T> = Inner<T>?\n\
            typealias UsedMaybe = Maybe<A>\n\
        }\n"]);
    for (alias, expected) in [
        ("Outer.Own", "p.Pair<p.Outer<E>.Inner<T>, <error>>"),
        ("Outer.Used", "p.Pair<p.Outer<E>.Inner<p.A>, <error>>"),
        ("Outer.UsedMaybe", "p.Outer<E>.Inner<p.A>?"),
    ] {
        assert_eq!(aliases.text(alias), expected, "{alias}");
    }
}

/// The nullability of a place adds to that of the argument and never removes it.
#[test]
fn an_applied_type_is_nullable_when_the_place_or_the_argument_is() {
    let aliases = aliases(
        "typealias Plain<T> = Box<T>\n\
         typealias Opt<T> = Box<T?>\n\
         typealias PP = Plain<A>\n\
         typealias PN = Plain<A?>\n\
         typealias NP = Opt<A>\n\
         typealias NN = Opt<A?>\n",
    );
    for (alias, expected) in [
        ("PP", Nullability::NotNull),
        ("PN", Nullability::Nullable),
        ("NP", Nullability::Nullable),
        ("NN", Nullability::Nullable),
    ] {
        let body = aliases.body(alias);
        let ExpandedAliasType::Class { nullable, .. } = argument(&body, 0).as_ref() else {
            panic!("{alias}: {body:?}");
        };
        assert_eq!(*nullable, expected, "{alias}");
    }
}
