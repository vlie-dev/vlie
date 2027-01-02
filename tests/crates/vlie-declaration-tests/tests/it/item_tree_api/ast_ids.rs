// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{FileId, Language};
use vlie_item_tree::{
    DeclarationNodeTable, FileAstId, Item, MemberItem, declaration_node, declaration_nodes,
    extract_item_tree,
};
use vlie_parse_queries::{AstNode, ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

fn root(text: &str, language: Language) -> SyntaxNode {
    match language {
        Language::Java => vlie_parse_queries::parse_java(text, ParseMode::Diet)
            .tree()
            .syntax()
            .clone(),
        _ => vlie_parse_queries::parse_kotlin(text, ParseMode::Diet)
            .tree()
            .syntax()
            .clone(),
    }
}

#[test]
fn declaration_table_resolves_each_id_to_its_walk_node() {
    for (language, source) in [
        (
            Language::Java,
            "class C { int first = 1, second = 2; enum E { A { void f() {} } } }",
        ),
        (
            Language::Kotlin,
            "class C(val x: Int) { val y = x; fun f() = y }\nfun top() = C(1)",
        ),
    ] {
        let root =
            vlie_parse_queries::queries::parse_text("fixture", source, language, ParseMode::Full)
                .cst();
        let nodes = declaration_nodes(&root, language);
        let table = DeclarationNodeTable::new(&root, language);
        assert!(!nodes.is_empty());
        for (index, node) in nodes.iter().enumerate() {
            assert_eq!(
                table.get(FileAstId(index as u32)),
                Some(node),
                "{language:?} declaration {index}"
            );
            assert_eq!(
                declaration_node(&root, FileAstId(index as u32), language).as_ref(),
                Some(node),
                "{language:?} short-circuit declaration_node {index}"
            );
        }
        assert_eq!(table.get(FileAstId(nodes.len() as u32)), None);
        assert_eq!(
            declaration_node(&root, FileAstId(nodes.len() as u32), language),
            None
        );
        if language == Language::Java {
            let first = table.get(FileAstId(1)).expect("first field");
            assert_eq!(first.kind(), SyntaxKind::FIELD_DECL);
            assert_eq!(table.get(FileAstId(2)), Some(first));
        }
    }
}

#[test]
fn constructor_property_id_resolves_to_class_parameter() {
    let root = root(
        "class C(val a: Int, var b: String) { var x = 1 }",
        Language::Kotlin,
    );
    let tree = extract_item_tree(FileId::new(0), &root, Language::Kotlin);
    let Item::Class(c) = &tree.items[0] else {
        panic!("missing C")
    };
    let props: Vec<_> = c
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Property(p) => Some(p),
            _ => None,
        })
        .collect();
    assert_eq!(
        declaration_nodes(&root, Language::Kotlin)[props[1].ast_id.0 as usize].kind(),
        SyntaxKind::KT_CLASS_PARAM
    );
}

/// Every id the collector assigns names the node of the declaration it
/// was assigned to, so the two walks can't drift.
#[test]
fn every_collected_id_names_its_own_node() {
    let java = "class A { int a, b; void f() {} enum E { X { void g() {} } } }";
    let tree = extract_item_tree(FileId::new(0), &root(java, Language::Java), Language::Java);
    let nodes = declaration_nodes(&root(java, Language::Java), Language::Java);
    let Item::Class(class) = &tree.items[0] else {
        panic!("expected a class");
    };
    assert_eq!(
        nodes[class.ast_id.0 as usize].kind(),
        SyntaxKind::CLASS_DECL
    );
    for member in class.members.iter() {
        let (id, kind) = match member {
            MemberItem::Field(f) => (f.ast_id, SyntaxKind::FIELD_DECL),
            MemberItem::Method(m) => (m.ast_id, SyntaxKind::METHOD_DECL),
            MemberItem::Nested(n) => (n.ast_id, SyntaxKind::ENUM_DECL),
            _ => continue,
        };
        assert_eq!(nodes[id.0 as usize].kind(), kind, "{member:?}");
    }

    let kotlin = "class K(val x: Int) { fun f() {} object O { val y = 1 } }\nfun top() {}";
    let tree = extract_item_tree(
        FileId::new(0),
        &root(kotlin, Language::Kotlin),
        Language::Kotlin,
    );
    let nodes = declaration_nodes(&root(kotlin, Language::Kotlin), Language::Kotlin);
    let Item::Function(top) = &tree.items[1] else {
        panic!("expected a function");
    };
    assert_eq!(nodes[top.ast_id.0 as usize].kind(), SyntaxKind::KT_FUN_DECL);
}

#[test]
fn malformed_fields_keep_following_declaration_ids_aligned() {
    for field in ["int;", "final value = 10;", "int value, = 10;"] {
        let source = format!("class C {{ {field} void after() {{}} }}");
        for mode in [ParseMode::Diet, ParseMode::Full] {
            let root = vlie_parse_queries::parse_java(&source, mode)
                .tree()
                .syntax()
                .clone();
            let tree = extract_item_tree(FileId::new(0), &root, Language::Java);
            let Item::Class(class) = &tree.items[0] else {
                panic!("expected a class: {source}");
            };
            let method = class
                .members
                .iter()
                .find_map(|member| match member {
                    MemberItem::Method(method) if method.name.as_str() == "after" => Some(method),
                    _ => None,
                })
                .expect("recovery should preserve the following method");
            let nodes = DeclarationNodeTable::new(&root, Language::Java);
            assert_eq!(
                nodes.get(method.ast_id).map(SyntaxNode::kind),
                Some(SyntaxKind::METHOD_DECL),
                "field: {field}, mode: {mode:?}"
            );
        }
    }
}

#[test]
fn deep_java_class_extraction_preserves_members_and_ids_on_default_stack() {
    use rowan::GreenNodeBuilder;
    use vlie_item_tree::{ClassKind, Modifiers, Visibility, class_item_from_node};

    fn raw(kind: SyntaxKind) -> rowan::SyntaxKind {
        rowan::SyntaxKind(kind as u16)
    }

    fn field(builder: &mut GreenNodeBuilder<'_>, name: &str) {
        builder.start_node(raw(SyntaxKind::FIELD_DECL));
        builder.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
        builder.token(raw(SyntaxKind::INT_KW), "int");
        builder.finish_node();
        builder.start_node(raw(SyntaxKind::DECLARATOR));
        builder.start_node(raw(SyntaxKind::NAME));
        builder.token(raw(SyntaxKind::IDENT), name);
        builder.finish_node();
        builder.finish_node();
        builder.token(raw(SyntaxKind::SEMICOLON), ";");
        builder.finish_node();
    }

    let count = vlie_runtime::depth::MAX_DEPTH as usize + 100;
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let mut builder = GreenNodeBuilder::new();
            for index in 0..count {
                let (kind, keyword, text) = if index % 2 == 0 {
                    (SyntaxKind::CLASS_DECL, SyntaxKind::CLASS_KW, "class")
                } else {
                    (
                        SyntaxKind::INTERFACE_DECL,
                        SyntaxKind::INTERFACE_KW,
                        "interface",
                    )
                };
                builder.start_node(raw(kind));
                builder.token(raw(keyword), text);
                builder.start_node(raw(SyntaxKind::NAME));
                builder.token(raw(SyntaxKind::IDENT), &format!("C{index}"));
                builder.finish_node();
                builder.start_node(raw(SyntaxKind::CLASS_BODY));
                builder.token(raw(SyntaxKind::L_BRACE), "{");
                field(&mut builder, "before");
            }
            for _ in 0..count {
                field(&mut builder, "after");
                builder.token(raw(SyntaxKind::R_BRACE), "}");
                builder.finish_node();
                builder.finish_node();
            }
            let root = SyntaxNode::new_root(builder.finish());
            let item = class_item_from_node(FileId::new(0), &root, Language::Java)
                .expect("full class item");
            let mut current = &item;
            for index in 0..count {
                let kind = if index % 2 == 0 {
                    ClassKind::Class
                } else {
                    ClassKind::Interface
                };
                assert_eq!(current.name.as_ref().unwrap().as_str(), format!("C{index}"));
                assert_eq!(current.kind, kind);
                assert_eq!(current.ast_id, FileAstId((2 * index) as u32));
                if index > 0 {
                    assert!(current.modifiers.contains(Modifiers::STATIC));
                    let visibility = if index % 2 == 0 {
                        Visibility::Public
                    } else {
                        Visibility::PackagePrivate
                    };
                    assert_eq!(current.visibility, visibility);
                }
                let (before, child, after) = match current.members.as_ref() {
                    [
                        MemberItem::Field(before),
                        MemberItem::Nested(child),
                        MemberItem::Field(after),
                    ] if index + 1 < count => (before, Some(child), after),
                    [MemberItem::Field(before), MemberItem::Field(after)] if index + 1 == count => {
                        (before, None, after)
                    }
                    _ => panic!("member order of class {index}"),
                };
                assert_eq!(before.name.as_str(), "before");
                assert_eq!(before.ast_id, FileAstId((2 * index + 1) as u32));
                assert_eq!(after.name.as_str(), "after");
                assert_eq!(after.ast_id, FileAstId((3 * count - 1 - index) as u32));
                if kind == ClassKind::Interface {
                    for field in [before, after] {
                        assert_eq!(field.visibility, Visibility::Public);
                        assert!(
                            field
                                .modifiers
                                .contains(Modifiers::STATIC | Modifiers::FINAL)
                        );
                    }
                }
                if let Some(child) = child {
                    current = child;
                }
            }
        })
        .expect("spawn Java class extraction thread")
        .join()
        .expect("full Java class extraction completed");
}

#[test]
fn nested_java_record_enum_and_constant_members_keep_synthetic_and_written_ids() {
    use vlie_item_tree::{ClassKind, Modifiers, Visibility};

    let source = "interface Outer {
        record R(int n) {
            enum E {
                ONE { class Nested { int c; } void f() {} }, TWO;
                int tail;
            }
        }
        int after = 0;
    }";
    let root = root(source, Language::Java);
    let tree = extract_item_tree(FileId::new(0), &root, Language::Java);
    let Item::Class(outer) = &tree.items[0] else {
        panic!("outer interface");
    };
    let [MemberItem::Nested(record), MemberItem::Field(after)] = outer.members.as_ref() else {
        panic!("record followed by a field");
    };
    assert_eq!(outer.ast_id, FileAstId(0));
    assert_eq!(record.ast_id, FileAstId(1));
    assert_eq!(after.ast_id, FileAstId(9));
    assert_eq!(record.name.as_ref().unwrap().as_str(), "R");
    assert_eq!(record.kind, ClassKind::Record);
    assert_eq!(record.visibility, Visibility::Public);
    assert!(record.modifiers.contains(Modifiers::STATIC));

    let [
        MemberItem::Nested(enumeration),
        MemberItem::Constructor(ctor),
        MemberItem::Field(component),
        MemberItem::Method(accessor),
    ] = record.members.as_ref()
    else {
        panic!("written nested enum and synthesized record members");
    };
    assert_eq!(ctor.visibility, Visibility::Public);
    assert_eq!(ctor.ast_id, record.ast_id);
    assert_eq!(component.ast_id, record.ast_id);
    assert_eq!(accessor.ast_id, record.ast_id);
    assert_eq!(component.name.as_str(), "n");
    assert_eq!(accessor.name.as_str(), "n");
    assert_eq!(enumeration.ast_id, FileAstId(2));
    assert_eq!(enumeration.kind, ClassKind::Enum);
    assert!(enumeration.modifiers.contains(Modifiers::STATIC));

    let [
        MemberItem::EnumConstant(one),
        MemberItem::EnumConstant(two),
        MemberItem::Field(tail),
        MemberItem::Method(values),
        MemberItem::Method(value_of),
    ] = enumeration.members.as_ref()
    else {
        panic!("enum constants, written field and synthesized methods in order");
    };
    assert_eq!(one.name.as_str(), "ONE");
    assert_eq!(one.ast_id, FileAstId(3));
    assert!(one.has_body);
    let [MemberItem::Nested(nested), MemberItem::Method(method)] = one.body_members.as_ref() else {
        panic!("constant body contains nested class followed by method");
    };
    let [MemberItem::Field(field)] = nested.members.as_ref() else {
        panic!("nested class field");
    };
    assert_eq!(nested.ast_id, FileAstId(4));
    assert_eq!(field.ast_id, FileAstId(5));
    assert_eq!(method.ast_id, FileAstId(6));
    assert_eq!(two.name.as_str(), "TWO");
    assert_eq!(two.ast_id, FileAstId(7));
    assert!(!two.has_body);
    assert!(two.body_members.is_empty());
    assert_eq!(tail.ast_id, FileAstId(8));
    assert_eq!(values.name.as_str(), "values");
    assert_eq!(value_of.name.as_str(), "valueOf");
    assert_eq!(values.ast_id, enumeration.ast_id);
    assert_eq!(value_of.ast_id, enumeration.ast_id);
    let table = DeclarationNodeTable::new(&root, Language::Java);
    assert_eq!(
        table.get(method.ast_id).unwrap().kind(),
        SyntaxKind::METHOD_DECL
    );
    assert_eq!(
        table.get(after.ast_id).unwrap().kind(),
        SyntaxKind::FIELD_DECL
    );
    assert!(table.get(FileAstId(10)).is_none());
}
