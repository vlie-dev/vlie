// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for ItemTree extraction from Java and Kotlin CSTs.

use vlie_core::{FileId, Language};
use vlie_parse_queries::{AstNode, ParseMode, parse_java, parse_kotlin};

use vlie_item_tree::{
    Annotation, AnnotationArgument, ClassItem, ClassKind, FileAstId, Item, MemberItem, Modifiers,
    Name, PropertyItem, TypeRef, Visibility, extract_item_tree,
};

#[test]
fn java_diet_equals_full_structural_consistency() {
    let src = "public class Foo { public int add(int a, int b) { return a + b; } }";
    let diet_cst = parse_java(src, ParseMode::Diet);
    let full_cst = parse_java(src, ParseMode::Full);
    let diet_root = diet_cst.tree().syntax().clone();
    let full_root = full_cst.tree().syntax().clone();
    let diet_tree = extract_item_tree(FileId::new(0), &diet_root, Language::Java);
    let full_tree = extract_item_tree(FileId::new(0), &full_root, Language::Java);
    // Structural consistency invariant: diet and full parse produce the same ItemTree
    assert_eq!(diet_tree, full_tree);
}

#[test]
fn kotlin_optin_marker_class_detected() {
    let cls = model_class(ClassKind::AnnotationDecl, &["RequiresOptIn"]);
    assert!(cls.is_optin_marker());
}

#[test]
fn kotlin_plain_annotation_class_is_not_marker() {
    let cls = model_class(ClassKind::AnnotationDecl, &[]);
    assert!(!cls.is_optin_marker());
}

#[test]
fn kotlin_optin_marker_requires_annotation_kind() {
    // A regular class carrying @RequiresOptIn is not a marker.
    let cls = model_class(ClassKind::Class, &["RequiresOptIn"]);
    assert!(!cls.is_optin_marker());
}

fn model_class(kind: ClassKind, annotations: &[&str]) -> ClassItem {
    ClassItem {
        ast_id: FileAstId(0),
        name: Some(Name::new("Marker")),
        kind,
        visibility: Visibility::Public,
        modifiers: Modifiers::EMPTY,
        type_params: Box::default(),
        superclass: None,
        interfaces: Box::default(),
        permits: Box::default(),
        delegates: Box::default(),
        record_components: Box::default(),
        members: Box::default(),
        annotations: annotations
            .iter()
            .map(|&name| Annotation {
                name: Name::new(name),
                qualifier: None,
                arguments: Box::default(),
                use_site: None,
            })
            .collect(),
    }
}

#[test]
fn kotlin_optin_argument_markers_enumerated() {
    let argument = |class: Option<&str>| AnnotationArgument {
        name: None,
        class_literal: class.map(|name| Box::new([Name::new(name)]) as Box<[Name]>),
        enum_constant: None,
        number: None,
        boolean: None,
        string_value: class.is_none().then(|| "unused".into()),
        elements: None,
        annotation: None,
    };
    let annotation = Annotation {
        name: Name::new("OptIn"),
        qualifier: None,
        arguments: Box::new([argument(Some("A")), argument(None), argument(Some("B"))]),
        use_site: None,
    };
    let markers: Vec<Vec<&str>> = annotation
        .class_literal_args()
        .map(|segs| segs.iter().map(Name::as_str).collect())
        .collect();
    assert_eq!(markers, [vec!["A"], vec!["B"]]);
}

#[test]
fn kotlin_uninitialized_property_requires_init() {
    for is_var in [false, true] {
        let property = PropertyItem {
            is_var,
            has_setter: is_var,
            ..uninitialized_property()
        };
        assert!(property.requires_backing_field_init(), "var: {is_var}");
    }
}

fn uninitialized_property() -> PropertyItem {
    PropertyItem {
        ast_id: FileAstId(0),
        name: Name::new("property"),
        visibility: Visibility::Public,
        modifiers: Modifiers::EMPTY,
        type_ref: Some(TypeRef::named([], Name::new("Int"))),
        is_var: false,
        has_getter: false,
        has_setter: false,
        accessors: Box::default(),
        type_params: Box::default(),
        setter_visibility: None,
        has_delegate: false,
        has_initializer: false,
        explicit_field: None,
        annotations: Box::default(),
        receiver_type: None,
        context_params: Box::default(),
    }
}

#[test]
fn kotlin_initialized_or_exempt_property_does_not_require_init() {
    for property in [
        PropertyItem {
            has_initializer: true,
            ..uninitialized_property()
        },
        PropertyItem {
            has_delegate: true,
            ..uninitialized_property()
        },
        PropertyItem {
            modifiers: Modifiers::LATEINIT,
            ..uninitialized_property()
        },
        PropertyItem {
            modifiers: Modifiers::ABSTRACT,
            ..uninitialized_property()
        },
        PropertyItem {
            has_getter: true,
            ..uninitialized_property()
        },
        PropertyItem {
            receiver_type: Some(TypeRef::named([], Name::new("Int"))),
            ..uninitialized_property()
        },
        PropertyItem {
            explicit_field: Some(vlie_item_tree::item_tree::ExplicitBackingField {
                type_ref: None,
                has_initializer: true,
            }),
            ..uninitialized_property()
        },
    ] {
        assert!(!property.requires_backing_field_init(), "{property:?}");
    }
}

#[test]
fn kotlin_diet_equals_full_structural_consistency() {
    let src = "
        package com.example
        class Calculator {
            fun add(a: Int, b: Int): Int = a + b
            fun multiply(a: Int, b: Int): Int {
                return a * b
            }
        }
    ";
    let diet_cst = parse_kotlin(src, ParseMode::Diet);
    let full_cst = parse_kotlin(src, ParseMode::Full);
    let diet_root = diet_cst.tree().syntax().clone();
    let full_root = full_cst.tree().syntax().clone();
    let diet_tree = extract_item_tree(FileId::new(0), &diet_root, Language::Kotlin);
    let full_tree = extract_item_tree(FileId::new(0), &full_root, Language::Kotlin);
    assert_eq!(diet_tree, full_tree);
}

#[test]
fn kotlin_diet_equals_full_on_empty_initializers() {
    let src = "
val top =
val ok = 1

val del by
val afterDel = 1

fun f() =
val afterFun = 1

class C(val p: Int = ) {
    val prop =
}

fun g(x: Int = ) {}
";
    let diet_cst = parse_kotlin(src, ParseMode::Diet);
    let full_cst = parse_kotlin(src, ParseMode::Full);
    let diet_root = diet_cst.tree().syntax().clone();
    let full_root = full_cst.tree().syntax().clone();
    assert_eq!(diet_root.text().to_string(), src);
    assert_eq!(full_root.text().to_string(), src);
    let diet_tree = extract_item_tree(FileId::new(0), &diet_root, Language::Kotlin);
    let full_tree = extract_item_tree(FileId::new(0), &full_root, Language::Kotlin);
    assert_eq!(diet_tree, full_tree);
}

// ── Diet vs full parity ───────────────────────────────────────────────────────

/// Parses `src` in both modes and returns the two roots and the two item trees.
fn diet_and_full(
    src: &str,
    language: Language,
) -> (
    vlie_parse_queries::SyntaxNode,
    vlie_parse_queries::SyntaxNode,
    vlie_item_tree::ItemTree,
    vlie_item_tree::ItemTree,
) {
    let roots = [ParseMode::Diet, ParseMode::Full].map(|mode| {
        let root = match language {
            Language::Java => parse_java(src, mode).tree().syntax().clone(),
            _ => parse_kotlin(src, mode).tree().syntax().clone(),
        };
        assert_eq!(root.text().to_string(), src);
        root
    });
    let trees = roots
        .clone()
        .map(|root| extract_item_tree(FileId::new(0), &root, language));
    let [diet_root, full_root] = roots;
    let [diet_tree, full_tree] = trees;
    (diet_root, full_root, diet_tree, full_tree)
}

/// The text of every node of `kind` under `root`.
fn node_texts(
    root: &vlie_parse_queries::SyntaxNode,
    kind: vlie_syntax_kind::SyntaxKind,
) -> Vec<String> {
    root.descendants()
        .filter(|n| n.kind() == kind)
        .map(|n| n.text().to_string())
        .collect()
}

#[test]
fn java_package_info_diet_equals_full() {
    let src = "/** Docs. */\n@Deprecated(since = \"1.2\", forRemoval = true)\n@javax.annotation.Generated({\"a\", \"b\"})\npackage com.example.api;\n\nimport java.util.List;\n";
    let (diet, full, diet_tree, full_tree) = diet_and_full(src, Language::Java);
    assert_eq!(format!("{diet:#?}"), format!("{full:#?}"));
    let args = node_texts(&diet, vlie_syntax_kind::SyntaxKind::ANNOTATION);
    assert_eq!(args.len(), 2, "{args:?}");
    assert!(args[0].contains("since = \"1.2\", forRemoval = true"));
    assert!(args[1].contains("{\"a\", \"b\"}"));
    assert_eq!(diet_tree, full_tree);
    assert_eq!(
        diet_tree.package.expect("package").segments().len(),
        3,
        "package-info keeps its package"
    );
}

#[test]
fn java_module_info_diet_equals_full() {
    let src = "@Deprecated(since = \"9\")\nopen module com.example.app {\n    requires transitive java.base;\n    requires static java.sql;\n    exports com.example.api to com.other, com.more;\n    opens com.example.internal;\n    uses com.example.Service;\n    provides com.example.Service with com.example.impl.One, com.example.impl.Two;\n}\n";
    let (diet, full, diet_tree, full_tree) = diet_and_full(src, Language::Java);
    assert_eq!(format!("{diet:#?}"), format!("{full:#?}"));
    assert_eq!(
        node_texts(&diet, vlie_syntax_kind::SyntaxKind::MODULE_DIRECTIVE).len(),
        6,
        "every directive stays in the diet tree"
    );
    assert!(!node_texts(&diet, vlie_syntax_kind::SyntaxKind::ANNOTATION).is_empty());
    assert_eq!(diet_tree, full_tree);
    let Item::Module(module) = &diet_tree.items[0] else {
        panic!("module-info declares a module")
    };
    assert_eq!(module.name.as_str(), "com.example.app");
    assert_eq!(module.requires.len(), 2);
    assert_eq!(module.exports.len(), 1);
    assert_eq!(module.exports[0].to.len(), 2);
    assert_eq!(module.opens.len(), 1);
    assert_eq!(module.uses.len(), 1);
    assert_eq!(module.provides.len(), 1);
    assert_eq!(module.provides[0].impls.len(), 2);
}

#[test]
fn java_open_body_recovery_preserves_item_tree_parity() {
    use vlie_syntax_kind::SyntaxKind;
    for (statement, prefix) in [
        ("int x;", "@Override"),
        ("int x;", "@p.A(value = {@p.B(1), @p.B(2)}) final"),
        ("int x;", "final"),
        ("int x;", "synchronized"),
        ("if (true)", ""),
        ("if (true) {} else", ""),
        ("do", ""),
        ("try", ""),
        ("for (int i = 0;", ""),
        ("label:", ""),
        ("int x =", ""),
        ("int[] x = {1, 2", ""),
        ("int[][] x = new int[][] {{1}, {2", "@Override"),
    ] {
        let src = format!(
            "class C {{ void a() {{ {statement}\n{prefix} public int hashCode() {{ return 1; }}\n\
                 public long after(long value) {{ return value; }} }}"
        );
        let (diet, full, diet_tree, full_tree) = diet_and_full(&src, Language::Java);
        assert_eq!(diet_tree, full_tree, "{src}");
        for root in [&diet, &full] {
            let methods = node_texts(root, SyntaxKind::METHOD_DECL);
            assert_eq!(methods.len(), 3, "{src}");
            let beginning = format!("{prefix} public");
            assert!(
                methods[1].trim_start().starts_with(beginning.trim_start()),
                "{src}"
            );
            assert!(methods[1].contains("hashCode()"), "{src}");
        }
    }
}

#[test]
fn java_static_final_initializer_diet_equals_full() {
    let src = "class K {\n    static final int A = 1 << 3;\n    static final String S = \"a\" + \"b\";\n    int f() { return A; }\n}\n";
    let (diet, full, diet_tree, full_tree) = diet_and_full(src, Language::Java);
    assert_eq!(
        node_texts(&diet, vlie_syntax_kind::SyntaxKind::BLOCK_STUB),
        [" { return A; }"]
    );
    // The initializers are parsed expression nodes in both modes, not stubs.
    for init in ["1 << 3", "\"a\" + \"b\""] {
        let nodes = |root: &vlie_parse_queries::SyntaxNode| {
            root.descendants()
                .filter(|n| n.text().to_string().trim() == init)
                .map(|n| n.kind())
                .collect::<Vec<_>>()
        };
        assert!(!nodes(&diet).is_empty(), "{init}");
        assert_eq!(nodes(&diet), nodes(&full), "{init}");
    }
    assert_eq!(diet_tree, full_tree);
}

#[test]
fn kotlin_const_val_initializer_is_kept_and_matches_full() {
    let src = "package p\nconst val A = 1 shl 3\nconst val B: String = \"a\" + \"b\"\nclass C {\n    companion object {\n        private const val D = A + 1\n    }\n    val inferred = compute(1, 2)\n}\n";
    let (diet, full, diet_tree, full_tree) = diet_and_full(src, Language::Kotlin);
    assert_eq!(diet_tree, full_tree);
    let property = |root: &vlie_parse_queries::SyntaxNode, name: &str| {
        root.descendants()
            .filter(|n| n.kind() == vlie_syntax_kind::SyntaxKind::KT_PROPERTY_DECL)
            .find(|n| n.text().to_string().contains(name))
            .expect("property")
    };
    // A `const val` keeps the parsed expression, so the source slice after `=` matches.
    for (name, expected) in [
        ("A =", "1 shl 3"),
        ("B:", "\"a\" + \"b\""),
        ("D =", "A + 1"),
    ] {
        let text = property(&diet, name).text().to_string();
        assert_eq!(
            text.split_once('=').expect("initializer").1.trim(),
            expected,
            "{name}"
        );
        assert!(
            !property(&diet, name)
                .children()
                .any(|n| n.kind() == vlie_syntax_kind::SyntaxKind::EXPRESSION_BODY_STUB),
            "const initializer must not be stubbed: {name}"
        );
        assert_eq!(text, property(&full, name).text().to_string());
    }
    // A non-const initializer is stubbed in diet mode only.
    let inferred = property(&diet, "inferred");
    assert!(
        inferred
            .children()
            .any(|n| n.kind() == vlie_syntax_kind::SyntaxKind::EXPRESSION_BODY_STUB)
    );
    let has_initializer = |tree: &vlie_item_tree::ItemTree| {
        let Item::Class(class) = &tree.items[2] else {
            panic!("class C")
        };
        class
            .members
            .iter()
            .filter_map(|m| match m {
                MemberItem::Property(p) => Some((p.name.as_str().to_owned(), p.has_initializer)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(has_initializer(&diet_tree), [("inferred".to_owned(), true)]);
    assert_eq!(has_initializer(&diet_tree), has_initializer(&full_tree));
}

#[test]
fn kotlin_property_forms_diet_equals_full() {
    let src = "class C {\n    val typed: Int = 1 + 2\n    var inferred = listOf(1).map { it + 1 }\n    val delegated by lazy {\n        compute()\n    }\n    var observed: Int by Delegates.observable(0) { _, _, _ -> }\n        private set\n    var withAccessors: Int = 0\n        get() = field + 1\n        set(v) { field = v }\n    val obj: Any =\n        object : Runnable { override fun run() { val x = 1 } }\n    val last = 1\n}\n@file:Suppress(\"x\")\n";
    let (_, _, diet_tree, full_tree) = diet_and_full(src, Language::Kotlin);
    assert_eq!(diet_tree, full_tree);
    let Item::Class(class) = &diet_tree.items[0] else {
        panic!("class C")
    };
    let flags: Vec<_> = class
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Property(p) => Some((
                p.name.as_str().to_owned(),
                p.has_initializer,
                p.has_delegate,
                p.accessors.len(),
            )),
            _ => None,
        })
        .collect();
    let expected = [
        ("typed", true, false, 0),
        ("inferred", true, false, 0),
        ("delegated", false, true, 0),
        ("observed", false, true, 1),
        ("withAccessors", true, false, 2),
        ("obj", true, false, 0),
        ("last", true, false, 0),
    ]
    .map(|(n, i, d, a)| (n.to_owned(), i, d, a));
    assert_eq!(flags, expected);
}

#[test]
fn kotlin_file_annotation_diet_equals_full() {
    let src = "@file:JvmName(\"Util\")\n@file:Suppress(\"UNCHECKED_CAST\", \"x\")\npackage p\nval a = 1\n";
    let (diet, _, diet_tree, full_tree) = diet_and_full(src, Language::Kotlin);
    assert_eq!(diet_tree, full_tree);
    let names: Vec<_> = diet_tree
        .file_annotations
        .iter()
        .map(|a| a.name.as_str().to_owned())
        .collect();
    assert_eq!(names, ["JvmName", "Suppress"]);
    assert!(
        node_texts(&diet, vlie_syntax_kind::SyntaxKind::KT_ANNOTATION)
            .iter()
            .any(|t| t.contains("\"UNCHECKED_CAST\", \"x\""))
    );
}

#[test]
fn kotlin_multiline_initializers_diet_equals_full() {
    for src in [
        "private val listener = existing ?:\n    object : Listener { override fun on() {} }\nfun after() {}\n",
        "fun f() = a ?:\n    object : B {}\nfun g() {}\n",
        "val x = if (c)\n    object : Foo {}\nelse null\nfun h() {}\n",
        "val y = x as\n    value\nfun i() {}\n",
        "class C {\n    val a = b and\n        c\n    var d: Int = 0\n        get() = field\n        private set\n    val e by lazy {\n        1\n    }\n    val f: Int = 1\n    field = 2\n}\n",
        "class A {\n    val z = null ?:\n    val x = 4\n    val y = null ?:\n    fun baz() = 5\n    val q = \"a\".\n    val r = 4\n    var a = 24.\n    var b = 42.0\n}\n",
        "val a =\nval b = 1\nval c = (1 +\nfun d() {}\n",
        "val version = \"1\"\nprintln(version)\ndependencies { api(version) }\nval other = 2\n",
    ] {
        let (_, _, diet_tree, full_tree) = diet_and_full(src, Language::Kotlin);
        assert!(!diet_tree.items.is_empty(), "{src}");
        assert_eq!(diet_tree, full_tree, "{src}");
    }
}

#[test]
fn kotlin_inline_function_with_local_properties_diet_equals_full() {
    let src = "inline fun f(): Int {\n    val x = compute(1)\n    var y = 2\n    val d by lazy { 3 }\n    return x + y + d\n}\nfun g() = 1\n";
    let (diet, full, diet_tree, full_tree) = diet_and_full(src, Language::Kotlin);
    assert_eq!(diet_tree, full_tree);
    let function = |root: &vlie_parse_queries::SyntaxNode| {
        root.descendants()
            .find(|n| n.kind() == vlie_syntax_kind::SyntaxKind::KT_FUN_DECL)
            .map(|n| format!("{n:#?}"))
            .expect("inline function")
    };
    assert_eq!(function(&diet), function(&full));
}

#[test]
fn deeply_nested_member_classes_extract_full_item_on_default_stack() {
    use rowan::GreenNodeBuilder;
    use vlie_parse_queries::SyntaxNode;
    use vlie_syntax_kind::SyntaxKind;
    let raw = |kind| rowan::SyntaxKind(kind as u16);
    let count = vlie_runtime::depth::MAX_DEPTH as usize + 100;
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let mut builder = GreenNodeBuilder::new();
            for index in 0..count {
                let (kind, keyword, text) = if index % 2 == 1 {
                    (
                        SyntaxKind::KT_OBJECT_DECL,
                        SyntaxKind::KT_OBJECT_KW,
                        "object",
                    )
                } else {
                    (SyntaxKind::KT_CLASS_DECL, SyntaxKind::KT_CLASS_KW, "class")
                };
                builder.start_node(raw(kind));
                builder.token(raw(keyword), text);
                builder.start_node(raw(SyntaxKind::KT_NAME));
                builder.token(raw(SyntaxKind::IDENT), &format!("C{index}"));
                builder.finish_node();
                builder.start_node(raw(SyntaxKind::KT_CLASS_BODY));
                builder.token(raw(SyntaxKind::L_BRACE), "{");
            }
            for _ in 0..count {
                builder.token(raw(SyntaxKind::R_BRACE), "}");
                builder.finish_node();
                builder.finish_node();
            }
            let root = SyntaxNode::new_root(builder.finish());
            let item =
                vlie_item_tree::class_item_from_node(FileId::new(0), &root, Language::Kotlin)
                    .expect("class item");
            let mut current = &item;
            for index in 0..count {
                assert_eq!(current.name.as_ref().unwrap().as_str(), format!("C{index}"));
                assert_eq!(current.ast_id.0, index as u32);
                let kind = if index % 2 == 0 {
                    ClassKind::Class
                } else {
                    ClassKind::Object
                };
                assert_eq!(current.kind, kind);
                if index + 1 == count {
                    assert!(current.members.is_empty());
                } else {
                    let [MemberItem::Nested(child)] = &*current.members else {
                        panic!("one nested member at class {index}");
                    };
                    current = child;
                }
            }
        })
        .expect("spawn deep item extraction thread")
        .join()
        .expect("full class item extraction completed without stack overflow");
}

#[test]
fn kotlin_nested_class_extraction_preserves_constructor_enum_and_member_ids() {
    use vlie_syntax_kind::SyntaxKind;
    let source = r#"
        class Outer(val x: Int) {
            val first = 1
            enum class Choice {
                A { class Inner { val value = 2 } }, B;
                fun marker() {}
            }
            object Named { val inside = 3 }
            fun after() {}
        }
    "#;
    let tree = parse_kotlin(source, ParseMode::Full);
    let node = tree
        .tree()
        .syntax()
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_CLASS_DECL)
        .expect("outer class");
    let item = vlie_item_tree::class_item_from_node(FileId::new(0), &node, Language::Kotlin)
        .expect("outer item");
    assert_eq!(item.ast_id.0, 0);
    let [
        MemberItem::Constructor(ctor),
        MemberItem::Property(x),
        MemberItem::Property(first),
        MemberItem::Nested(choice),
        MemberItem::Nested(named),
        MemberItem::Method(after),
    ] = &*item.members
    else {
        panic!("outer members")
    };
    assert_eq!(ctor.ast_id.0, 1);
    assert_eq!((x.name.as_str(), x.ast_id.0), ("x", 2));
    assert_eq!((first.name.as_str(), first.ast_id.0), ("first", 3));
    assert_eq!(choice.ast_id.0, 4);
    let [
        MemberItem::EnumConstant(a),
        MemberItem::EnumConstant(b),
        MemberItem::Method(marker),
        MemberItem::Method(values),
        MemberItem::Method(value_of),
        MemberItem::Property(entries),
    ] = &*choice.members
    else {
        panic!("enum members")
    };
    assert_eq!((a.name.as_str(), a.ast_id.0), ("A", 5));
    assert!(a.has_body);
    let [MemberItem::Nested(inner)] = &*a.body_members else {
        panic!("enum entry body")
    };
    assert_eq!(inner.ast_id.0, 6);
    let [MemberItem::Property(value)] = &*inner.members else {
        panic!("inner value")
    };
    assert_eq!((value.name.as_str(), value.ast_id.0), ("value", 7));
    assert_eq!((b.name.as_str(), b.ast_id.0), ("B", 8));
    assert!(!b.has_body);
    assert!(b.body_members.is_empty());
    assert_eq!((marker.name.as_str(), marker.ast_id.0), ("marker", 9));
    assert_eq!((values.name.as_str(), values.ast_id.0), ("values", 4));
    assert_eq!((value_of.name.as_str(), value_of.ast_id.0), ("valueOf", 4));
    assert_eq!((entries.name.as_str(), entries.ast_id.0), ("entries", 4));
    assert_eq!(named.name.as_ref().unwrap().as_str(), "Named");
    assert_eq!(named.ast_id.0, 10);
    let [MemberItem::Property(inside)] = &*named.members else {
        panic!("object property")
    };
    assert_eq!((inside.name.as_str(), inside.ast_id.0), ("inside", 11));
    assert_eq!((after.name.as_str(), after.ast_id.0), ("after", 12));
}
