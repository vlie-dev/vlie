// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bounds on a typealias expansion, each at the last size that fits and the
//! first that doesn't, and the errors that an expansion passes on.

use std::fmt::Write as _;

use vlie_declarations_kotlin::{AliasError, MAX_ALIAS_EXPANSION_DEPTH, MAX_ALIAS_EXPANSION_NODES};

use crate::expansion_support::Aliases;

const CLASSES: &str = "package p\n\
    class A\n\
    class B\n\
    class Box<T>\n\
    class Pair<T, U>\n\
    class Wide<T>\n\
    class Outer<T> { inner class Inner<U> }\n";

fn aliases(declarations: &str) -> Aliases {
    Aliases::new(&[&format!("{CLASSES}{declarations}")])
}

/// `count` types of one node each.
fn types(count: usize) -> String {
    vec!["A"; count].join(", ")
}

/// Each type that an alias writes takes a node, and the limit holds at every
/// place that a type can stand in.
#[test]
fn a_written_type_holds_at_most_the_node_limit() {
    type Form = fn(&str) -> String;
    // Each form, with its nodes beside the types that fill it.
    let forms: [(&str, usize, Form); 9] = [
        ("type arguments", 1, |fill| format!("Wide<{fill}>")),
        ("an `out` argument", 2, |fill| {
            format!("Wide<{fill}, out A>")
        }),
        ("an `in` argument", 2, |fill| format!("Wide<{fill}, in A>")),
        ("a star takes no node", 1, |fill| format!("Wide<{fill}, *>")),
        ("context parameters", 2, |fill| {
            format!("context({fill}) () -> A")
        }),
        ("a receiver", 3, |fill| format!("context({fill}) A.() -> B")),
        ("parameters", 2, |fill| format!("({fill}) -> A")),
        ("a non-null type", 3, |fill| {
            format!("Wide<{fill}, T & Any>")
        }),
        ("a nested argument", 3, |fill| {
            format!("Wide<{fill}, Box<A>>")
        }),
    ];
    for (name, own, form) in forms {
        let fits = MAX_ALIAS_EXPANSION_NODES - own;
        for (fill, expected) in [
            (fits, None),
            (fits + 1, Some(AliasError::LimitExceeded)),
            (fits + 2, Some(AliasError::LimitExceeded)),
            (MAX_ALIAS_EXPANSION_NODES, Some(AliasError::LimitExceeded)),
        ] {
            let aliases = aliases(&format!("typealias Used<T> = {}\n", form(&types(fill))));
            assert_eq!(
                aliases.body("Used").error_kind(),
                expected,
                "{name}, {fill}"
            );
        }
    }
}

/// The classes around an inner class count as well, whether the use writes
/// them or the class around the alias gives them.
#[test]
fn the_enclosing_type_of_an_inner_class_counts_toward_the_limit() {
    let limit = MAX_ALIAS_EXPANSION_NODES;
    let written = |outer: usize, inner: usize| {
        let source = format!(
            "typealias Used = Outer<{}>.Inner<{}>\n",
            types(outer),
            types(inner)
        );
        aliases(&source).body("Used").error_kind()
    };
    assert_eq!(written(limit - 100, 1), None, "a large enclosing type");
    assert_eq!(written(limit, 1), Some(AliasError::LimitExceeded));
    assert_eq!(written(1, limit - 100), None, "a large inner type");
    // The inner class and its arguments take every node.
    assert_eq!(written(1, limit - 1), Some(AliasError::LimitExceeded));

    let implicit = |inner: usize| {
        let source = format!(
            "class Holder<T> {{\n\
             inner class Part<U>\n\
             typealias Used = Part<{}>\n\
             }}\n",
            types(inner)
        );
        aliases(&source).body("Holder.Used").error_kind()
    };
    assert_eq!(implicit(limit - 100), None, "a class in scope");
    assert_eq!(implicit(limit - 1), Some(AliasError::LimitExceeded));
}

/// The types of other aliases are shared, not built again, so only the size of
/// the whole graph shows that two large ones together are above the limit.
#[test]
fn shared_types_count_once_toward_the_size_of_the_whole() {
    let boxes = vec!["Box<A>"; 1_200].join(", ");
    let aliases = aliases(&format!(
        "typealias First = Wide<{boxes}>\n\
         typealias Second = Wide<{boxes}>\n\
         typealias Twice = Pair<First, First>\n\
         typealias Both = Pair<First, Second>\n"
    ));
    assert_eq!(aliases.body("First").unique_node_count(), 2_401);
    assert_eq!(aliases.body("Twice").unique_node_count(), 2_402);
    assert_eq!(
        aliases.body("Both").error_kind(),
        Some(AliasError::LimitExceeded)
    );
}

/// A chain of aliases goes through at most the depth limit, and a type that
/// names the end of a chain is one step longer than the longest one in it.
#[test]
fn an_alias_chain_goes_through_at_most_the_depth_limit() {
    let limit = MAX_ALIAS_EXPANSION_DEPTH;
    let mut source = String::from("typealias C0 = A\n");
    for step in 1..=limit + 2 {
        writeln!(source, "typealias C{step} = C{}", step - 1).expect("a string");
    }
    let previous = limit - 1;
    writeln!(
        source,
        "typealias Short = Pair<C{previous}, C1>\n\
         typealias Long = Pair<C{limit}, C1>\n\
         typealias LongLast = Pair<C1, C{limit}>\n\
         typealias AfterRepeat = Pair<Pair<C{previous}, C{previous}>, C1>\n\
         typealias OverRepeat = Box<AfterRepeat>"
    )
    .expect("a string");
    let aliases = aliases(&source);
    for (alias, expected) in [
        ("C1".to_owned(), None),
        (format!("C{limit}"), None),
        (format!("C{}", limit + 1), Some(AliasError::LimitExceeded)),
        (format!("C{}", limit + 2), Some(AliasError::LimitExceeded)),
        ("Short".to_owned(), None),
        ("Long".to_owned(), Some(AliasError::LimitExceeded)),
        ("LongLast".to_owned(), Some(AliasError::LimitExceeded)),
        ("AfterRepeat".to_owned(), None),
        ("OverRepeat".to_owned(), Some(AliasError::LimitExceeded)),
    ] {
        assert_eq!(aliases.body(&alias).error_kind(), expected, "{alias}");
    }
    assert_eq!(aliases.text(&format!("C{limit}")), "p.A");
}

/// Applications nest in the arguments of each other up to the same depth, and
/// any number of them stand side by side.
#[test]
fn applications_nest_up_to_the_depth_limit() {
    let limit = MAX_ALIAS_EXPANSION_DEPTH;
    let nested = |depth: usize| format!("{}A{}", "Id<".repeat(depth), ">".repeat(depth));
    let side_by_side = (0..limit * 2)
        .map(|_| "Id<A>")
        .collect::<Vec<_>>()
        .join(", ");
    let aliases = aliases(&format!(
        "typealias Id<T> = Box<T>\n\
         typealias Deepest = {}\n\
         typealias TooDeep = {}\n\
         typealias Many = Wide<{side_by_side}>\n",
        nested(limit),
        nested(limit + 1)
    ));
    let deepest = aliases.body("Deepest");
    assert_eq!(deepest.error_kind(), None);
    assert_eq!(deepest.max_depth(), limit);
    assert_eq!(
        aliases.body("TooDeep").error_kind(),
        Some(AliasError::LimitExceeded)
    );
    assert_eq!(aliases.body("Many").error_kind(), None);
}

/// A type that the alias writes itself nests up to the same depth, in each form.
#[test]
fn a_written_type_nests_up_to_the_depth_limit() {
    let limit = MAX_ALIAS_EXPANSION_DEPTH;
    for (form, open, close) in [
        ("class arguments", "Box<", ">"),
        ("projected arguments", "Box<out ", ">"),
        ("function results", "() -> ", ""),
        ("function parameters", "(", ") -> A"),
    ] {
        let nested = |depth: usize| format!("{}A{}", open.repeat(depth), close.repeat(depth));
        let aliases = aliases(&format!(
            "typealias Deepest = {}\ntypealias TooDeep = {}\n",
            nested(limit),
            nested(limit + 1)
        ));
        let deepest = aliases.body("Deepest");
        assert_eq!(deepest.error_kind(), None, "{form}");
        assert_eq!(deepest.max_depth(), limit, "{form}");
        assert_eq!(
            aliases.body("TooDeep").error_kind(),
            Some(AliasError::LimitExceeded),
            "{form}"
        );
    }
}

/// An exceeded bound ends the whole type at the alias and at each one that
/// names it. Any other error is the error of its own place only.
#[test]
fn only_an_exceeded_bound_spreads_to_the_whole_type() {
    let over = types(MAX_ALIAS_EXPANSION_NODES);
    let aliases = aliases(&format!(
        "typealias Over = Wide<{over}>\n\
         typealias OverInside = Pair<A, Over>\n\
         typealias OverTwice = Box<OverInside>\n\
         typealias Lost = Missing\n\
         typealias LostAlias = Lost\n\
         typealias LostMaybe = Lost?\n\
         typealias LostInside = Pair<A, Lost>\n\
         typealias Loop = Cycle\n\
         typealias Cycle = Loop\n\
         typealias LoopInside = Pair<A, Loop>\n"
    ));
    for (alias, expected) in [
        ("Over", Some(AliasError::LimitExceeded)),
        ("OverInside", Some(AliasError::LimitExceeded)),
        ("OverTwice", Some(AliasError::LimitExceeded)),
        ("Lost", Some(AliasError::Unresolved)),
        ("LostAlias", Some(AliasError::Unresolved)),
        ("LostMaybe", Some(AliasError::Unresolved)),
        ("LostInside", None),
        ("Loop", Some(AliasError::Recursive)),
        ("Cycle", Some(AliasError::Recursive)),
        ("LoopInside", None),
    ] {
        assert_eq!(aliases.body(alias).error_kind(), expected, "{alias}");
    }
    for alias in ["LostInside", "LoopInside"] {
        assert_eq!(aliases.text(alias), "p.Pair<p.A, <error>>", "{alias}");
    }
}
