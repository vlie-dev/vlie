// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_ide_navigation_targets::navigation_ext::type_definition;
use vlie_ide_symbol_queries::navigation::{Destination, NavTarget};
use vlie_salsa::TestDb;

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

fn starts(targets: &[NavTarget]) -> Vec<TextSize> {
    targets.iter().map(|t| t.focus_range.start()).collect()
}

fn in_workspace(destinations: Vec<Destination>) -> Vec<NavTarget> {
    destinations
        .into_iter()
        .map(|d| match d {
            Destination::Workspace(t) => t,
            Destination::Library(l) => panic!("a library destination: {l:?}"),
        })
        .collect()
}

#[test]
fn a_type_definition_follows_the_expression_and_the_declaration() {
    let text = "class Box {}\nclass A { Box field; Box make() { return field; } \
                void f() { Box local = make(); local.hashCode(); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let box_at = at(text, "Box", 0);
    for (needle, nth) in [
        ("field", 0),
        ("field", 1),
        ("make", 0),
        ("make", 1),
        ("local", 1),
    ] {
        assert_eq!(
            starts(&in_workspace(type_definition(
                db.db(),
                file,
                at(text, needle, nth)
            ))),
            [box_at],
            "{needle} #{nth}"
        );
    }
}

/// REQ-8607: type definition answers on a local's, a parameter's and a
/// for-each variable's own name, as on their uses.
#[test]
fn a_type_definition_answers_on_a_local_declaration() {
    let text = "class Box {}\nclass A { void f(Box param) { Box local = param; \
                for (Box each : new Box[0]) {} } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    for needle in ["param)", "local", "each"] {
        assert_eq!(
            starts(&in_workspace(type_definition(
                db.db(),
                file,
                at(text, needle, 0)
            ))),
            [at(text, "Box", 0)],
            "{needle}"
        );
    }
}

#[test]
fn type_definition_handles_multidimensional_arrays_and_top_level_kotlin() {
    let java = "class Box {}\n\
                class A {\n\
                  Box[][] grid;\n\
                  void f() {\n\
                    class L { Box item; Box read() { return item; } }\n\
                    Object o = new Object() { Box anonItem; };\n\
                  }\n\
                }";
    let mut db = TestDb::new();
    let file = db.add_java(java).0;
    db.seal_workspace();
    let box_at = at(java, "Box", 0);
    for needle in ["grid", "item", "anonItem"] {
        assert_eq!(
            starts(&in_workspace(type_definition(
                db.db(),
                file,
                at(java, needle, 0)
            ))),
            [box_at],
            "{needle}"
        );
    }

    let kt =
        "class Box\nfun make(): Box = Box()\nval declared: Box = Box()\nval inferred = Box()\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(kt).0;
    db.seal_workspace();
    let box_at = at(kt, "Box", 0);
    for needle in ["make", "declared", "inferred"] {
        assert_eq!(
            starts(&in_workspace(type_definition(
                db.db(),
                file,
                at(kt, needle, 0)
            ))),
            [box_at],
            "{needle}"
        );
    }
}
