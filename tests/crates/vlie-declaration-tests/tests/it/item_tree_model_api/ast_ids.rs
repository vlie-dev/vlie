// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Each declaration id names the node its record was read from, whatever the
//! file declares and wherever its recovery leaves gaps.

use proptest::prelude::*;
use vlie_core::{FileId, Language};
use vlie_item_tree::{
    ClassItem, ClassKind, DeclarationNodeTable, FileAstId, Item, MemberItem, Modifiers, Name,
    declaration_node, declaration_nodes, extract_item_tree,
};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind::{self, *};

use super::parse;

/// The declarations of `text` in id order, each by its kind and the start of
/// its text.
fn order(text: &str, language: Language) -> Vec<(SyntaxKind, String)> {
    let root = parse("Sample", text, language);
    declaration_nodes(&root, language)
        .iter()
        .map(|node| {
            let text = node.text().to_string();
            let start = text.split_whitespace().take(3);
            (node.kind(), start.collect::<Vec<_>>().join(" "))
        })
        .collect()
}

fn assert_order(text: &str, language: Language, expected: &[(SyntaxKind, &str)]) {
    let actual = order(text, language);
    let actual: Vec<(SyntaxKind, &str)> = actual
        .iter()
        .map(|(kind, text)| (*kind, text.as_str()))
        .collect();
    assert_eq!(actual, expected, "{text}");
}

#[test]
fn java_declarations_are_numbered_from_the_outside_in() {
    assert_order(
        "class A {
            int a, b = 1;
            static { int local; }
            A() { class Local {} }
            void f() { new Object() { void hidden() {} }; }
            enum E { X, Y { int y; void g() {} }; int e; }
            record R(int c) { R { } }
            @interface N { int v(); }
            interface I { class Deep { } }
        }
        class B { }",
        Language::Java,
        &[
            (CLASS_DECL, "class A {"),
            (FIELD_DECL, "int a, b"),
            (FIELD_DECL, "int a, b"),
            (INITIALIZER_BLOCK, "static { int"),
            (CONSTRUCTOR_DECL, "A() { class"),
            (METHOD_DECL, "void f() {"),
            (ENUM_DECL, "enum E {"),
            (ENUM_CONSTANT, "X"),
            (ENUM_CONSTANT, "Y { int"),
            (FIELD_DECL, "int y;"),
            (METHOD_DECL, "void g() {}"),
            (FIELD_DECL, "int e;"),
            (RECORD_DECL, "record R(int c)"),
            (CONSTRUCTOR_DECL, "R { }"),
            (ANNOTATION_DECL, "@interface N {"),
            (METHOD_DECL, "int v();"),
            (INTERFACE_DECL, "interface I {"),
            (CLASS_DECL, "class Deep {"),
            (CLASS_DECL, "class B {"),
        ],
    );
}

#[test]
fn a_module_descriptor_declares_one_module() {
    let text = "module m { requires java.sql; exports p; }";
    let root = parse("module-info.java", text, Language::Java);
    let nodes = declaration_nodes(&root, Language::Java);
    let kinds: Vec<_> = nodes.iter().map(SyntaxNode::kind).collect();
    assert_eq!(kinds, [MODULE_DECL]);
}

#[test]
fn kotlin_declarations_are_numbered_from_the_outside_in() {
    let text = "class A(val a: Int, b: Int, var c: Int) {
            constructor() : this(1, 2, 3)
            init { fun local() {} }
            var p: Int = 0
                get() = field
                set(v) { field = v }
            companion object { val q = 1 }
            enum class E { X, Y { fun g() {} }; fun h() {} }
            typealias T = Int
            fun f() { class Hidden }
        }
        object O { object P }
        val top: Int get() = 1
        fun last() = object { fun hidden() {} }
        typealias U = Int
        interface I";
    let expected = [
        (KT_CLASS_DECL, "class A(val a:"),
        (KT_PRIMARY_CONSTRUCTOR, "(val a: Int,"),
        (KT_CLASS_PARAM, "val a: Int"),
        (KT_CLASS_PARAM, "var c: Int"),
        (KT_SECONDARY_CONSTRUCTOR, "constructor() : this(1,"),
        (KT_INIT_BLOCK, "init { fun"),
        (KT_PROPERTY_DECL, "var p: Int"),
        (KT_GETTER, "get() = field"),
        (KT_SETTER, "set(v) { field"),
        (KT_OBJECT_DECL, "companion object {"),
        (KT_PROPERTY_DECL, "val q ="),
        (KT_CLASS_DECL, "enum class E"),
        (KT_ENUM_ENTRY, "X,"),
        (KT_ENUM_ENTRY, "Y { fun"),
        (KT_FUN_DECL, "fun g() {}"),
        (KT_FUN_DECL, "fun h() {}"),
        (KT_TYPEALIAS_DECL, "typealias T ="),
        (KT_FUN_DECL, "fun f() {"),
        (KT_OBJECT_DECL, "object O {"),
        (KT_OBJECT_DECL, "object P"),
        (KT_PROPERTY_DECL, "val top: Int"),
        (KT_GETTER, "get() = 1"),
        (KT_FUN_DECL, "fun last() ="),
        (KT_TYPEALIAS_DECL, "typealias U ="),
        (KT_CLASS_DECL, "interface I"),
    ];
    assert_order(text, Language::Kotlin, &expected);
    assert_order(text, Language::KotlinScript, &expected);
}

/// A script's statements declare nothing, and what stands between them keeps
/// its number.
#[test]
fn a_scripts_statements_take_no_number() {
    assert_order(
        "println(1)\nval a = 1\nif (a > 0) { val hidden = 2 }\nfun f() {}\nlistOf(1).map { it }\nclass C",
        Language::KotlinScript,
        &[
            (KT_PROPERTY_DECL, "val a ="),
            (KT_FUN_DECL, "fun f() {}"),
            (KT_CLASS_DECL, "class C"),
        ],
    );
}

#[test]
fn a_language_without_an_item_tree_has_no_declarations() {
    for language in [
        Language::Unknown,
        Language::Groovy,
        Language::Scala,
        Language::Clojure,
    ] {
        let root = parse("Sample.java", "class A { int a; }", Language::Java);
        assert!(
            declaration_nodes(&root, language).is_empty(),
            "{language:?}"
        );
        assert_eq!(declaration_node(&root, FileAstId(0), language), None);
        assert_eq!(
            DeclarationNodeTable::new(&root, language).get(FileAstId(0)),
            None
        );
        let tree = extract_item_tree(FileId::new(0), &root, language);
        assert!(tree.items.is_empty(), "{language:?}");
    }
}

/// An id past the last declaration names nothing, the largest one included.
#[test]
fn an_id_past_the_last_declaration_names_nothing() {
    let root = parse("Sample", "class A { int a; }", Language::Java);
    let table = DeclarationNodeTable::new(&root, Language::Java);
    assert_eq!(
        table.get(FileAstId(1)).map(SyntaxNode::kind),
        Some(FIELD_DECL)
    );
    for id in [2, 3, u32::MAX] {
        assert_eq!(table.get(FileAstId(id)), None, "{id}");
        assert_eq!(
            declaration_node(&root, FileAstId(id), Language::Java),
            None,
            "{id}"
        );
    }
}

/// A record of the tree: its id, the kinds of node it can come from, and the
/// name it takes from that node's text.
struct Claim {
    id: FileAstId,
    kinds: &'static [SyntaxKind],
    name: Option<Name>,
}

#[derive(Default)]
struct Claims(Vec<Claim>);

impl Claims {
    fn add(&mut self, id: FileAstId, kinds: &'static [SyntaxKind], name: Option<&Name>) {
        // Recovery names a declaration `<error>`, which no source spells.
        let name = name.filter(|name| !name.as_str().starts_with('<')).cloned();
        self.0.push(Claim { id, kinds, name });
    }

    fn class(&mut self, class: &ClassItem) {
        let kinds: &[SyntaxKind] = match class.kind {
            ClassKind::Class => &[CLASS_DECL, KT_CLASS_DECL],
            ClassKind::Interface => &[INTERFACE_DECL, KT_CLASS_DECL],
            ClassKind::Enum => &[ENUM_DECL, KT_CLASS_DECL],
            ClassKind::Record => &[RECORD_DECL],
            ClassKind::AnnotationDecl => &[ANNOTATION_DECL, KT_CLASS_DECL],
            ClassKind::Object | ClassKind::CompanionObject => &[KT_OBJECT_DECL],
        };
        let written = class.name.as_ref().filter(|name| {
            class.kind != ClassKind::CompanionObject || name.as_str() != "Companion"
        });
        self.add(class.ast_id, kinds, written);
        self.members(&class.members, Some(class));
    }

    fn members(&mut self, members: &[MemberItem], owner: Option<&ClassItem>) {
        let own = owner.map(|class| class.ast_id);
        for member in members {
            match member {
                // A synthesized member names the declaration that causes it.
                MemberItem::Method(method) if Some(method.ast_id) == own => {
                    self.add(
                        method.ast_id,
                        &[ENUM_DECL, RECORD_DECL, KT_CLASS_DECL],
                        None,
                    );
                }
                MemberItem::Method(method) if method.modifiers.contains(Modifiers::SYNTHETIC) => {
                    self.add(method.ast_id, &[KT_CLASS_PARAM], None);
                }
                MemberItem::Method(method) => self.add(
                    method.ast_id,
                    &[METHOD_DECL, KT_FUN_DECL],
                    Some(&method.name),
                ),
                // A record's component is a field the header declares.
                MemberItem::Field(field) if Some(field.ast_id) == own => {
                    self.add(field.ast_id, &[RECORD_DECL], Some(&field.name));
                }
                MemberItem::Field(field) => {
                    self.add(field.ast_id, &[FIELD_DECL], Some(&field.name));
                }
                MemberItem::Property(property) if Some(property.ast_id) == own => {
                    self.add(property.ast_id, &[KT_CLASS_DECL], None);
                }
                MemberItem::Property(property) => {
                    self.add(
                        property.ast_id,
                        &[KT_PROPERTY_DECL, KT_CLASS_PARAM],
                        Some(&property.name),
                    );
                    self.accessors(property);
                }
                MemberItem::Constructor(constructor) => self.add(
                    constructor.ast_id,
                    &[
                        CONSTRUCTOR_DECL,
                        RECORD_DECL,
                        KT_PRIMARY_CONSTRUCTOR,
                        KT_SECONDARY_CONSTRUCTOR,
                    ],
                    None,
                ),
                MemberItem::EnumConstant(constant) => {
                    self.add(
                        constant.ast_id,
                        &[ENUM_CONSTANT, KT_ENUM_ENTRY],
                        Some(&constant.name),
                    );
                    self.members(&constant.body_members, None);
                }
                MemberItem::Initializer(initializer) => {
                    self.add(
                        initializer.ast_id,
                        &[INITIALIZER_BLOCK, KT_INIT_BLOCK],
                        None,
                    );
                }
                MemberItem::Nested(class) => self.class(class),
                MemberItem::TypeAlias(alias) => {
                    self.add(alias.ast_id, &[KT_TYPEALIAS_DECL], Some(&alias.name));
                }
            }
        }
    }

    fn accessors(&mut self, property: &vlie_item_tree::PropertyItem) {
        for accessor in &property.accessors {
            let kinds: &[SyntaxKind] = if accessor.setter {
                &[KT_SETTER]
            } else {
                &[KT_GETTER]
            };
            self.add(accessor.ast_id, kinds, None);
        }
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Class(class) => self.class(class),
            Item::Function(function) => {
                self.add(function.ast_id, &[KT_FUN_DECL], Some(&function.name));
            }
            Item::Property(property) => {
                self.add(property.ast_id, &[KT_PROPERTY_DECL], Some(&property.name));
                self.accessors(property);
            }
            Item::TypeAlias(alias) => {
                self.add(alias.ast_id, &[KT_TYPEALIAS_DECL], Some(&alias.name));
            }
            Item::Module(module) => self.add(module.ast_id, &[MODULE_DECL], None),
        }
    }
}

/// Every id of the tree names a node of the record's kind that spells its
/// name, and every numbered node has a record.
fn check(path: &str, text: &str, language: Language) -> Result<(), String> {
    let root = parse(path, text, language);
    let tree = extract_item_tree(FileId::new(0), &root, language);
    let mut claims = Claims::default();
    tree.items.iter().for_each(|item| claims.item(item));
    let nodes = declaration_nodes(&root, language);
    let mut claimed = vec![false; nodes.len()];
    for Claim { id, kinds, name } in &claims.0 {
        let index = id.0 as usize;
        let node = nodes
            .get(index)
            .ok_or_else(|| format!("{id:?} names no node of {text:?}"))?;
        claimed[index] = true;
        if !kinds.contains(&node.kind()) {
            return Err(format!(
                "{id:?} is a {:?}, not one of {kinds:?}: {text:?}",
                node.kind()
            ));
        }
        if let Some(name) = name
            && !node.text().to_string().contains(name.as_str())
        {
            return Err(format!("{id:?} doesn't spell {name}: {text:?}"));
        }
    }
    match claimed.iter().position(|claimed| !claimed) {
        Some(index) => Err(format!("no record has id {index}: {text:?}")),
        None => Ok(()),
    }
}

#[test]
fn recovery_keeps_ids_and_records_together() {
    for text in [
        "class { int a; }",
        "class A { int; void f() {} }",
        "class A { int , b; void f() {} }",
        "class A { int a = ; int[] b[], c = {; void f() {} }",
        "class A { void f( { } int a; }",
        "class A { A( } class B { }",
        "class A { static } enum E { X { , Y }",
        "enum E { ; int a; E() {} }",
        "enum E { X(1 { void f() {} }, Y }",
        "record R { int a; }",
        "record R(int) { R { } R(int a) { } }",
        "@interface N { int v() default ; }",
        "interface I { void f() {} private void g(); }",
        "void main() { } int a; class B { }",
        "class A { class { } interface { } enum { } record { } }",
        "class A { public public int a; @ int b; <T> A() { } <T> int c; }",
    ] {
        check("Sample.java", text, Language::Java).unwrap();
    }
    for text in [
        "class",
        "class (val x: Int)",
        "class A(val, var y: Int, z: Int",
        "class A(val x: Int) (val y: Int) { fun f() }",
        "class A constructor { fun f() }",
        "class A { val get() = 1 var b: Int set(v) get }",
        "class A { val x by val y = 1 }",
        "enum class E { X, { fun f() {} } Y }",
        "enum class E(val n: Int) { ; fun f() }",
        "object { val x = 1 }",
        "class A { companion object companion object B }",
        "fun () {} fun f( {} val",
        "typealias = Int\ntypealias A",
        "data class D(val a: Int, b: Int)\ndata class E()",
        "interface I { constructor() init { } }",
        "class A { fun f() { class B { fun g() {} } val x = 1 }",
    ] {
        check("Sample.kt", text, Language::Kotlin).unwrap();
        check("Sample.kts", text, Language::KotlinScript).unwrap();
    }
    check(
        "module-info.java",
        "open module m { exports ; }",
        Language::Java,
    )
    .unwrap();
}

/// What Kotlin and Java supply without source is traced to the declaration
/// that causes it: the class, or the property a component reads.
#[test]
fn a_synthesized_member_names_its_cause() {
    let kinds = |text: &str, language: Language, owner: SyntaxKind| -> Vec<(String, SyntaxKind)> {
        let root = parse("Sample", text, language);
        let tree = extract_item_tree(FileId::new(0), &root, language);
        let table = DeclarationNodeTable::new(&root, language);
        let Item::Class(class) = &tree.items[0] else {
            panic!("no class: {text}");
        };
        assert_eq!(table.get(class.ast_id).map(SyntaxNode::kind), Some(owner));
        let member_kind = |member: &MemberItem| {
            let (name, id) = match member {
                MemberItem::Method(method) => (method.name.to_string(), method.ast_id),
                MemberItem::Property(property) => (property.name.to_string(), property.ast_id),
                MemberItem::Constructor(constructor) => ("<init>".to_owned(), constructor.ast_id),
                _ => return None,
            };
            Some((name, table.get(id)?.kind()))
        };
        class.members.iter().filter_map(member_kind).collect()
    };
    let expected = |members: &[(&str, SyntaxKind)]| -> Vec<(String, SyntaxKind)> {
        let members = members.iter();
        members
            .map(|(name, kind)| ((*name).to_owned(), *kind))
            .collect()
    };
    assert_eq!(
        kinds(
            "record R(int a) { int b() { return 1; } }",
            Language::Java,
            RECORD_DECL
        ),
        expected(&[
            ("b", METHOD_DECL),
            ("<init>", RECORD_DECL),
            ("a", RECORD_DECL)
        ])
    );
    assert_eq!(
        kinds("enum E { X }", Language::Java, ENUM_DECL),
        expected(&[("values", ENUM_DECL), ("valueOf", ENUM_DECL)])
    );
    assert_eq!(
        kinds("data class D(val a: Int)", Language::Kotlin, KT_CLASS_DECL),
        expected(&[
            ("<init>", KT_PRIMARY_CONSTRUCTOR),
            ("a", KT_CLASS_PARAM),
            ("component1", KT_CLASS_PARAM),
            ("copy", KT_CLASS_DECL),
        ])
    );
    assert_eq!(
        kinds("enum class E { X }", Language::Kotlin, KT_CLASS_DECL),
        expected(&[
            ("values", KT_CLASS_DECL),
            ("valueOf", KT_CLASS_DECL),
            ("entries", KT_CLASS_DECL),
        ])
    );
}

/// Pieces of Java class bodies, whole and broken.
const JAVA_PIECES: [&str; 20] = [
    "int a, b[] = {}, c;",
    "int;",
    "final x = 1;",
    "void f() { int local; }",
    "<T> T g(T t);",
    "C() { }",
    "static { }",
    "{ }",
    "class N { int n; ",
    "interface I { ",
    "enum E { X, Y { void y() {} ",
    "record R(int r, String... s) { R { } ",
    "@interface An { int v() default 1; ",
    "}",
    "};",
    ";",
    "(",
    "@A",
    "public",
    "/** @deprecated */",
];

/// Pieces of Kotlin class bodies and files, whole and broken.
const KOTLIN_PIECES: [&str; 20] = [
    "val a = 1\n",
    "var b: Int\n get() = 1\n set(v) {}\n",
    "val\n",
    "fun f() { val local = 1 }\n",
    "fun T.g(x: Int = 1) = x\n",
    "constructor() : this(1)\n",
    "init { }\n",
    "class N(val n: Int, m: Int) {\n",
    "data class D(val d: Int)\n",
    "interface I {\n",
    "enum class E { X, Y { fun y() {} };\n",
    "companion object {\n",
    "object O {\n",
    "typealias T = Int\n",
    "}\n",
    "(",
    "@A ",
    "private ",
    "val (p, q) = r\n",
    "by lazy { }\n",
];

fn pieces(pieces: [&'static str; 20]) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(pieces.to_vec()), 0..12)
        .prop_map(|pieces| pieces.join(" "))
}

proptest! {
    /// Broken or not, a file's ids and records stay one to one.
    #[test]
    fn any_java_file_keeps_ids_and_records_together(body in pieces(JAVA_PIECES)) {
        check("C.java", &format!("class C {{ {body}"), Language::Java)
            .map_err(TestCaseError::fail)?;
        check("C.java", &body, Language::Java).map_err(TestCaseError::fail)?;
    }

    #[test]
    fn any_kotlin_file_keeps_ids_and_records_together(body in pieces(KOTLIN_PIECES)) {
        check("C.kt", &body, Language::Kotlin).map_err(TestCaseError::fail)?;
        check("C.kts", &body, Language::KotlinScript).map_err(TestCaseError::fail)?;
        check("C.kt", &format!("class C {{ {body}"), Language::Kotlin)
            .map_err(TestCaseError::fail)?;
    }
}
