// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_hir_queries::DefKind;
use vlie_ide_navigation_targets::{
    Destination, hierarchy_calls, navigation_ext, structure_links, target,
};
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_salsa::{AvailabilityLevel, Language, TestDb};

fn at(text: &str, needle: &str) -> TextSize {
    TextSize::of(&text[..text.find(needle).unwrap()])
}

#[test]
fn malformed_positions_are_distinct_from_absent_declarations() {
    let mut db = TestDb::new();
    let file = db
        .add_file_at("src/A.java", "class A {}\r\n", Language::Java)
        .0;
    db.seal_workspace();
    for input in [
        "",
        "src/A.java:",
        "src/A.java:0:1",
        "src/A.java:1:0",
        "src/A.java:one:1",
        "::A",
        "src/A.java::",
        "A#",
        "A#f(",
    ] {
        assert!(
            matches!(
                target::resolve_target(db.db(), input),
                Err(target::TargetError::Invalid)
            ),
            "{input}"
        );
    }
    for input in [
        "Unknown",
        "src/B.java::A",
        "src/A.java:2:1",
        "src/A.java:1:99",
    ] {
        assert!(
            matches!(
                target::resolve_target(db.db(), input),
                Err(target::TargetError::NotFound)
            ),
            "{input}"
        );
    }
    assert_eq!(
        target::target_path("  src/A.java::A  "),
        Some(("src/A.java", "::A"))
    );
    assert_eq!(
        target::target_path("src/A.java:1:7"),
        Some(("src/A.java", ":1:7"))
    );
    assert_eq!(target::target_path("A"), None);
    assert!(target::resolve_position(db.db(), "A").unwrap().is_none());
    let (resolved, offset) = target::resolve_position(db.db(), "src/A.java:1:7")
        .unwrap()
        .unwrap();
    assert!(resolved == file);
    assert_eq!(offset, TextSize::from(6));
    let relative = target::resolve_target_in_root(db.db(), "src/", "A.java::A").unwrap();
    assert!(relative == target::resolve_target(db.db(), "A").unwrap());
}

#[test]
fn positions_count_scalars_and_reject_line_terminators() {
    let text = "é😀\r\n界x\rZ\n";
    for (line, column, offset) in [(1, 1, 0), (1, 2, 2), (2, 1, 8), (2, 2, 11), (3, 1, 13)] {
        assert_eq!(
            target::position_offset(text, line, column),
            Some(TextSize::from(offset))
        );
    }
    for (line, column) in [
        (0, 1),
        (1, 0),
        (1, 3),
        (2, 3),
        (3, 2),
        (4, 1),
        (usize::MAX, 1),
    ] {
        assert_eq!(
            target::position_offset(text, line, column),
            None,
            "{line}:{column}"
        );
    }
}

#[test]
fn hierarchy_groups_calls_by_their_caller_and_callee() {
    for (language, text, callee, caller) in [
        (
            Language::Java,
            "class A { void leaf() {} void other() {} void call() { leaf(); other(); leaf(); } }",
            "A#leaf",
            "A#call",
        ),
        (
            Language::Kotlin,
            "fun leaf() {}\nfun other() {}\nfun call() { leaf(); other(); leaf() }",
            "leaf",
            "call",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let leaf = target::resolve_target(db.db(), callee).unwrap();
        let calling = target::resolve_target(db.db(), caller).unwrap();
        let calls = hierarchy_calls::outgoing_calls(db.db(), &calling);
        assert_eq!(
            calls
                .iter()
                .map(|call| call.item.name.as_str())
                .collect::<Vec<_>>(),
            ["leaf", "other"]
        );
        assert_eq!(calls[0].from_ranges.len(), 2);
        let ranges = &calls[0].from_ranges;
        assert!(ranges[0].start() < ranges[1].start());
        assert!(ranges.iter().all(|range| &text[*range] == "leaf"));
        let incoming = hierarchy_calls::incoming_calls(db.db(), &leaf);
        assert_eq!(incoming.len(), 1);
        assert_eq!(incoming[0].item.name, "call");
        assert_eq!(&incoming[0].from_ranges, ranges);
        assert!(hierarchy_calls::outgoing_calls(db.db(), &leaf).is_empty());
        let destinations = navigation_ext::definition(db.db(), file, ranges[0].start());
        let [Destination::Workspace(destination)] = destinations.as_slice() else {
            panic!("expected one source declaration")
        };
        assert_eq!(&text[destination.focus_range], "leaf");
        assert_eq!(
            navigation_ext::declaration(db.db(), file, ranges[0].start()),
            destinations
        );
        assert!(navigation_ext::definition(db.db(), file, TextSize::of(text)).is_empty());
    }
}

#[test]
fn type_items_and_type_definition_share_the_declaration_target() {
    let text = "class Box {} class User { Box field; }";
    let mut db = TestDb::at_availability(AvailabilityLevel::Lexical);
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert!(navigation_ext::definition(db.db(), file, at(text, "field")).is_empty());
    assert!(navigation_ext::declaration(db.db(), file, at(text, "field")).is_empty());
    db.set_availability(AvailabilityLevel::FullSemantic);
    let DefKind::Type(box_type) = target::resolve_target(db.db(), "Box").unwrap() else {
        panic!("expected type")
    };
    let item = navigation_ext::type_item(db.db(), box_type).unwrap();
    assert_eq!(item.name, "Box");
    let found = navigation_ext::type_definition(db.db(), file, at(text, "field"));
    assert_eq!(found, [item.target]);
}

#[test]
fn documentation_and_url_links_have_distinct_ranges() {
    let text = "/** {@link A} at https://example.org/a. */\nclass A {}";
    let (db, file) = TestDb::single_java(text);
    let links = structure_links::document_links(db.db(), &SyntaxDocument::File(file));
    assert_eq!(links.len(), 2);
    let ranges = links
        .iter()
        .map(|(range, _)| &text[*range])
        .collect::<Vec<_>>();
    assert_eq!(ranges, ["A", "https://example.org/a"]);
    assert_eq!(links[0].1, structure_links::LinkTarget::Declaration);
    assert_eq!(
        links[1].1,
        structure_links::LinkTarget::Url("https://example.org/a".into())
    );
    assert!(links[0].0.intersect(links[1].0).is_none());
}

#[test]
fn kotlin_type_alias_targets_keep_alias_identity_and_disambiguate_by_file() {
    let mut db = TestDb::new();
    let file = db
        .add_file_at(
            "src/p/A.kt",
            "package p\nclass Box\ntypealias Alias = Box",
            Language::Kotlin,
        )
        .0;
    db.add_file_at(
        "src/q/B.kt",
        "package q\nclass Box\ntypealias Alias = Box",
        Language::Kotlin,
    );
    db.seal_workspace();
    let alias = target::resolve_alias(db.db(), "p.Alias").unwrap();
    let DefKind::TypeAlias(location) = alias else {
        panic!("expected alias")
    };
    assert_eq!(
        target::source_alias_name(db.db(), location).as_deref(),
        Some("p.Alias")
    );
    assert_eq!(
        target::forms(db.db(), alias),
        ["p.Alias", "p.Alias@typealias"]
    );
    assert!(target::resolve_target(db.db(), "src/p/A.kt::Alias").unwrap() == alias);
    assert!(target::resolve_alias(db.db(), "Alias").is_none());
    assert!(target::resolve_alias(db.db(), "p.Box").is_none());
    assert!(target::resolve_alias(db.db(), "p.Alias(").is_none());
    let position = target::position_target(db.db(), alias).unwrap();
    assert!(position.starts_with(file.path(db.db()).as_str()));
    assert!(target::resolve_target(db.db(), &position).unwrap() == alias);
    let canonical = target::canonical_target(db.db(), alias).unwrap();
    assert!(target::resolve_target(db.db(), &canonical).unwrap() == alias);
}

#[test]
fn rooted_ambiguous_targets_return_independent_relative_spellings() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/workspace/src/One.java",
        "package p; class A {}",
        Language::Java,
    );
    db.add_file_at(
        "/workspace/src/Two.java",
        "package p; class A {}",
        Language::Java,
    );
    db.seal_workspace();
    let Err(target::TargetError::Ambiguous(candidates)) =
        target::resolve_target_in_root(db.db(), "/workspace", "p.A")
    else {
        panic!("expected ambiguity")
    };
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| candidate.target.as_str())
            .collect::<Vec<_>>(),
        ["src/One.java::A", "src/Two.java::A"]
    );
    for candidate in candidates {
        assert!(
            target::resolve_target_in_root(db.db(), "/workspace", &candidate.target).unwrap()
                == candidate.declaration
        );
    }
}
