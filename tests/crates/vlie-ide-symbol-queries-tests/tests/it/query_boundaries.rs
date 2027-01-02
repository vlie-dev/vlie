// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_ide_symbol_queries::cursor_scope::{NamePlace, cursor_scope};
use vlie_ide_symbol_queries::expression_types::{expression_type, smallest_expression};
use vlie_ide_symbol_queries::identifier::{
    is_identifier, is_plain_identifier, kotlin_name, kotlin_path, kotlin_quoted,
};
use vlie_ide_symbol_queries::navigation::{declaration_for_target, declared_names, def_target};
use vlie_ide_symbol_queries::range_tree::RangeTree;
use vlie_ide_symbol_queries::{SearchScope, hierarchy};
use vlie_ide_symbol_queries::{semantic, symbol_at};
use vlie_salsa::AvailabilityLevel;
use vlie_test_mocks::TestDb;
use vlie_type_model::{Type, TypeKind};

fn at(text: &str, spelling: &str) -> TextSize {
    TextSize::of(&text[..text.find(spelling).unwrap()])
}

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(start.into(), end.into())
}

#[test]
fn range_tree_queries_match_nested_ranges_including_duplicates() {
    let input = vec![
        (range(4, 8), "leaf"),
        (range(0, 20), "root"),
        (range(2, 10), "outer"),
        (range(12, 18), "sibling"),
        (range(2, 10), "inner"),
    ];
    let tree = RangeTree::new(input);
    assert_eq!(
        tree.enclosing(range(5, 6)).copied().collect::<Vec<_>>(),
        ["leaf", "inner", "outer", "root"]
    );
    assert_eq!(
        tree.enclosing(range(2, 10)).copied().collect::<Vec<_>>(),
        ["inner", "outer", "root"]
    );
    assert_eq!(
        tree.enclosing(range(14, 15)).copied().collect::<Vec<_>>(),
        ["sibling", "root"]
    );
    assert_eq!(
        tree.enclosing(range(8, 12)).copied().collect::<Vec<_>>(),
        ["root"]
    );
    assert_eq!(tree.enclosing(range(20, 21)).count(), 0);
    assert_eq!(
        RangeTree::<()>::new(vec![]).enclosing(range(0, 0)).count(),
        0
    );
}

#[test]
fn range_tree_deeply_nested_values_do_not_recurse() {
    let depth = 1024u32;
    let tree = RangeTree::new(
        (0..depth)
            .rev()
            .map(|start| (range(start, 2 * depth - start), start))
            .collect(),
    );
    assert_eq!(
        tree.enclosing(range(depth, depth))
            .copied()
            .collect::<Vec<_>>(),
        (0..depth).rev().collect::<Vec<_>>()
    );
}

#[test]
fn kotlin_identifier_quoting_and_java_identifiers_have_distinct_rules() {
    for name in ["abc", "naïve", "_x", "x2"] {
        assert!(is_plain_identifier(name, Language::Kotlin));
        assert!(is_identifier(name, Language::Kotlin));
        assert!(is_plain_identifier(name, Language::Java));
        assert!(kotlin_quoted(name).is_none());
    }
    for name in ["when", "is", "with spaces", "1x", "a$b"] {
        assert!(!is_plain_identifier(name, Language::Kotlin), "{name}");
        assert!(is_identifier(name, Language::Kotlin));
        assert_eq!(kotlin_name(name), format!("`{name}`"));
    }
    for name in [
        "", "a/b", "a.b", "a`b", "a\nb", "a:b", "a[b]", "a\\b", "a;b", "a<b>",
    ] {
        assert!(!is_identifier(name, Language::Kotlin), "{name}");
        assert!(kotlin_quoted(name).is_none());
    }
    assert!(is_identifier("a$b", Language::Java));
    assert!(!is_identifier("class", Language::Java));
    assert_eq!(kotlin_path("p.is.with spaces.*"), "p.`is`.`with spaces`.*");
    assert!(matches!(
        kotlin_path("p.good.*"),
        std::borrow::Cow::Borrowed(_)
    ));
}

#[test]
fn availability_gates_semantic_queries_and_scope_flags() {
    for level in [
        AvailabilityLevel::Lexical,
        AvailabilityLevel::OpenFilesParsed,
        AvailabilityLevel::FullyParsed,
        AvailabilityLevel::FullSemantic,
    ] {
        let db = TestDb::at_availability(level);
        assert_eq!(semantic(db.db()), level == AvailabilityLevel::FullSemantic);
        assert!(!SearchScope::Workspace.includes_dependencies());
        assert!(SearchScope::WorkspaceAndDeps.includes_dependencies());
        assert!(SearchScope::Workspace.files(db.db()).is_none());
        assert!(SearchScope::WorkspaceAndDeps.files(db.db()).is_none());
        let root = SearchScope::SourceRoot("/src".into());
        assert!(!root.includes_dependencies());
        assert!(root.files(db.db()).unwrap().is_empty());
    }
}

#[test]
fn declaration_targets_round_trip_and_named_members_match_offsets() {
    for (language, text, member) in [
        (
            Language::Java,
            "class A { int value; int method() { return value; } }",
            "method",
        ),
        (
            Language::Kotlin,
            "class A(val value: Int) { fun method() = value }",
            "method",
        ),
    ] {
        let mut fixture = TestDb::new();
        let (file, id) = fixture.add_file_lang(text, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let declared = declared_names(db, file);
        for name in ["A", "value", member] {
            let start = at(text, name);
            let range = TextRange::at(start, TextSize::of(name));
            let symbol = declared
                .get(&range)
                .unwrap_or_else(|| panic!("missing {name}"));
            let target = def_target(db, symbol).unwrap();
            assert_eq!(target.file, id);
            assert_eq!(target.focus_range, range);
            assert!(declaration_for_target(db, &target).as_ref() == Some(symbol));
        }
        assert!(hierarchy::type_at(db, file, at(text, "A")).is_some());
    }
}

#[test]
fn cursor_name_meaning_distinguishes_local_values_and_type_names() {
    for (language, class, source) in [
        (
            Language::Java,
            "package p; public class Item {}",
            "package q; import p.Item; class A { void f() { int taken = 1; int marker = taken; } }",
        ),
        (
            Language::Kotlin,
            "package p\nclass Item",
            "package q\nimport p.Item\nfun f() { val taken = 1; val marker = taken }",
        ),
    ] {
        let mut fixture = TestDb::new();
        let (class_file, _) = fixture.add_file_lang(class, language);
        let (source_file, _) = fixture.add_file_lang(source, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let DefKind::Type(item) = symbol_at(db, class_file, at(class, "Item")).unwrap() else {
            panic!("expected a class");
        };
        let root = vlie_parse_queries::queries::full_cst(db, source_file).cst();
        let token = vlie_parse_queries::positioning::token_at_offset(&root, at(source, "marker"))
            .right_biased()
            .unwrap();
        let map = vlie_name_resolution::file_import_map(db, source_file);
        let place = NamePlace {
            db,
            file: source_file,
            map: &map,
            root: &root,
            token: &token,
        };
        assert!(
            cursor_scope(
                db,
                source_file,
                &root,
                TextRange::empty(token.text_range().end())
            )
            .is_some()
        );
        assert!(place.names_type("Item", item));
        assert!(!place.names_package("Item", false));
        assert!(!place.names_package("taken", false));
        assert!(place.names_package("taken", true));
        assert!(place.names_package("available", false));
        assert!(place.leaves_name_to("Item", "p.Item"));
        assert!(!place.leaves_name_to("Item", "p.Other"));
        assert!(!place.leaves_name_to("taken", "p.Taken"));
    }
}

#[test]
fn expression_queries_use_the_smallest_typed_expression_and_allow_absent_answers() {
    for (language, text) in [
        (Language::Java, "class A { int f() { return 1 + 2; } }"),
        (Language::Kotlin, "fun f() = 1 + 2"),
    ] {
        let mut fixture = TestDb::new();
        let (file, _) = fixture.add_file_lang(text, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let literal = TextRange::at(at(text, "2"), TextSize::from(1));
        let inferred = expression_type(db, file, literal).unwrap();
        match language {
            Language::Java => assert!(matches!(
                inferred.kind(db),
                TypeKind::Primitive(vlie_type_model::PrimitiveType::Int)
            )),
            _ => assert!(inferred.is_bare(db, vlie_salsa::WellKnownType::KotlinInt)),
        }
        assert!(smallest_expression(db, file, literal, |_, _| None).is_none());
        let chosen = Type::new_primitive(db, vlie_type_model::PrimitiveType::Boolean);
        let outer = Type::new_primitive(db, vlie_type_model::PrimitiveType::Long);
        let selected = smallest_expression(db, file, literal, |function, expr| {
            let body = vlie_hir_queries::function_body(db, function);
            Some(
                if matches!(
                    &body.body.exprs[expr],
                    vlie_hir_queries::Expr::Literal(value)
                        if matches!(value.kind, vlie_hir_queries::LiteralKind::Int(2))
                ) {
                    chosen
                } else {
                    outer
                },
            )
        });
        assert_eq!(selected, Some(chosen));
        assert!(
            expression_type(
                db,
                file,
                TextRange::at(TextSize::of(text) + TextSize::from(1), TextSize::from(1))
            )
            .is_none()
        );
    }
}

#[test]
fn class_hierarchy_follows_direct_edges_in_both_languages() {
    for (language, source) in [
        (Language::Java, "class Base {} class Child extends Base {}"),
        (Language::Kotlin, "open class Base\nclass Child : Base()"),
    ] {
        let mut fixture = TestDb::new();
        let (file, _) = fixture.add_file_lang(source, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let base = hierarchy::type_at(db, file, at(source, "Base")).unwrap();
        let child = hierarchy::type_at(db, file, at(source, "Child")).unwrap();
        assert!(hierarchy::supertypes(db, child).contains(&base));
        assert!(hierarchy::subtypes(db, base).contains(&child));
    }
}

#[test]
fn inferred_members_use_expression_bodies_initializers_and_getters() {
    use vlie_ide_symbol_queries::expression_types::{inferred_member_type, inferred_property_type};
    use vlie_ide_symbol_queries::navigation::symbol_view;
    use vlie_type_model::PrimitiveType;

    let text = "fun topFunction() = true\nval topValue = true\nval topGetter get() = false\nclass Owner { fun memberFunction() = false; val memberValue = true; val memberGetter get() = false }";
    let (mut fixture, file) = TestDb::single_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = symbol_view(db, file);
    for (name, is_property) in [
        ("topFunction", false),
        ("topValue", true),
        ("topGetter", true),
        ("memberFunction", false),
        ("memberValue", true),
        ("memberGetter", true),
    ] {
        let symbol = symbol_at(db, file, at(text, name)).unwrap();
        let id = match symbol {
            DefKind::Function(member) => {
                assert!(!is_property);
                member
            }
            DefKind::Property(member) => {
                assert!(is_property);
                member
            }
            _ => panic!("expected a member: {name}"),
        };
        let inferred =
            inferred_member_type(db, view, id).unwrap_or_else(|| panic!("missing type for {name}"));
        let is_boolean = |ty: Type<'_>| match ty.kind(db) {
            TypeKind::Primitive(PrimitiveType::Boolean) => true,
            TypeKind::Applied { base, .. } => {
                let fqn = base.fqn(db);
                fqn.package == "kotlin" && fqn.class_path.as_ref() == ["Boolean"]
            }
            _ => false,
        };
        assert!(is_boolean(inferred), "{name}: {:?}", inferred.kind(db));
        if is_property {
            let property =
                inferred_property_type(db, id).expect("property body has an inferred type");
            assert!(is_boolean(property), "{name}: {:?}", property.kind(db));
        } else {
            assert!(inferred_property_type(db, id).is_none());
        }
    }
}

#[test]
fn java_identifier_slots_use_the_files_language_release() {
    use std::collections::BTreeMap;
    use vlie_core::{JavaVersion, TargetVersions};
    use vlie_ide_symbol_queries::identifier::{fits_java_slot, is_restricted_type_name};
    use vlie_parse_queries::ast::java::make::NameContext;
    use vlie_salsa::LanguageVersions;

    let mut fixture = TestDb::new();
    let java = "class A { void method() {} }";
    let (file, id) = fixture.add_java(java);
    let (kt, _) = fixture.add_kotlin("class K");
    fixture.seal_workspace();
    for release in [8, 9, 10, 14, 16, 17] {
        let versions = LanguageVersions::new(
            fixture.db(),
            BTreeMap::from([(
                id,
                TargetVersions {
                    java: JavaVersion(release),
                    ..Default::default()
                },
            )]),
            TargetVersions::default(),
        );
        fixture.db_mut().set_language_versions(versions);
        let db = fixture.db();
        let ty = symbol_at(db, file, at(java, "A")).unwrap();
        let method = symbol_at(db, file, at(java, "method")).unwrap();
        assert_eq!(
            fits_java_slot(db, file, NameContext::Ordinary, "_"),
            release < 9
        );
        assert_eq!(
            fits_java_slot(db, file, NameContext::UnqualifiedMethod, "yield"),
            release < 14
        );
        assert!(fits_java_slot(db, file, NameContext::Ordinary, "yield"));
        for (name, threshold) in [
            ("var", 10),
            ("yield", 14),
            ("record", 16),
            ("sealed", 17),
            ("permits", 17),
        ] {
            assert_eq!(
                fits_java_slot(db, file, NameContext::Type, name),
                release < threshold,
                "{name} at {release}"
            );
            assert_eq!(
                is_restricted_type_name(db, file, &ty, name),
                release >= threshold
            );
            assert!(!is_restricted_type_name(db, file, &method, name));
            assert!(!is_restricted_type_name(db, kt, &ty, name));
        }
        assert!(!fits_java_slot(db, file, NameContext::Ordinary, "class"));
    }
}
