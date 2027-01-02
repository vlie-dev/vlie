// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The enclosing type an inner class gets in the expansion of a typealias:
//! from the written qualifier, or from the class around the alias through its
//! superclasses. The expected types follow from the supertype clauses by hand.

use vlie_declarations_kotlin::MAX_ALIAS_EXPANSION_NODES;

use crate::alias_support::World;

/// The Java classes every case here inherits from.
const OUTER: &str = r"package j;
public class Outer<T> {
    public class Inner {}
    public class Own<V> {}
    public static class Nested {}
    public class Parent<U> {
        public class Child {}
    }
}
";

const PLAIN: [(&str, &str); 4] = [
    ("j/Outer.java", OUTER),
    ("j/Box.java", "package j;\npublic class Box<X> {}\n"),
    ("j/Tag.java", "package j;\npublic class Tag {}\n"),
    ("j/Two.java", "package j;\npublic class Two {}\n"),
];

fn world(files: &[(&str, &str)]) -> World {
    let all: Vec<(&str, &str)> = PLAIN.iter().chain(files).copied().collect();
    World::new(&all)
}

/// Each argument form a Java `extends` clause writes reaches the enclosing type
/// of an inner class that Kotlin code inherits.
#[test]
fn an_inherited_inner_class_takes_the_arguments_of_a_java_extends_clause() {
    for (clause, expected) in [
        ("Outer<Tag>", "j:Outer<j:Tag>.Inner"),
        ("Outer<Box<Tag>>", "j:Outer<j:Box<j:Tag>>.Inner"),
        ("Outer<Box<Box<Tag>>>", "j:Outer<j:Box<j:Box<j:Tag>>>.Inner"),
        ("Outer<Box<?>>", "j:Outer<j:Box<*>>.Inner"),
        (
            "Outer<Box<? extends Tag>>",
            "j:Outer<j:Box<out j:Tag>>.Inner",
        ),
        ("Outer<Box<? super Tag>>", "j:Outer<j:Box<in j:Tag>>.Inner"),
        (
            "Outer<Box<? extends Box<? super Tag>>>",
            "j:Outer<j:Box<out j:Box<in j:Tag>>>.Inner",
        ),
        ("Outer<Tag[]>", "j:Outer<j:Tag[]>.Inner"),
        ("Outer<Tag[][]>", "j:Outer<j:Tag[][]>.Inner"),
        ("Outer<Box<Tag>[]>", "j:Outer<j:Box<j:Tag>[]>.Inner"),
        ("Outer<int[]>", "j:Outer<int[]>.Inner"),
        ("Outer<Missing>", "j:Outer<unresolved>.Inner"),
        ("Outer", "j:Outer.Inner"),
    ] {
        let java = format!("package j;\npublic class Base extends {clause} {{}}\n");
        let world = world(&[
            ("j/Base.java", &java),
            (
                "p/Use.kt",
                "package p\nclass K : j.Base() { typealias A = Inner }\n",
            ),
        ]);
        let found = world.at("p/Use.kt", "p:K").expansion("A");
        assert_eq!(found, expected, "`extends {clause}`");
    }
}

/// The same for the arguments of a Kotlin supertype, which states for each type
/// whether it is nullable.
#[test]
fn an_inherited_inner_class_takes_the_arguments_of_a_kotlin_supertype() {
    for (supertype, expected) in [
        ("Outer<Tag>", "j:Outer<j:Tag>.Inner"),
        ("Outer<Tag?>", "j:Outer<j:Tag?>.Inner"),
        ("Outer<Box<Tag?>?>", "j:Outer<j:Box<j:Tag?>?>.Inner"),
        ("Outer<Box<*>>", "j:Outer<j:Box<*>>.Inner"),
        ("Outer<Box<out Tag>>", "j:Outer<j:Box<out j:Tag>>.Inner"),
        ("Outer<Box<in Tag?>>", "j:Outer<j:Box<in j:Tag?>>.Inner"),
        ("Outer<(Tag) -> Two>", "j:Outer<((j:Tag) -> j:Two)>.Inner"),
        ("Outer<() -> Two?>", "j:Outer<(() -> j:Two?)>.Inner"),
        (
            "Outer<(Tag, Box<Two>) -> Two>",
            "j:Outer<((j:Tag, j:Box<j:Two>) -> j:Two)>.Inner",
        ),
        (
            "Outer<suspend Tag.(Two) -> Two>",
            "j:Outer<(suspend j:Tag.(j:Two) -> j:Two)>.Inner",
        ),
        (
            "Outer<((Tag) -> Two)?>",
            "j:Outer<((j:Tag) -> j:Two)?>.Inner",
        ),
        ("Outer<Missing>", "j:Outer<unresolved>.Inner"),
        ("Outer<Box<Missing>>", "j:Outer<j:Box<unresolved>>.Inner"),
    ] {
        let kotlin =
            format!("package p\nimport j.*\nclass K : {supertype}() {{ typealias A = Inner }}\n");
        let world = world(&[("p/Use.kt", &kotlin)]);
        let found = world.at("p/Use.kt", "p:K").expansion("A");
        assert_eq!(found, expected, "`: {supertype}()`");
    }
}

/// The type parameters of a class on the way are replaced by what its subclass
/// gives them, and those of the class around the alias stay.
#[test]
fn type_arguments_pass_through_a_chain_of_superclasses() {
    let world = world(&[(
        "p/Use.kt",
        r"package p
import j.*
open class One<X> : Outer<X>()
open class Wrapped<X> : Outer<Box<X>>()
open class Swapped<X, Y> : One<Y>()
open class Nullable<X> : One<X?>()
open class Lambda<X> : Outer<(X) -> Box<X>>()
class KOne : One<Tag>() { typealias A = Inner }
class KWrapped : Wrapped<Tag>() { typealias A = Inner }
class KSwapped : Swapped<Tag, Two>() { typealias A = Own<Tag> }
class KNullable : Nullable<Tag>() { typealias A = Inner }
class KLambda : Lambda<Tag>() { typealias A = Inner }
class KOpen<Z> : Wrapped<Z>() { typealias A = Inner }
class KTooFew : Swapped<Tag>() { typealias A = Inner }
class KNone : One() { typealias A = Inner }
",
    )]);
    for (class, expected) in [
        ("p:KOne", "j:Outer<j:Tag>.Inner"),
        ("p:KWrapped", "j:Outer<j:Box<j:Tag>>.Inner"),
        ("p:KSwapped", "j:Outer<j:Two>.Own<j:Tag>"),
        ("p:KNullable", "j:Outer<j:Tag?>.Inner"),
        ("p:KLambda", "j:Outer<((j:Tag) -> j:Box<j:Tag>)>.Inner"),
        ("p:KOpen", "j:Outer<j:Box<Z@p:KOpen>>.Inner"),
        ("p:KTooFew", "j:Outer<unresolved>.Inner"),
        ("p:KNone", "j:Outer<unresolved>.Inner"),
    ] {
        let found = world.at("p/Use.kt", class).expansion("A");
        assert_eq!(found, expected, "{class}");
    }
}

/// Inside the class that declares it, an inner class has that class's own type
/// parameters. A nested class that isn't inner has no enclosing type.
#[test]
fn an_inner_class_inside_its_own_class_keeps_the_class_parameters() {
    let world = World::new(&[(
        "p/Use.kt",
        r"package p
class Tag
class Outer<T> {
    inner class Inner<U> {
        inner class Deep { typealias FromDeep = Deep; typealias Up = Inner<Tag> }
    }
    class Nested<V> { inner class In; typealias FromNested = In }
    typealias A = Inner<Tag>
    typealias N = Nested<Tag>
}
",
    )]);
    for (class, alias, expected) in [
        ("p:Outer", "A", "p:Outer<T@p:Outer>.Inner<p:Tag>"),
        ("p:Outer", "N", "p:Outer.Nested<p:Tag>"),
        (
            "p:Outer.Inner.Deep",
            "FromDeep",
            "p:Outer<T@p:Outer>.Inner<U@p:Outer.Inner>.Deep",
        ),
        (
            "p:Outer.Inner.Deep",
            "Up",
            "p:Outer<T@p:Outer>.Inner<p:Tag>",
        ),
        (
            "p:Outer.Nested",
            "FromNested",
            "p:Outer.Nested<V@p:Outer.Nested>.In",
        ),
    ] {
        let found = world.at("p/Use.kt", class).expansion(alias);
        assert_eq!(found, expected, "`{alias}` in {class}");
    }
}

/// A written qualifier gives the enclosing type, each class with its own
/// arguments.
#[test]
fn a_written_qualifier_gives_the_enclosing_type() {
    let world = world(&[(
        "p/Use.kt",
        r"package p
import j.Outer
import j.Outer as Renamed
import j.Tag
import j.Two
typealias Simple = Outer<Tag>.Inner
typealias Arguments = Outer<Tag>.Own<Two>
typealias Deep = Outer<Tag>.Parent<Two>.Child
typealias Qualified = j.Outer<Tag>.Parent<Two>.Child
typealias ViaRename = Renamed<Tag>.Inner
typealias NoArguments = Outer.Inner
typealias Static = Outer.Nested
typealias OfParameter<X> = Outer<X>.Own<X?>
typealias Maybe = Outer<Tag?>.Inner?
",
    )]);
    let site = world.at("p/Use.kt", "");
    for (alias, expected) in [
        ("Simple", "j:Outer<j:Tag>.Inner"),
        ("Arguments", "j:Outer<j:Tag>.Own<j:Two>"),
        ("Deep", "j:Outer<j:Tag>.Parent<j:Two>.Child"),
        ("Qualified", "j:Outer<j:Tag>.Parent<j:Two>.Child"),
        ("ViaRename", "j:Outer<j:Tag>.Inner"),
        ("NoArguments", "j:Outer.Inner"),
        ("Static", "j:Outer.Nested"),
        ("OfParameter", "j:Outer<X>.Own<X?>"),
        ("Maybe", "j:Outer<j:Tag?>.Inner?"),
    ] {
        assert_eq!(site.expansion(alias), expected, "`{alias}`");
    }
}

/// A qualifier whose first class is itself inner gets the enclosing type that
/// its simple name has there.
#[test]
fn an_inner_class_that_starts_a_qualifier_has_an_implicit_enclosing_type() {
    let world = world(&[(
        "p/Use.kt",
        r"package p
import j.*
class K : Outer<Tag>() { typealias A = Parent<Two>.Child }
class G<T> {
    inner class P<U> { inner class C }
    typealias A = P<Tag>.C
}
",
    )]);
    for (class, expected) in [
        ("p:K", "j:Outer<j:Tag>.Parent<j:Two>.Child"),
        ("p:G", "p:G<T@p:G>.P<j:Tag>.C"),
    ] {
        let found = world.at("p/Use.kt", class).expansion("A");
        assert_eq!(found, expected, "{class}");
    }
}

/// A superclass that is an inner class keeps the enclosing arguments of the
/// clause, level by level, and a raw one has none.
#[test]
fn an_inner_superclass_keeps_the_enclosing_arguments_of_its_clause() {
    for (clause, expected) in [
        (
            "Outer<Tag>.Parent<Two>",
            "j:Outer<j:Tag>.Parent<j:Two>.Child",
        ),
        (
            "Outer<Box<Tag>>.Parent<Two[]>",
            "j:Outer<j:Box<j:Tag>>.Parent<j:Two[]>.Child",
        ),
        ("Outer<X>.Parent<Two>", "j:Outer<j:Tag>.Parent<j:Two>.Child"),
        ("Outer<Two>.Parent<X>", "j:Outer<j:Two>.Parent<j:Tag>.Child"),
        ("Outer.Parent", "j:Outer.Parent.Child"),
    ] {
        let java = format!(
            "package j;\npublic class Base<X> extends {clause} {{\n  \
             public Base(Outer o) {{ o.super(); }}\n}}\n"
        );
        let world = world(&[
            ("j/Base.java", &java),
            (
                "p/Use.kt",
                "package p\nclass K : j.Base<j.Tag>(j.Outer()) { typealias A = Child }\n",
            ),
        ]);
        let found = world.at("p/Use.kt", "p:K").expansion("A");
        assert_eq!(found, expected, "`extends {clause}`");
    }
}

/// An inner superclass named without its enclosing type takes that of the class
/// around the subclass, at every level, also where that class only inherits it.
#[test]
fn an_inner_superclass_without_a_qualifier_takes_the_surrounding_type() {
    let world = World::new(&[(
        "p/Use.kt",
        r"package p
class Tag
class Two
open class Host<H> {
    open inner class Parent<U> { inner class Child }
    open inner class Passes : Parent<H>()
    inner class Own : Parent<Tag>() { typealias A = Child }
    inner class Chain : Passes() { typealias A = Child }
    open inner class Level { open inner class Lower<L> { inner class Leaf } }
}
open class Sub<S> : Host<S>() {
    inner class Inherits : Parent<Two>() { typealias A = Child }
    inner class Chain2 : Passes() { typealias A = Child }
}
class Fixed : Host<Tag>() {
    inner class Chain3 : Passes() { typealias A = Child }
    inner class Mid : Level() {
        inner class Last : Lower<Two>() { typealias A = Leaf }
    }
}
",
    )]);
    for (class, expected) in [
        ("p:Host.Own", "p:Host<H@p:Host>.Parent<p:Tag>.Child"),
        ("p:Host.Chain", "p:Host<H@p:Host>.Parent<H@p:Host>.Child"),
        ("p:Sub.Inherits", "p:Host<S@p:Sub>.Parent<p:Two>.Child"),
        ("p:Sub.Chain2", "p:Host<S@p:Sub>.Parent<S@p:Sub>.Child"),
        ("p:Fixed.Chain3", "p:Host<p:Tag>.Parent<p:Tag>.Child"),
        ("p:Fixed.Mid.Last", "p:Host<p:Tag>.Level.Lower<p:Two>.Leaf"),
    ] {
        let found = world.at("p/Use.kt", class).expansion("A");
        assert_eq!(found, expected, "{class}");
    }
}

/// An argument that names a parameter of a class around the subclass is replaced
/// by what the surrounding type gives it, at any depth of the argument.
#[test]
fn an_argument_of_the_surrounding_class_is_replaced() {
    for (argument, expected) in [
        ("H", "j:Tag"),
        ("H?", "j:Tag?"),
        ("Box<H>", "j:Box<j:Tag>"),
        ("Box<out H>", "j:Box<out j:Tag>"),
        ("(H) -> H", "((j:Tag) -> j:Tag)"),
    ] {
        let kotlin = format!(
            "package p\nimport j.*\n\
             open class Host<H> {{ open inner class Sub : Outer<{argument}>() }}\n\
             class Leaf : Host<Tag>() {{ inner class K : Sub() {{ typealias A = Inner }} }}\n\
             class Free<F> : Host<F>() {{ inner class K : Sub() {{ typealias A = Inner }} }}\n"
        );
        let world = world(&[("p/Use.kt", &kotlin)]);
        let fixed = world.at("p/Use.kt", "p:Leaf.K").expansion("A");
        assert_eq!(fixed, format!("j:Outer<{expected}>.Inner"), "`{argument}`");
        let free = world.at("p/Use.kt", "p:Free.K").expansion("A");
        let expected = expected.replace("j:Tag", "F@p:Free");
        assert_eq!(
            free,
            format!("j:Outer<{expected}>.Inner"),
            "open `{argument}`"
        );
    }
}

/// An enclosing type expands within the node limit of every other expansion:
/// one argument less fits, and one more is an error and no partial type.
#[test]
fn an_enclosing_type_counts_against_the_node_limit() {
    let expansion = |parameters: usize, own: bool| {
        let names: Vec<String> = (0..parameters).map(|index| format!("P{index}")).collect();
        let (head, supertype) = if own {
            (format!("<{}>", names.join(", ")), "Wide<Tag>()".to_owned())
        } else {
            let args = vec!["Tag"; parameters].join(", ");
            (String::new(), format!("Wide<Many<{args}>>()"))
        };
        let kotlin = format!(
            "package p\nclass Tag\nclass Many<M>\nopen class Wide<W> {{ inner class In }}\n\
             class K{head} : {supertype} {{ typealias A = In }}\n"
        );
        let world = World::new(&[("p/Use.kt", &kotlin)]);
        world.at("p/Use.kt", "p:K").expansion("A")
    };
    for own in [false, true] {
        // The nodes that aren't the arguments under test: the inner class, its
        // outer class, and what the supertype clause writes around them.
        let fits: Vec<bool> = (0..12)
            .map(|extra| expansion(MAX_ALIAS_EXPANSION_NODES - extra, own) != "limitexceeded")
            .collect();
        let first = fits
            .iter()
            .position(|fits| *fits)
            .expect("a type that fits");
        assert!(
            first > 0,
            "{MAX_ALIAS_EXPANSION_NODES} arguments and a class fit, own: {own}"
        );
        assert!(
            fits[first..].iter().all(|fits| *fits),
            "a smaller type fits wherever a larger one does, own: {own}: {fits:?}"
        );
    }
}
