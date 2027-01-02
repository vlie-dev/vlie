// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A declaration lookup operates on a CST owned by its consumer. Generate the
//! deeply nested CST directly to exercise the walk beyond the parser's limit.

use rowan::{GreenNodeBuilder, TextSize};
use vlie_core::Language;
use vlie_item_tree::{DeclarationNodeTable, FileAstId, declaration_node, declaration_nodes};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;
use vlie_syntax_kind::SyntaxKind::*;

// An enum level adds its constant and a second class body, so 4,200
// class levels stay within the CST's 12,000-node height cap.
const DEPTH: usize = 4_200;

struct Fixture {
    builder: GreenNodeBuilder<'static>,
    offset: TextSize,
    expected: Vec<(SyntaxKind, TextSize)>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            builder: GreenNodeBuilder::new(),
            offset: TextSize::default(),
            expected: Vec::new(),
        }
    }

    fn start(&mut self, kind: SyntaxKind) {
        self.builder.start_node(rowan::SyntaxKind(kind as u16));
    }

    fn declaration(&mut self, kind: SyntaxKind, slots: usize) -> FileAstId {
        let first = FileAstId(u32::try_from(self.expected.len()).unwrap());
        self.expected
            .extend(std::iter::repeat_n((kind, self.offset), slots));
        self.start(kind);
        first
    }

    fn token(&mut self, kind: SyntaxKind, text: &str) {
        self.builder.token(rowan::SyntaxKind(kind as u16), text);
        self.offset += TextSize::of(text);
    }

    fn name(&mut self, kind: SyntaxKind, text: &str) {
        self.start(kind);
        self.token(IDENT, text);
        self.finish();
    }

    fn finish(&mut self) {
        self.builder.finish_node();
    }

    fn body(&mut self, kind: SyntaxKind) {
        self.start(kind);
        self.token(L_BRACE, "{");
    }

    fn finish_body(&mut self) {
        self.token(R_BRACE, "}");
        self.finish();
    }

    fn into_parts(self) -> (SyntaxNode, Vec<(SyntaxKind, TextSize)>) {
        (SyntaxNode::new_root(self.builder.finish()), self.expected)
    }
}

fn verify(root: &SyntaxNode, expected: &[(SyntaxKind, TextSize)], deep: FileAstId, lang: Language) {
    // The first ID is a sibling before the arbitrarily deep chain. A single
    // declaration lookup can return it before traversing the chain.
    let first = declaration_node(root, FileAstId(0), lang).expect("first declaration");
    assert_eq!((first.kind(), first.text_range().start()), expected[0]);
    let deepest = declaration_node(root, deep, lang).expect("deep declaration");
    assert_eq!(
        (deepest.kind(), deepest.text_range().start()),
        expected[deep.0 as usize]
    );
    let nodes = declaration_nodes(root, lang);
    assert_eq!(nodes.len(), expected.len());
    let table = DeclarationNodeTable::new(root, lang);
    for (index, (node, &(kind, start))) in nodes.iter().zip(expected).enumerate() {
        let id = FileAstId(u32::try_from(index).unwrap());
        assert_eq!(
            (node.kind(), node.text_range().start()),
            (kind, start),
            "{lang:?} ID {index}"
        );
        assert_eq!(table.get(id), Some(node), "{lang:?} table ID {index}");
    }
    // A deepest declaration, the node after it and the following top-level
    // sibling must have the same IDs in a direct lookup.
    let last = FileAstId(u32::try_from(expected.len() - 1).unwrap());
    assert_eq!(table.get(deep), Some(&deepest));
    for id in [FileAstId(deep.0 + 1), last] {
        assert_eq!(
            declaration_node(root, id, lang).as_ref(),
            table.get(id),
            "{lang:?} ID {id:?}"
        );
    }
    let missing = FileAstId(u32::try_from(expected.len()).unwrap());
    assert!(table.get(missing).is_none());
    assert!(declaration_node(root, missing, lang).is_none());
}

fn java_class_header(fixture: &mut Fixture, kind: SyntaxKind, name: &str) {
    let (keyword, text) = match kind {
        CLASS_DECL => (CLASS_KW, "class"),
        INTERFACE_DECL => (INTERFACE_KW, "interface"),
        ENUM_DECL => (ENUM_KW, "enum"),
        _ => unreachable!(),
    };
    fixture.token(keyword, text);
    fixture.name(NAME, name);
    fixture.body(if kind == ENUM_DECL {
        ENUM_BODY
    } else {
        CLASS_BODY
    });
}

fn java_field(fixture: &mut Fixture) {
    fixture.declaration(FIELD_DECL, 2);
    fixture.start(PRIMITIVE_TYPE);
    fixture.token(INT_KW, "int");
    fixture.finish();
    for (index, name) in ["a", "b"].into_iter().enumerate() {
        if index != 0 {
            fixture.token(COMMA, ",");
        }
        fixture.start(DECLARATOR);
        fixture.name(NAME, name);
        fixture.finish();
    }
    fixture.token(SEMICOLON, ";");
    fixture.finish();
}

fn java_method(fixture: &mut Fixture, local: bool) {
    fixture.declaration(METHOD_DECL, 1);
    fixture.token(VOID_KW, "void");
    fixture.name(NAME, "after");
    fixture.token(L_PAREN, "(");
    fixture.token(R_PAREN, ")");
    fixture.body(BLOCK);
    if local {
        // A class inside a method's own body does not get a file AST ID.
        fixture.start(CLASS_DECL);
        java_class_header(fixture, CLASS_DECL, "Local");
        fixture.finish_body();
        fixture.finish();
    }
    fixture.finish_body();
    fixture.finish();
}

#[test]
fn deeply_nested_java_declaration_ids_and_direct_lookup_on_default_stack() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let mut fixture = Fixture::new();
            fixture.start(SOURCE_FILE);
            fixture.declaration(CLASS_DECL, 1);
            java_class_header(&mut fixture, CLASS_DECL, "First");
            fixture.finish_body();
            fixture.finish();
            let kinds = [CLASS_DECL, INTERFACE_DECL, ENUM_DECL];
            let mut deep = FileAstId(0);
            for index in 0..DEPTH {
                let kind = kinds[index % kinds.len()];
                deep = fixture.declaration(kind, 1);
                java_class_header(&mut fixture, kind, "Nested");
                if kind == ENUM_DECL {
                    fixture.declaration(ENUM_CONSTANT, 1);
                    fixture.name(NAME, "A");
                    fixture.body(CLASS_BODY);
                }
                java_field(&mut fixture);
            }
            for index in (0..DEPTH).rev() {
                java_method(&mut fixture, index + 1 == DEPTH);
                fixture.finish_body();
                if kinds[index % kinds.len()] == ENUM_DECL {
                    fixture.finish(); // enum constant
                    fixture.finish_body();
                }
                fixture.finish();
            }
            fixture.declaration(CLASS_DECL, 1);
            java_class_header(&mut fixture, CLASS_DECL, "Last");
            fixture.finish_body();
            fixture.finish();
            fixture.finish(); // source file

            let (root, expected) = fixture.into_parts();
            verify(&root, &expected, deep, Language::Java);
        })
        .expect("spawn Java declaration lookup thread")
        .join()
        .expect("deep Java declaration lookup completed");
}

fn kotlin_primary(fixture: &mut Fixture) {
    fixture.declaration(KT_PRIMARY_CONSTRUCTOR, 1);
    fixture.start(KT_CLASS_PARAM_LIST);
    fixture.token(L_PAREN, "(");
    fixture.declaration(KT_CLASS_PARAM, 1);
    fixture.token(KT_VAL_KW, "val");
    fixture.name(KT_NAME, "value");
    fixture.finish();
    fixture.token(COMMA, ",");
    fixture.start(KT_CLASS_PARAM);
    fixture.name(KT_NAME, "plain");
    fixture.finish();
    fixture.token(R_PAREN, ")");
    fixture.finish();
    fixture.finish();
}

fn kotlin_property(fixture: &mut Fixture) {
    fixture.declaration(KT_PROPERTY_DECL, 1);
    fixture.token(KT_VAR_KW, "var");
    fixture.name(KT_NAME, "property");
    for (kind, text) in [(KT_GETTER, "get"), (KT_SETTER, "set")] {
        fixture.declaration(kind, 1);
        fixture.token(IDENT, text);
        fixture.finish();
    }
    fixture.finish();
}

fn kotlin_function(fixture: &mut Fixture, name: &str, local: bool) {
    fixture.declaration(KT_FUN_DECL, 1);
    fixture.token(KT_FUN_KW, "fun");
    fixture.name(KT_NAME, name);
    fixture.body(KT_BLOCK);
    if local {
        fixture.start(KT_CLASS_DECL);
        fixture.token(KT_CLASS_KW, "class");
        fixture.name(KT_NAME, "Local");
        fixture.finish();
    }
    fixture.finish_body();
    fixture.finish();
}

#[test]
fn deeply_nested_kotlin_declaration_ids_and_direct_lookup_on_default_stack() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let mut fixture = Fixture::new();
            fixture.start(KT_SOURCE_FILE);
            kotlin_function(&mut fixture, "first", false);
            let mut deep = FileAstId(0);
            for index in 0..DEPTH {
                let object = index % 3 == 1;
                let enum_class = index % 3 == 2;
                let (kind, keyword, text) = if object {
                    (KT_OBJECT_DECL, KT_OBJECT_KW, "object")
                } else {
                    (KT_CLASS_DECL, KT_CLASS_KW, "class")
                };
                deep = fixture.declaration(kind, 1);
                if enum_class {
                    fixture.token(IDENT, "enum");
                }
                fixture.token(keyword, text);
                fixture.name(KT_NAME, "Nested");
                if !object {
                    kotlin_primary(&mut fixture);
                }
                fixture.body(KT_CLASS_BODY);
                if enum_class {
                    fixture.declaration(KT_ENUM_ENTRY, 1);
                    fixture.name(KT_NAME, "A");
                    fixture.body(KT_CLASS_BODY);
                }
                kotlin_property(&mut fixture);
            }
            for index in (0..DEPTH).rev() {
                kotlin_function(&mut fixture, "after", index + 1 == DEPTH);
                fixture.finish_body();
                if index % 3 == 2 {
                    fixture.finish(); // enum entry
                    fixture.finish_body();
                }
                fixture.finish();
            }
            kotlin_function(&mut fixture, "last", false);
            fixture.finish(); // source file

            let (root, expected) = fixture.into_parts();
            verify(&root, &expected, deep, Language::Kotlin);
            verify(&root, &expected, deep, Language::KotlinScript);
        })
        .expect("spawn Kotlin declaration lookup thread")
        .join()
        .expect("deep Kotlin declaration lookup completed");
}
