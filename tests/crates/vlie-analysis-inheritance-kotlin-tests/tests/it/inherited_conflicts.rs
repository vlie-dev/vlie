// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which inherited members a class has to settle itself, when several of its
//! supertypes have one of the same signature. The verdicts are those of
//! kotlinc 2.5.0 for the same declarations.

use vlie_analysis_inheritance_kotlin::semantic::inheritance::KotlinOverrideRulesCheck as Check;
use vlie_diagnostics::DiagnosticKind::{
    self, KAbstractMemberNotImplemented as Missing, KInheritedMemberConflict as Conflict,
};

use crate::case::kotlin;

/// Supertypes with a method `take(String)`, or `take(T)` for a `T` that the
/// subtype gives. An `I` marks an interface and a `C` a class, `Asks` an
/// abstract method and `Gives` an implemented one.
const SUPERTYPES: &str = "
    interface IAsks { fun take(t: String) }
    interface IGives { fun take(t: String) {} }
    interface IGives2 { fun take(t: String) {} }
    interface IAsksT<T> { fun take(t: T) }
    interface IAsksT2<T> { fun take(t: T) }
    interface IGivesT<T> { fun take(t: T) {} }
    interface IGivesT2<T> { fun take(t: T) {} }
    interface IAsksString : IAsksT<String>
    interface IGivesString : IGivesT<String>
    interface IAsksPassed<U> : IAsksT<U>
    interface IGivesPassed<U> : IGivesT<U>
    interface IBelow : IAsks
    interface IOverrides : IGives { override fun take(t: String) {} }
    interface IReopens : IGives { override fun take(t: String) }
    interface IOther<T> { fun take(t: String) {} }
    abstract class CAsks { abstract fun take(t: String) }
    abstract class CAsksT<T> { abstract fun take(t: T) }
    open class CGives { open fun take(t: String) {} }
    open class CFinal { fun take(t: String) {} }
    open class CGivesT<T> { open fun take(t: T) {} }
    open class CGivesAny { open fun take(t: Any) {} }
    open class CExtension { fun String.take() {} }
    abstract class CBelowGives : IGives
    abstract class CBelowGivesT : IGivesT<String>
    abstract class CBelowAsksT : IAsksT<String>
    abstract class CGenericBelowGives<T> : IGives";

/// Each declaration of `A` with the supertypes is reported for `kind`, with
/// the name of the method.
#[track_caller]
fn report(kind: DiagnosticKind, declarations: &[&str]) {
    for declaration in declarations {
        let marked = declaration.replacen(" A ", " «A» ", 1);
        assert_ne!(&marked, declaration, "a name to mark");
        kotlin(&marked)
            .and_kotlin(SUPERTYPES)
            .reports(Check, [(kind, &["A", "take"][..])]);
    }
}

#[track_caller]
fn are_clean(declarations: &[&str]) {
    for declaration in declarations {
        kotlin(declaration).and_kotlin(SUPERTYPES).is_clean(Check);
    }
}

#[test]
fn two_interfaces_with_an_implementation_between_them_conflict() {
    report(
        Conflict,
        &[
            "class A : IAsks, IGives",
            "class A : IGives, IAsks",
            "class A : IGives, IGives2",
            "class A : IBelow, IGives",
            "class A : IOverrides, IGives2",
            "class A : IReopens, IGives2",
            "object A : IGives, IGives2",
            "open class A : IAsks, IGives",
            "abstract class A : IAsks, IGives",
            "sealed class A : IGives, IGives2",
            "interface A : IAsks, IGives",
            "interface A : IGives, IGives2",
            "class A : IGives, IGives2 { fun take(t: Int) {} }",
        ],
    );
}

#[test]
fn an_override_settles_what_it_overrides() {
    are_clean(&[
        "class A : IGives, IOverrides",
        "class A : IOverrides, IGives",
        "class A : IGives, IGives2 { override fun take(t: String) {} }",
        "abstract class A : IGives, IGives2 { abstract override fun take(t: String) }",
    ]);
    report(
        Missing,
        &["class A : IReopens", "class A : IReopens, IGives"],
    );
}

#[test]
fn a_superclass_implementation_settles_only_abstract_members() {
    are_clean(&[
        "class A : CGives(), IAsks",
        "class A : CFinal(), IAsks",
        "class A : CGives(), IReopens",
        "class A : CGives(), IAsksT<String>",
        "class A : IAsksT<String>, CGives()",
        "class A : CGivesT<String>(), IAsks",
    ]);
    report(
        Conflict,
        &[
            "class A : CGives(), IGives",
            "class A : CFinal(), IGives",
            "abstract class A : CGives(), IGives",
            "class A : CGivesT<String>(), IGives",
            "class A : CGivesT<String>(), IGivesT<String>",
            "class A : CGives(), IGives, IAsks",
        ],
    );
}

#[test]
fn an_implementation_of_another_signature_settles_nothing() {
    report(
        Missing,
        &[
            "class A : CGives(), IAsksT<Int>",
            "class A : CGivesAny(), IAsks",
            "class A : CGivesAny(), IAsksT<String>",
            "class A : CExtension(), IAsks",
            "class A : IAsksT<String>, IGivesT<Int>",
        ],
    );
    are_clean(&[
        "class A : CGivesAny(), IAsksT<Any>",
        "class A : CExtension(), IGives",
        "class A : IGivesT<String>, IGivesT2<Int>",
    ]);
}

#[test]
fn an_abstract_superclass_member_is_missing_beside_one_implementation() {
    report(
        Missing,
        &[
            "class A : CAsks()",
            "class A : CAsks(), IAsks",
            "class A : CAsks(), IGives",
            "class A : CAsks(), IGivesT<String>",
            "class A : CAsksT<String>(), IGives",
        ],
    );
    // Two implementations conflict whatever the superclass says.
    report(
        Conflict,
        &[
            "class A : CAsks(), IGives, IGives2",
            "class A : CAsksT<String>(), IGives, IGives2",
        ],
    );
    are_clean(&[
        "abstract class A : CAsks(), IGives",
        "abstract class A : CAsks(), IGives, IGives2",
        "sealed class A : CAsks(), IGives, IGives2",
    ]);
}

/// kotlinc takes the members that a class gives type arguments for that
/// class's own, so an implementation among them settles the abstract ones.
#[test]
fn an_implementation_settles_an_abstract_member_where_a_class_gives_its_types() {
    are_clean(&[
        "class A : IAsksT<String>, IGivesT<String>",
        "class A : IGivesT<String>, IAsksT<String>",
        "class A : IAsks, IGivesT<String>",
        "class A : IAsksT<String>, IGives",
        "class A<E> : IAsksT<E>, IGivesT<E>",
        "class A : IAsksT<String>, IAsksT2<String>, IGivesT<String>",
        "abstract class A : IAsksT<String>, IGivesT<String>",
        "object A : IAsksT<String>, IGivesT<String>",
        // Through a generic interface, which passes the argument on.
        "class A : IAsksPassed<String>, IGives",
        "class A : IGivesPassed<String>, IAsks",
        // The superclass gives the argument.
        "class A : CBelowGivesT(), IAsks",
        "class A : CBelowAsksT(), IGives",
        "class A : CBelowGivesT(), IAsksT<String>",
        // One of the abstract members has no such class above it.
        "class A : IAsksString, IAsks, IGivesT<String>",
        // The type argument isn't in the signature.
        "class A : IOther<Int>, IAsks",
    ]);
}

#[test]
fn an_interface_that_gives_the_types_settles_nothing() {
    report(
        Conflict,
        &[
            "interface A : IAsksT<String>, IGivesT<String>",
            "interface A : IAsksPassed<String>, IGives",
            "interface A : IGivesString, IAsks",
            "class A : IAsksString, IGives",
            "class A : IGivesString, IAsks",
            "class A : IAsksString, IGivesString",
            // An abstract member without a class that gives it a type.
            "class A : IAsksT<String>, IAsks, IGives",
            "class A : CBelowAsksT(), IAsks, IGives",
            // The superclass has a parameter that the interface doesn't take.
            "class A : CGenericBelowGives<Int>(), IAsks",
            "class A : CBelowGives(), IAsks",
        ],
    );
}

#[test]
fn two_implementations_conflict_whoever_gives_their_types() {
    report(
        Conflict,
        &[
            "class A : IGivesT<String>, IGivesT2<String>",
            "class A : IGivesT<String>, IGives",
            "class A : CBelowGivesT(), IGives",
            "abstract class A : IGivesT<String>, IGivesT2<String>",
            "class A : IAsksT<String>, IGivesT<String>, IGivesT2<String>",
            "class A : IAsks, IGives, IGivesT<String>",
        ],
    );
}

#[test]
fn a_member_that_only_a_class_asks_for_by_type_is_missing() {
    report(
        Missing,
        &[
            "class A : IAsksT<String>",
            "class A : IAsksString",
            "class A : IAsksPassed<String>",
            "class A : CBelowAsksT(), IAsks",
        ],
    );
    are_clean(&[
        "class A : IAsksT<String> { override fun take(t: String) {} }",
        "abstract class A : IAsksT<String>",
        "class A : CBelowGivesT()",
        "class A : IGivesPassed<String>",
    ]);
}

#[test]
fn an_enum_class_leaves_a_conflict_to_its_entries() {
    are_clean(&[
        "enum class A : IGives, IGives2 { X }",
        "enum class A : IAsks, IGives { X }",
        "enum class A : IGives, IGives2 { X { override fun take(t: String) {} } }",
    ]);
}

#[test]
fn an_expect_class_has_nothing_to_settle() {
    are_clean(&[
        "expect class A : IGives, IGives2",
        "expect class A : IAsks",
        "expect object A : IAsks, IGives",
    ]);
}

#[test]
fn a_delegate_settles_what_its_interface_has() {
    are_clean(&[
        "class A(i: IAsks) : IAsks by i",
        "class A(i: IAsks) : IAsks by i, IGives",
        "class A(i: IGives) : IGives by i, IGives2",
        "class A(i: IAsks) : IAsks by i, CGives()",
        "class A(i: IAsks) : IAsks by i, CAsks()",
        "class A(i: IAsksT<String>) : IAsksT<String> by i, IGives",
        "class A(i: IAsks, j: IGives) : IAsks by i, IGives by j {
             override fun take(t: String) {}
         }",
    ]);
    report(
        Conflict,
        &["class A (i: IAsks, j: IGives) : IAsks by i, IGives by j"],
    );
}

#[test]
fn a_java_interface_with_a_default_method_follows_the_same_rules() {
    let java = "public interface J { default void take(String t) {} }";
    let generic = "public interface J<T> { default void take(T t) {} }";
    let string = "package java.lang; public final class String {}";
    let case = |source: &str, java: &str| {
        kotlin(source)
            .and_kotlin(SUPERTYPES)
            .and_java(java)
            .and_java(string)
    };
    let conflict = [(Conflict, &["A", "take"][..])];
    case("class «A» : J, IAsks", java).reports(Check, conflict);
    case("class «A» : J, IGives", java).reports(Check, conflict);
    case("class «A» : J<String>, IGives", generic).reports(Check, conflict);
    case("class A : J<String>, IAsks", generic).is_clean(Check);
    case(
        "class A : J, IAsks { override fun take(t: String) {} }",
        java,
    )
    .is_clean(Check);
}

#[test]
fn a_property_is_settled_like_a_method() {
    let case = |source: &str| {
        kotlin(source).and_kotlin(
            "interface P { val take: Int }
             interface PGives { val take: Int get() = 1 }
             abstract class CP { abstract val take: Int }
             open class CPGives { open val take: Int = 1 }
             open class CPVar { open var take: Int = 1 }",
        )
    };
    for declaration in [
        "class «A» : P",
        "class «A» : CP()",
        "class «A» : CP(), PGives",
    ] {
        case(declaration).reports(Check, [(Missing, &["A", "take"][..])]);
    }
    for declaration in ["class «A» : P, PGives", "class «A» : CPGives(), PGives"] {
        case(declaration).reports(Check, [(Conflict, &["A", "take"][..])]);
    }
    for declaration in [
        "class A : PGives",
        "class A : CPGives(), P",
        "class A : CPVar(), P",
        "class A(override val take: Int) : P",
        "class A(override val take: Int) : CP()",
        "class A(override val take: Int) : P, PGives",
    ] {
        case(declaration).is_clean(Check);
    }
}
