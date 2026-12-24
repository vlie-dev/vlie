// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration node each [`FileAstId`] names.
//!
//! The item tree collector numbers declaration nodes in pre-order, skipping
//! bodies, and an id is the position in that order. This walk replays the
//! same order over a syntax tree, so it lives beside the collector: a second
//! walk elsewhere could drift from the numbering and map ids to the wrong
//! nodes without anything failing.

use vlie_common::{Language, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::FileAstId;

/// Resolves declaration IDs in one CST after a single walk in collector order.
///
/// Build this in the consumer of the CST and keep its syntax handles local to
/// that consumer.
pub struct DeclarationNodeTable {
    nodes: Vec<SyntaxNode>,
}

impl DeclarationNodeTable {
    /// Indexes the declarations of `root` for `language`, skipping bodies.
    pub fn new(root: &SyntaxNode, language: Language) -> Self {
        Self {
            nodes: declaration_nodes(root, language),
        }
    }

    /// Borrows the node named by `id`, if it exists in this table.
    pub fn get(&self, id: FileAstId) -> Option<&SyntaxNode> {
        self.nodes.get(id.0 as usize)
    }
}

/// Every declaration node of `root` in collector order, so the node of id
/// `n` is at index `n`. A Java field declaration with several names, such as
/// `int a, b;`, takes one index per name, as the collector does.
pub fn declaration_nodes(root: &SyntaxNode, language: Language) -> Vec<SyntaxNode> {
    let mut walk = Walk::default();
    match language {
        Language::Java => walk.java_root(root),
        Language::Kotlin | Language::KotlinScript => walk.kotlin_root(root),
        _ => {}
    }
    walk.nodes
}

/// The declaration node id `id` names in `root`.
pub fn declaration_node(
    root: &SyntaxNode,
    id: FileAstId,
    language: Language,
) -> Option<SyntaxNode> {
    declaration_nodes(root, language)
        .into_iter()
        .nth(id.0 as usize)
}

#[derive(Default)]
struct Walk {
    nodes: Vec<SyntaxNode>,
}

impl Walk {
    fn java_root(&mut self, root: &SyntaxNode) {
        for child in root.children() {
            match child.kind() {
                SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL => self.java_class(&child),
                SyntaxKind::MODULE_DECL => self.nodes.push(child),
                _ => {}
            }
        }
    }

    fn java_class(&mut self, node: &SyntaxNode) {
        self.nodes.push(node.clone());
        // ENUM_BODY for enums, CLASS_BODY for everything else.
        let body_kind = if node.kind() == SyntaxKind::ENUM_DECL {
            SyntaxKind::ENUM_BODY
        } else {
            SyntaxKind::CLASS_BODY
        };
        if let Some(body) = node.children().find(|c| c.kind() == body_kind) {
            self.java_class_body(&body);
        }
    }

    fn java_class_body(&mut self, body: &SyntaxNode) {
        for child in body.children() {
            match child.kind() {
                SyntaxKind::METHOD_DECL
                | SyntaxKind::CONSTRUCTOR_DECL
                | SyntaxKind::INITIALIZER_BLOCK
                | SyntaxKind::ANNOTATION_ELEM => self.nodes.push(child),
                SyntaxKind::FIELD_DECL => {
                    for _ in 0..java_field_names(&child) {
                        self.nodes.push(child.clone());
                    }
                }
                SyntaxKind::ENUM_CONSTANT => {
                    self.nodes.push(child.clone());
                    // Enum constants can have an anonymous class body.
                    if let Some(body) = child
                        .children()
                        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
                    {
                        self.java_class_body(&body);
                    }
                }
                SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL => self.java_class(&child),
                _ => {}
            }
        }
    }

    fn kotlin_root(&mut self, root: &SyntaxNode) {
        for child in root.children() {
            match child.kind() {
                SyntaxKind::KT_CLASS_DECL => self.kotlin_class(&child),
                SyntaxKind::KT_OBJECT_DECL => self.kotlin_object(&child),
                SyntaxKind::KT_PROPERTY_DECL => {
                    self.nodes.push(child.clone());
                    self.nodes.extend(child.children().filter(|n| {
                        matches!(n.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER)
                    }));
                }
                SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_TYPEALIAS_DECL => self.nodes.push(child),
                _ => {}
            }
        }
    }

    fn kotlin_class(&mut self, node: &SyntaxNode) {
        self.nodes.push(node.clone());
        // The primary constructor takes the next id, when there is one.
        if let Some(primary) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        {
            self.nodes.push(primary.clone());
            self.nodes.extend(
                primary
                    .children()
                    .filter(|n| n.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
                    .flat_map(|list| list.children())
                    .filter(|p| {
                        p.kind() == SyntaxKind::KT_CLASS_PARAM
                            && p.children_with_tokens().any(|t| {
                                matches!(t.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW)
                            })
                    }),
            );
        }
        if let Some(body) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        {
            self.kotlin_class_body(&body);
        }
    }

    fn kotlin_object(&mut self, node: &SyntaxNode) {
        self.nodes.push(node.clone());
        if let Some(body) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        {
            self.kotlin_class_body(&body);
        }
    }

    fn kotlin_class_body(&mut self, body: &SyntaxNode) {
        for child in body.children() {
            match child.kind() {
                SyntaxKind::KT_PROPERTY_DECL => {
                    self.nodes.push(child.clone());
                    self.nodes.extend(child.children().filter(|n| {
                        matches!(n.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER)
                    }));
                }
                SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_TYPEALIAS_DECL
                | SyntaxKind::KT_INIT_BLOCK
                | SyntaxKind::KT_SECONDARY_CONSTRUCTOR => self.nodes.push(child),
                SyntaxKind::KT_CLASS_DECL => self.kotlin_class(&child),
                SyntaxKind::KT_OBJECT_DECL => self.kotlin_object(&child),
                SyntaxKind::KT_ENUM_ENTRY => {
                    self.nodes.push(child.clone());
                    // Enum entries can have an anonymous class body.
                    if let Some(body) = child
                        .children()
                        .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
                    {
                        self.kotlin_class_body(&body);
                    }
                }
                _ => {}
            }
        }
    }
}

/// The names a Java field declaration declares, as `collect_fields` counts
/// them: the first name is an identifier after the type, and each later one
/// is a declarator node.
fn java_field_names(node: &SyntaxNode) -> usize {
    let type_end = node
        .children()
        .find(|c| crate::collector::java_is_type(c.kind()))
        .map(|n| n.text_range().end());
    node.children_with_tokens()
        .filter(|it| match it {
            rowan::NodeOrToken::Token(t) => {
                t.kind() == SyntaxKind::IDENT
                    && type_end.is_some_and(|end| t.text_range().start() >= end)
            }
            rowan::NodeOrToken::Node(n) => n.kind() == SyntaxKind::DECLARATOR,
        })
        .count()
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_tree::{Modifiers, Variance};
    use crate::{Item, MemberItem, extract_item_tree};
    use vlie_common::FileId;
    use vlie_parser::{AstNode, ParseMode};

    fn root(text: &str, language: Language) -> SyntaxNode {
        match language {
            Language::Java => vlie_parser::parse_java(text, ParseMode::Diet)
                .tree()
                .syntax()
                .clone(),
            _ => vlie_parser::parse_kotlin(text, ParseMode::Diet)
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
                vlie_parser::queries::parse_text("fixture", source, language, ParseMode::Full)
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
            }
            assert_eq!(table.get(FileAstId(nodes.len() as u32)), None);
            if language == Language::Java {
                let first = table.get(FileAstId(1)).expect("first field");
                assert_eq!(first.kind(), SyntaxKind::FIELD_DECL);
                assert_eq!(table.get(FileAstId(2)), Some(first));
            }
        }
    }

    #[test]
    fn constructor_properties_and_implicit_setters_have_distinct_declarations() {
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
        assert_ne!(props[0].ast_id, props[1].ast_id);
        assert!(props[2].is_var && props[2].has_setter);
        assert_eq!(
            declaration_nodes(&root, Language::Kotlin)[props[1].ast_id.0 as usize].kind(),
            SyntaxKind::KT_CLASS_PARAM
        );
    }

    #[test]
    fn annotation_constants_keep_numeric_spelling_and_escaped_strings() {
        for (language, source) in [
            (
                Language::Kotlin,
                r#"@Mark(true, 12, "one\ntwo", Child(7), intArrayOf(1,2)) class K"#,
            ),
            (
                Language::Java,
                r#"@Mark(flag=true, count=12, title="one\ntwo", child=@Child(7), values={1,2}) class K {}"#,
            ),
        ] {
            let tree = extract_item_tree(FileId::new(0), &root(source, language), language);
            let Item::Class(class) = &tree.items[0] else {
                panic!("annotated class")
            };
            let args = &class.annotations[0].arguments;
            assert_eq!(args[0].boolean, Some(true), "{language:?} {args:?}");
            assert_eq!(args[1].number.as_deref(), Some("12"));
            assert_eq!(args[2].string_value.as_deref(), Some("one\ntwo"));
            assert_eq!(
                args[3].annotation.as_ref().map(|a| a.name.as_str()),
                Some("Child"),
                "{language:?} {args:?} {:#?}",
                root(source, language)
            );
            assert_eq!(
                args[4].elements.as_deref().map(<[_]>::len),
                Some(2),
                "{language:?} {args:?}"
            );
        }
    }

    #[test]
    fn kotlin_synthetic_members_and_delegated_interfaces() {
        let source = "data class Pairing<T>(val key: T, var value: Int) : Listener by listener\nenum class Color { RED }";
        let tree = extract_item_tree(
            FileId::new(0),
            &root(source, Language::Kotlin),
            Language::Kotlin,
        );
        let Item::Class(data) = &tree.items[0] else {
            panic!("data class")
        };
        let Item::Class(color) = &tree.items[1] else {
            panic!("enum class")
        };
        let names = |class: &crate::item_tree::ClassItem| {
            class
                .members
                .iter()
                .filter_map(|m| match m {
                    MemberItem::Method(f) => Some(f.name.as_str().to_owned()),
                    MemberItem::Property(p) => Some(p.name.as_str().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(data.delegates.len(), 1);
        assert_eq!(
            names(data),
            ["key", "value", "component1", "component2", "copy"]
        );
        assert_eq!(names(color), ["values", "valueOf", "entries"]);
        let copy = data
            .members
            .iter()
            .find_map(|m| match m {
                crate::MemberItem::Method(f) if f.name.as_str() == "copy" => Some(f),
                _ => None,
            })
            .unwrap();
        assert!(copy.params.iter().all(crate::ParamItem::has_default));
    }

    #[test]
    fn kotlin_signature_preserves_suspend_qualified_and_intersection_types() {
        use crate::TypeRef;
        let source = "fun <T> f(block: suspend () -> Unit, nested: Outer<String>.Inner<Int>, value: T & Any, label: @A String) {}";
        let tree = extract_item_tree(
            FileId::new(0),
            &root(source, Language::Kotlin),
            Language::Kotlin,
        );
        let Item::Function(f) = &tree.items[0] else {
            panic!("function")
        };
        assert!(
            matches!(&f.params[0].type_ref, TypeRef::Function { suspend: true, params, .. } if params.is_empty())
        );
        let TypeRef::Named {
            qualifier_args,
            type_args,
            ..
        } = &f.params[1].type_ref
        else {
            panic!("nested type")
        };
        assert!(
            matches!(&qualifier_args[0][0], TypeRef::Named {name, ..} if name.as_str() == "String")
        );
        assert!(matches!(&type_args[0], TypeRef::Named {name, ..} if name.as_str() == "Int"));
        assert!(matches!(
            f.params[2].type_ref,
            TypeRef::DefinitelyNonNull(_)
        ));
        assert!(
            matches!(&f.params[3].type_ref, TypeRef::Annotated {annotations, ..} if annotations[0].name.as_str()=="A"),
            "{:#?}",
            root(source, Language::Kotlin)
        );
    }

    #[test]
    fn java_type_annotations_belong_to_the_nested_type() {
        let source = "class C { List<@NonNull String> items; }";
        let annotations = crate::collector::type_annotations(&root(source, Language::Java));
        let [(range, annotation)] = annotations.as_ref() else {
            panic!("one type annotation: {annotations:?}");
        };
        assert_eq!(annotation.name.as_str(), "NonNull");
        assert!(source[*range].ends_with("String"));
    }

    #[test]
    fn kotlin_modifiers_variance_and_reified_survive_collection() {
        let source = "expect typealias Id = String\n\
                      fun interface Action { fun run() }\n\
                      value class Meters(val v: Double)\n\
                      interface Box<in I, out O>\n\
                      inline fun <reified T : Any> cast(x: Any): T = x as T\n\
                      suspend fun pause() {}";
        let tree = extract_item_tree(
            FileId::new(0),
            &root(source, Language::Kotlin),
            Language::Kotlin,
        );
        let Item::TypeAlias(alias) = &tree.items[0] else {
            panic!("typealias")
        };
        assert!(alias.modifiers.contains(Modifiers::EXPECT));
        let class = |i: usize| match &tree.items[i] {
            Item::Class(c) => c,
            other => panic!("class at {i}: {other:?}"),
        };
        assert!(class(1).modifiers.contains(Modifiers::FUN));
        assert!(class(2).modifiers.contains(Modifiers::VALUE));
        let variances: Vec<_> = class(3).type_params.iter().map(|p| p.variance).collect();
        assert_eq!(variances, [Variance::Contravariant, Variance::Covariant]);
        let Item::Function(cast) = &tree.items[4] else {
            panic!("inline fun")
        };
        assert!(cast.modifiers.contains(Modifiers::INLINE));
        assert!(cast.type_params[0].is_reified);
        assert_eq!(cast.type_params[0].bounds.len(), 1);
        let Item::Function(pause) = &tree.items[5] else {
            panic!("suspend fun")
        };
        assert!(pause.modifiers.contains(Modifiers::SUSPEND));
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
}
