// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a type argument says of the variable it meets, by the variance the
//! class declares and the one written at the use.

use super::{CLASSES, above, below, bounds, constraint, same};
use crate::capture::{Call, Types, kotlin};
use vlie_inference_constraints::Rel;
use vlie_inference_constraints::bounds::Bound;
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_salsa::TestDb;
use vlie_type_model::TypeArg;

/// The one bound `class<arg> rel class<T>` puts on `T`, or with the sides
/// changed when `var_on_left`; `None` when it puts none.
fn argument_bound<'db>(
    types: Types<'db>,
    class: &str,
    arg: TypeArg<'db>,
    rel: Rel,
    var_on_left: bool,
) -> Option<Bound<'db>> {
    let mut call = Call::new(types);
    let var = call.var();
    let of_var = types.bare(class, call.ty(var));
    let of_arg = types.applied(types.id(class), [arg]);
    let (lhs, rhs) = if var_on_left {
        (of_var, of_arg)
    } else {
        (of_arg, of_var)
    };
    let found = bounds(&call, types, lhs, rel, rhs).expect("the constraint can hold");
    assert!(found.len() <= 1, "{found:?}");
    found.first().map(|(bounded, bound)| {
        assert_eq!(*bounded, var);
        *bound
    })
}

/// `Producer<Cat> <: Producer<T>` holds for every `T` above `Cat`, and
/// `Consumer<Cat> <: Consumer<T>` for every `T` below it. An invariant class,
/// and equality, ask for the argument itself.
#[test]
fn a_bare_argument_bounds_the_variable_by_the_declared_variance() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let cat = types.class("Cat");
    let cases = [
        ("Producer", Rel::Subtype, false, above(cat)),
        ("Producer", Rel::Subtype, true, below(cat)),
        ("Consumer", Rel::Subtype, false, below(cat)),
        ("Consumer", Rel::Subtype, true, above(cat)),
        ("Box", Rel::Subtype, false, same(cat)),
        ("Box", Rel::Subtype, true, same(cat)),
        ("Producer", Rel::Equal, false, same(cat)),
        ("Consumer", Rel::Equal, false, same(cat)),
        ("Box", Rel::Equal, true, same(cat)),
    ];
    for (class, rel, var_on_left, expected) in cases {
        assert_eq!(
            argument_bound(types, class, TypeArg::Invariant(cat), rel, var_on_left),
            Some(expected),
            "{class} {rel:?}, variable on the left: {var_on_left}"
        );
    }
}

/// `Producer<out Cat>` is `Producer<Cat>`, and `Producer<*>` is
/// `Producer<out Any?>`. `Box<*>` would need a capture to be a `Box<T>`, so
/// it says nothing.
#[test]
fn a_projection_meets_the_declared_variance_as_it_is_written() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let cat = types.class("Cat");
    let cases = [
        ("Producer", TypeArg::Covariant(cat), Some(above(cat))),
        ("Producer", TypeArg::Star, Some(above(types.any_nullable()))),
        ("Consumer", TypeArg::Contravariant(cat), Some(below(cat))),
        ("Box", TypeArg::Star, None),
    ];
    for (class, arg, expected) in cases {
        assert_eq!(
            argument_bound(types, class, arg.clone(), Rel::Subtype, false),
            expected,
            "{class}<{arg:?}>"
        );
    }
}

/// `*` stands for the bounds its parameter declares: all of them, with the
/// other arguments of the same type in them.
#[test]
fn a_star_of_a_bounded_parameter_is_what_its_bounds_say() {
    let fixture = kotlin(
        "interface A
         interface B
         class Wrap<out X>
         class Multi<out T> where T : A, T : B
         class Dep<out K, out V : Wrap<K>>
         class Key",
    );
    let types = Types::of(&fixture);
    let (a, b, key) = (types.class("A"), types.class("B"), types.class("Key"));
    assert_eq!(
        argument_bound(types, "Multi", TypeArg::Star, Rel::Subtype, false),
        Some(above(types.both(a, b)))
    );

    let mut call = Call::new(types);
    let (k, v) = (call.var(), call.var());
    let dep = |args| types.applied(types.id("Dep"), args);
    let lhs = dep([TypeArg::Invariant(key), TypeArg::Star]);
    let rhs = dep([k, v].map(|var| TypeArg::Invariant(call.ty(var))));
    assert_eq!(
        bounds(&call, types, lhs, Rel::Subtype, rhs),
        Some(vec![(k, above(key)), (v, above(types.bare("Wrap", key)))])
    );
}

/// A projection of the argument that a star's bound names goes into that
/// bound: `*` for `V : Box<K>` beside `out Num` is a `Box<out Num>`, and a
/// projection that the bound's own can't hold gives `Box<*>`.
#[test]
fn a_star_keeps_the_projections_of_the_arguments_its_bound_names() {
    let fixture = kotlin(
        "class Box<T>
         class Contra<in T>
         class Dep<K, out V : Box<K>>
         class DepContra<K, out V : Box<in K>>
         class SelfBox<out T : Box<T>>
         class SelfContra<out T : Contra<T>>
         open class Num
         class Sub : Num()",
    );
    let types = Types::of(&fixture);
    let (num, sub) = (types.class("Num"), types.class("Sub"));
    let any = types.any_nullable();
    let star = |owner: &str, first| {
        let mut call = Call::new(types);
        let v = call.var();
        let owner = types.id(owner);
        let lhs = types.applied(owner, [first, TypeArg::Star]);
        let rhs = types.applied(owner, [TypeArg::Star, TypeArg::Invariant(call.ty(v))]);
        let found = bounds(&call, types, lhs, Rel::Subtype, rhs).expect("the constraint can hold");
        let [(var, bound)] = found[..] else {
            panic!("one bound: {found:?}");
        };
        assert_eq!(var, v);
        bound
    };
    let cases = [
        ("Dep", TypeArg::Star, types.out("Box", any)),
        ("Dep", TypeArg::Covariant(num), types.out("Box", num)),
        ("Dep", TypeArg::Contravariant(sub), types.in_("Box", sub)),
        ("DepContra", TypeArg::Star, types.star("Box")),
        (
            "DepContra",
            TypeArg::Contravariant(sub),
            types.in_("Box", sub),
        ),
        ("DepContra", TypeArg::Covariant(num), types.star("Box")),
    ];
    for (owner, first, expected) in cases {
        assert_eq!(
            star(owner, first.clone()),
            above(expected),
            "{owner}<{first:?}, *>"
        );
    }
    // A bound of itself ends at the star of its own class.
    for (owner, expected) in [
        ("SelfBox", types.out("Box", any)),
        ("SelfContra", types.star("Contra")),
    ] {
        assert_eq!(
            argument_bound(types, owner, TypeArg::Star, Rel::Subtype, false),
            Some(above(expected)),
            "{owner}<*>"
        );
    }
}

/// A `java.util.List` is Kotlin's `List` and `MutableList` under another
/// name, and it is the Kotlin class that says the variance.
#[test]
fn a_mapped_class_reduces_by_the_variance_of_its_kotlin_class() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin(
        "package kotlin.collections
         class Dog
         interface List<out E>
         interface MutableList<E> : List<E>",
    );
    db.add_java("package java.util; public interface List<E> {}");
    db.seal_workspace();
    let fixture = (db, file);
    let types = Types::of(&fixture);
    let class = |package: &str, name: &str| {
        vlie_declaration_index::workspace_type_index(types.db).lookup(package, name)[0]
    };
    let list = class("kotlin.collections", "List");
    let mutable = class("kotlin.collections", "MutableList");
    let java = class("java.util", "List");
    let dog = types.applied(class("kotlin.collections", "Dog"), []);
    let mut call = Call::new(types);
    let var = call.var();
    let t = call.ty(var);
    let of = |base, arg| types.applied(base, [TypeArg::Invariant(arg)]);
    let cases = [
        (of(mutable, dog), of(list, t), above(dog)),
        (of(java, dog), of(list, t), above(dog)),
        (of(list, t), of(java, dog), below(dog)),
        (of(java, dog), of(mutable, t), same(dog)),
    ];
    for (lhs, rhs, expected) in cases {
        assert_eq!(
            bounds(&call, types, lhs, Rel::Subtype, rhs),
            Some(vec![(var, expected)]),
            "{lhs:?} <: {rhs:?}"
        );
    }
}

/// Where equality would contradict `Cat = Dog`, the variance leaves room for
/// a type both arguments agree with.
#[test]
fn two_arguments_of_one_variable_solve_to_what_the_variance_allows() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let cases = [
        ("Producer", ["Cat", "Dog"], Some("Animal")),
        ("Consumer", ["Animal", "Cat"], Some("Cat")),
        ("Box", ["Cat", "Dog"], None),
    ];
    for (class, args, expected) in cases {
        let mut call = Call::new(types);
        let var = call.var();
        let target = types.bare(class, call.ty(var));
        for arg in args {
            let argument = types.bare(class, types.class(arg));
            let c = constraint(argument, Rel::Subtype, target);
            assert!(call.session.add_constraint(types.db, &KotlinPolicy, c));
        }
        let solved = call.solve(var);
        assert_eq!(call.session.inconsistent, expected.is_none(), "{class}");
        if expected.is_some() {
            assert_eq!(solved, expected.map(|name| types.class(name)), "{class}");
        }
    }
}

/// Kotlin knows no raw type: `JList` without arguments is below `JList<T>`
/// for no `T`, and no conversion is unchecked.
#[test]
fn a_java_class_without_its_arguments_is_no_parameterization_of_it() {
    use vlie_inference_constraints::{InferencePolicy, Reduced};

    let mut db = TestDb::new();
    db.add_java(
        "public class JList<E> {}
         public class JArrayList<E> extends JList<E> {}
         public class JItem {}",
    );
    let (_, file) = db.add_kotlin("class KtBox<T>");
    db.seal_workspace();
    let fixture = (db, file);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let item = types.class("JItem");
    let raw = types.class("JList");
    let of_var = types.bare("JList", call.ty(var));
    let found = |lhs, rel, rhs| {
        let mut out = Reduced::default();
        let mut unchecked = false;
        let c = constraint(lhs, rel, rhs);
        let holds = KotlinPolicy.reduce_with(types.db, &call.session, c, &mut out, &mut unchecked);
        assert!(!unchecked, "{c:?}");
        holds.then_some(out.bounds)
    };
    let array_list = types.bare("JArrayList", item);
    for rel in [Rel::Subtype, Rel::SubtypeUnchecked, Rel::Compatible] {
        assert_eq!(
            found(array_list, rel, of_var),
            Some(vec![(var, same(item))]),
            "{rel:?}"
        );
        assert_eq!(found(of_var, rel, raw), Some(vec![]), "{rel:?}");
        assert_eq!(found(raw, rel, of_var), None, "{rel:?}");
    }
    assert_eq!(found(raw, Rel::Equal, of_var), None);
    assert_eq!(found(of_var, Rel::Equal, raw), None);
}
