// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::annotation_syntax`:
//! `nameref_ident`, `ElementValue`, `element_values`, `annotation_type_segments`,
//! `annotation_type_name`, `annotation_type_ref`, `target_element_types`,
//! `annotation_decl_node`, and `annotation_applies_to`.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_analysis_symbols::annotation_syntax::{
    annotation_applies_to, annotation_decl_node, annotation_type_name, annotation_type_ref,
    annotation_type_segments, element_values, nameref_ident, target_element_types,
};
use vlie_declaration_index::{classpath_type_id, declared_nested_type_id, resolve_type_id};
use vlie_item_tree::{Name, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{ClasspathInput, DeclOrigin, FqName, TestDb, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::MemoryArchiveReader;

use crate::support::{full_root, single_java_sealed};

const ALL_ELEMENT_TYPES: &[&str] = &[
    "TYPE",
    "FIELD",
    "METHOD",
    "PARAMETER",
    "CONSTRUCTOR",
    "LOCAL_VARIABLE",
    "ANNOTATION_TYPE",
    "PACKAGE",
    "TYPE_PARAMETER",
    "TYPE_USE",
    "MODULE",
    "RECORD_COMPONENT",
];

fn annotations_in(root: &SyntaxNode) -> Vec<SyntaxNode> {
    root.descendants()
        .filter(|n| n.kind() == SyntaxKind::ANNOTATION)
        .collect()
}

fn annotation_decls_in(root: &SyntaxNode) -> Vec<SyntaxNode> {
    root.descendants()
        .filter(|n| n.kind() == SyntaxKind::ANNOTATION_DECL)
        .collect()
}

fn single_annotation(source: &str) -> SyntaxNode {
    let (db, sf) = single_java_sealed(source);
    let root = full_root(db.db(), sf);
    let anns = annotations_in(&root);
    assert_eq!(anns.len(), 1, "expected one annotation in:\n{source}");
    anns.into_iter().next().unwrap()
}

fn single_annotation_decl(source: &str) -> SyntaxNode {
    let (db, sf) = single_java_sealed(source);
    let root = full_root(db.db(), sf);
    let decls = annotation_decls_in(&root);
    assert_eq!(decls.len(), 1, "expected one @interface in:\n{source}");
    decls.into_iter().next().unwrap()
}

fn set_of(items: &[&str]) -> FxHashSet<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn segments_as_strs(segments: &[SmolStr]) -> Vec<&str> {
    segments.iter().map(SmolStr::as_str).collect()
}

// ---------------------------------------------------------------------------
// nameref_ident
// ---------------------------------------------------------------------------

#[test]
fn nameref_ident_extracts_ident_and_returns_none_when_absent() {
    let source = "@Outer.Marker(alpha = 1) class C { int x = foo; }";
    let (db, sf) = single_java_sealed(source);
    let root = full_root(db.db(), sf);

    let name_refs: Vec<SmolStr> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::NAME_REF)
        .filter_map(|n| nameref_ident(&n))
        .collect();

    assert!(name_refs.iter().any(|s| s == "Outer"));
    assert!(name_refs.iter().any(|s| s == "Marker"));
    assert!(name_refs.iter().any(|s| s == "alpha"));
    assert!(name_refs.iter().any(|s| s == "foo"));

    // A node without direct IDENT tokens (such as the file root or a block) returns None.
    assert_eq!(nameref_ident(&root), None);
    let class_decl = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .expect("class decl");
    // CLASS_DECL holds its identifier inside a child NAME node, not as a direct token.
    assert_eq!(nameref_ident(&class_decl), None);
}

// ---------------------------------------------------------------------------
// element_values & ElementValue
// ---------------------------------------------------------------------------

#[test]
fn element_values_handles_marker_and_empty_parens() {
    let marker = single_annotation("@Foo class A {}");
    assert!(element_values(&marker).is_empty());

    let empty_parens = single_annotation("@Foo() class A {}");
    assert!(element_values(&empty_parens).is_empty());
}

#[test]
fn element_values_handles_single_element_scalar_and_arrays() {
    let scalar_src = r#"@Foo("a") class A {}"#;
    let scalar = single_annotation(scalar_src);
    let elems = element_values(&scalar);
    assert_eq!(elems.len(), 1);
    assert_eq!(elems[0].name, "value");
    assert!(elems[0].name_node.is_none());
    assert!(elems[0].braces.is_none());
    assert_eq!(elems[0].values.len(), 1);
    assert_eq!(elems[0].values[0].text().to_string().trim(), r#""a""#);

    let array_src = r#"@Foo({"a", "b"}) class A {}"#;
    let array = single_annotation(array_src);
    let elems = element_values(&array);
    assert_eq!(elems.len(), 1);
    assert_eq!(elems[0].name, "value");
    assert!(elems[0].name_node.is_none());
    let braces = elems[0].braces.expect("braced array initializer");
    assert_eq!(
        &array_src[usize::from(braces.start())..usize::from(braces.end())],
        r#"{"a", "b"}"#
    );
    assert_eq!(elems[0].values.len(), 2);
    assert_eq!(elems[0].values[0].text().to_string().trim(), r#""a""#);
    assert_eq!(elems[0].values[1].text().to_string().trim(), r#""b""#);

    // Empty braced initializer preserves braces with zero values.
    let empty_arr_src = "@Foo({}) class A {}";
    let empty_arr = single_annotation(empty_arr_src);
    let elems = element_values(&empty_arr);
    assert_eq!(elems.len(), 1);
    assert_eq!(elems[0].name, "value");
    assert!(elems[0].name_node.is_none());
    let braces = elems[0].braces.expect("empty braces recorded");
    assert_eq!(
        &empty_arr_src[usize::from(braces.start())..usize::from(braces.end())],
        "{}"
    );
    assert!(elems[0].values.is_empty());

    // Trailing comma in array initializer still produces only the real elements.
    let trailing_src = r#"@Foo({"a", "b",}) class A {}"#;
    let trailing = single_annotation(trailing_src);
    let elems = element_values(&trailing);
    assert_eq!(elems.len(), 1);
    assert!(elems[0].braces.is_some());
    assert_eq!(elems[0].values.len(), 2);
}

#[test]
fn element_values_handles_normal_named_pairs_and_explicit_value_name() {
    let source = r#"@Foo(a = 1, b = "x", items = {true, false}, value = String.class) class A {}"#;
    let ann = single_annotation(source);
    let elems = element_values(&ann);

    assert_eq!(elems.len(), 4);

    assert_eq!(elems[0].name, "a");
    assert_eq!(
        elems[0]
            .name_node
            .as_ref()
            .and_then(nameref_ident)
            .as_deref(),
        Some("a")
    );
    assert!(elems[0].braces.is_none());
    assert_eq!(elems[0].values.len(), 1);
    assert_eq!(elems[0].values[0].text().to_string().trim(), "1");

    assert_eq!(elems[1].name, "b");
    assert_eq!(
        elems[1]
            .name_node
            .as_ref()
            .and_then(nameref_ident)
            .as_deref(),
        Some("b")
    );
    assert!(elems[1].braces.is_none());
    assert_eq!(elems[1].values.len(), 1);
    assert_eq!(elems[1].values[0].text().to_string().trim(), r#""x""#);

    assert_eq!(elems[2].name, "items");
    assert!(elems[2].name_node.is_some());
    let braces = elems[2].braces.expect("braces for items");
    assert_eq!(
        &source[usize::from(braces.start())..usize::from(braces.end())],
        "{true, false}"
    );
    assert_eq!(elems[2].values.len(), 2);

    // Explicit `value = ...` sets `name_node = Some(...)`, unlike shorthand `@Foo(...)`.
    assert_eq!(elems[3].name, "value");
    assert_eq!(
        elems[3]
            .name_node
            .as_ref()
            .and_then(nameref_ident)
            .as_deref(),
        Some("value")
    );
    assert!(elems[3].braces.is_none());
    assert_eq!(elems[3].values.len(), 1);
}

#[test]
fn element_values_handles_nested_annotations_in_scalars_and_arrays() {
    let source =
        r#"@Outer(single = @Inner("one"), many = {@Inner(k = 1), @pkg.Inner("two")}) class A {}"#;
    let (db, sf) = single_java_sealed(source);
    let root = full_root(db.db(), sf);

    let outer = annotations_in(&root)
        .into_iter()
        .find(|a| annotation_type_name(a).as_deref() == Some("Outer"))
        .expect("Outer annotation");
    let elems = element_values(&outer);
    assert_eq!(elems.len(), 2);

    assert_eq!(elems[0].name, "single");
    assert!(elems[0].braces.is_none());
    assert_eq!(elems[0].values.len(), 1);
    let inner_single = &elems[0].values[0];
    assert_eq!(inner_single.kind(), SyntaxKind::ANNOTATION);
    assert_eq!(annotation_type_name(inner_single).as_deref(), Some("Inner"));
    let inner_elems = element_values(inner_single);
    assert_eq!(inner_elems.len(), 1);
    assert_eq!(inner_elems[0].name, "value");
    assert_eq!(
        inner_elems[0].values[0].text().to_string().trim(),
        r#""one""#
    );

    assert_eq!(elems[1].name, "many");
    assert!(elems[1].braces.is_some());
    assert_eq!(elems[1].values.len(), 2);
    assert_eq!(elems[1].values[0].kind(), SyntaxKind::ANNOTATION);
    assert_eq!(elems[1].values[1].kind(), SyntaxKind::ANNOTATION);
    assert_eq!(
        segments_as_strs(&annotation_type_segments(&elems[1].values[1])),
        vec!["pkg", "Inner"]
    );
    let first_nested = element_values(&elems[1].values[0]);
    assert_eq!(first_nested.len(), 1);
    assert_eq!(first_nested[0].name, "k");
}

// ---------------------------------------------------------------------------
// annotation_type_segments, annotation_type_name, annotation_type_ref
// ---------------------------------------------------------------------------

#[test]
fn annotation_type_helpers_handle_simple_qualified_and_argument_bearing_uses() {
    let simple = single_annotation("@Foo class A {}");
    assert_eq!(
        segments_as_strs(&annotation_type_segments(&simple)),
        vec!["Foo"]
    );
    assert_eq!(annotation_type_name(&simple).as_deref(), Some("Foo"));
    assert_eq!(
        annotation_type_ref(&simple),
        Some(TypeRef::named([], Name::new("Foo")))
    );

    // Qualified path + arguments containing NAME_REF tokens must stop at `(`.
    let qualified = single_annotation("@a.b.Foo(bar = Baz.QUX) class A {}");
    assert_eq!(
        segments_as_strs(&annotation_type_segments(&qualified)),
        vec!["a", "b", "Foo"]
    );
    assert_eq!(annotation_type_name(&qualified).as_deref(), Some("Foo"));
    assert_eq!(
        annotation_type_ref(&qualified),
        Some(TypeRef::named(
            [Name::new("a"), Name::new("b")],
            Name::new("Foo")
        ))
    );

    let outer_marker = single_annotation("@Outer.Marker() class A {}");
    assert_eq!(
        segments_as_strs(&annotation_type_segments(&outer_marker)),
        vec!["Outer", "Marker"]
    );
    assert_eq!(
        annotation_type_name(&outer_marker).as_deref(),
        Some("Marker")
    );
    assert_eq!(
        annotation_type_ref(&outer_marker),
        Some(TypeRef::named([Name::new("Outer")], Name::new("Marker")))
    );
}

#[test]
fn annotation_type_helpers_return_empty_and_none_for_missing_name_and_unnamed_pattern() {
    // Malformed `@` without an annotation name.
    let (db, sf) = single_java_sealed("@ class Broken {}");
    let root = full_root(db.db(), sf);
    let broken_ann = annotations_in(&root)
        .into_iter()
        .next()
        .expect("broken annotation node");
    assert!(annotation_type_segments(&broken_ann).is_empty());
    assert_eq!(annotation_type_name(&broken_ann), None);
    assert_eq!(annotation_type_ref(&broken_ann), None);

    // Annotation attached to a Java unnamed pattern (`UNNAMED_PATTERN`) returns empty segments.
    let pattern_src =
        "class P { record Box(int v) {} void f(Object o) { if (o instanceof Box(@Ann _)) {} } }";
    let (db, sf) = single_java_sealed(pattern_src);
    let root = full_root(db.db(), sf);
    let ann = annotations_in(&root)
        .into_iter()
        .next()
        .expect("annotation on unnamed pattern");
    assert_eq!(
        ann.parent().and_then(|p| p.parent()).map(|gp| gp.kind()),
        Some(SyntaxKind::UNNAMED_PATTERN),
        "fixture must parse annotation inside UNNAMED_PATTERN"
    );
    assert!(annotation_type_segments(&ann).is_empty());
    assert_eq!(annotation_type_name(&ann), None);
    assert_eq!(annotation_type_ref(&ann), None);
}

// ---------------------------------------------------------------------------
// target_element_types
// ---------------------------------------------------------------------------

#[test]
fn target_element_types_extracts_single_multiple_qualified_and_all_element_types() {
    let single = single_annotation_decl("@Target(ElementType.METHOD) @interface A {}");
    assert_eq!(target_element_types(&single), Some(set_of(&["METHOD"])));

    let multi =
        single_annotation_decl("@Target({ElementType.TYPE, ElementType.FIELD}) @interface B {}");
    assert_eq!(
        target_element_types(&multi),
        Some(set_of(&["TYPE", "FIELD"]))
    );

    let qualified_elem = single_annotation_decl(
        "@Target(java.lang.annotation.ElementType.LOCAL_VARIABLE) @interface C {}",
    );
    assert_eq!(
        target_element_types(&qualified_elem),
        Some(set_of(&["LOCAL_VARIABLE"]))
    );

    let qualified_target = single_annotation_decl(
        "@Retention(RetentionPolicy.RUNTIME) @java.lang.annotation.Target({ElementType.CONSTRUCTOR, ElementType.PARAMETER}) @interface D {}",
    );
    assert_eq!(
        target_element_types(&qualified_target),
        Some(set_of(&["CONSTRUCTOR", "PARAMETER"]))
    );

    // Every one of the 12 JLS ElementType constants is recognized.
    let all_decl_src = format!(
        "@Target({{{}}}) @interface All {{}}",
        ALL_ELEMENT_TYPES
            .iter()
            .map(|e| format!("ElementType.{e}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let all_decl = single_annotation_decl(&all_decl_src);
    assert_eq!(
        target_element_types(&all_decl),
        Some(set_of(ALL_ELEMENT_TYPES))
    );
}

#[test]
fn target_element_types_handles_missing_empty_and_unknown_targets() {
    let plain = single_annotation_decl("@interface Plain {}");
    assert_eq!(target_element_types(&plain), None);

    let other_meta = single_annotation_decl("@Documented @Retention(RUNTIME) @interface Meta {}");
    assert_eq!(target_element_types(&other_meta), None);

    // Current implementation treats empty `@Target({})` and unknown constants as None.
    let empty_target = single_annotation_decl("@Target({}) @interface Empty {}");
    assert_eq!(target_element_types(&empty_target), None);

    let unknown_only =
        single_annotation_decl("@Target(ElementType.NOT_A_TARGET) @interface Bad {}");
    assert_eq!(target_element_types(&unknown_only), None);

    // Known constants alongside unknown ones retain the known constants.
    let mixed = single_annotation_decl(
        "@Target({ElementType.RECORD_COMPONENT, ElementType.BOGUS, ElementType.MODULE}) @interface Mixed {}",
    );
    assert_eq!(
        target_element_types(&mixed),
        Some(set_of(&["RECORD_COMPONENT", "MODULE"]))
    );
}

// ---------------------------------------------------------------------------
// annotation_decl_node
// ---------------------------------------------------------------------------

#[test]
fn annotation_decl_node_locates_top_level_and_nested_source_annotations() {
    let source = r#"
package p.q;

@interface TopAnn {}

class OuterA {
    @interface Shared {}
    class Mid {
        @interface Deep {}
    }
}

class OuterB {
    @interface Shared {}
}

class PlainClass {}
"#;
    let (db, _sf) = single_java_sealed(source);

    let top_id = resolve_type_id(db.db(), "p.q", "TopAnn").expect("TopAnn");
    let top_node = annotation_decl_node(db.db(), top_id).expect("TopAnn node");
    assert_eq!(top_node.kind(), SyntaxKind::ANNOTATION_DECL);
    assert!(top_node.text().to_string().contains("TopAnn"));

    let outer_a = resolve_type_id(db.db(), "p.q", "OuterA").expect("OuterA");
    let outer_b = resolve_type_id(db.db(), "p.q", "OuterB").expect("OuterB");
    let shared_a = declared_nested_type_id(db.db(), outer_a, "Shared").expect("OuterA.Shared");
    let shared_b = declared_nested_type_id(db.db(), outer_b, "Shared").expect("OuterB.Shared");
    let mid = declared_nested_type_id(db.db(), outer_a, "Mid").expect("OuterA.Mid");
    let deep = declared_nested_type_id(db.db(), mid, "Deep").expect("OuterA.Mid.Deep");

    let node_a = annotation_decl_node(db.db(), shared_a).expect("OuterA.Shared node");
    let node_b = annotation_decl_node(db.db(), shared_b).expect("OuterB.Shared node");
    assert_ne!(
        node_a.text_range(),
        node_b.text_range(),
        "sibling classes with same-named @interface must resolve distinct CST nodes"
    );

    let deep_node = annotation_decl_node(db.db(), deep).expect("Deep node");
    assert_eq!(deep_node.kind(), SyntaxKind::ANNOTATION_DECL);
    assert!(deep_node.text().to_string().contains("Deep"));

    // Plain class is not an ANNOTATION_DECL.
    let plain_id = resolve_type_id(db.db(), "p.q", "PlainClass").expect("PlainClass");
    assert_eq!(annotation_decl_node(db.db(), plain_id), None);

    // Bytecode and Error origins always return None.
    let synthetic_bytecode = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("java.lang", &["Override"]),
    );
    assert_eq!(annotation_decl_node(db.db(), synthetic_bytecode), None);

    let error_tid = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("", &["Missing"]),
    );
    assert_eq!(annotation_decl_node(db.db(), error_tid), None);
}

// ---------------------------------------------------------------------------
// annotation_applies_to (source and bytecode)
// ---------------------------------------------------------------------------

#[test]
fn annotation_applies_to_checks_every_element_type_on_source_annotations() {
    let source = r#"
@Target(ElementType.METHOD)
@interface MethodOnly {}

@Target({ElementType.TYPE, ElementType.FIELD, ElementType.RECORD_COMPONENT, ElementType.TYPE_USE})
@interface Selected {}

@interface Unrestricted {}

@Target({})
@interface EmptyTarget {}

class NotAnAnnotation {}
"#;
    let (db, _sf) = single_java_sealed(source);

    let method_only = resolve_type_id(db.db(), "", "MethodOnly").expect("MethodOnly");
    for &elem in ALL_ELEMENT_TYPES {
        assert_eq!(
            annotation_applies_to(db.db(), method_only, elem),
            Some(elem == "METHOD"),
            "MethodOnly for {elem}"
        );
    }

    let selected = resolve_type_id(db.db(), "", "Selected").expect("Selected");
    let expected_selected = ["TYPE", "FIELD", "RECORD_COMPONENT", "TYPE_USE"];
    for &elem in ALL_ELEMENT_TYPES {
        assert_eq!(
            annotation_applies_to(db.db(), selected, elem),
            Some(expected_selected.contains(&elem)),
            "Selected for {elem}"
        );
    }

    // No @Target admits every queried element context in the current implementation.
    let unrestricted = resolve_type_id(db.db(), "", "Unrestricted").expect("Unrestricted");
    for &elem in ALL_ELEMENT_TYPES {
        assert_eq!(
            annotation_applies_to(db.db(), unrestricted, elem),
            Some(true),
            "Unrestricted for {elem}"
        );
    }

    // Empty @Target({}) currently yields None from target_element_types -> Some(true).
    let empty_target = resolve_type_id(db.db(), "", "EmptyTarget").expect("EmptyTarget");
    assert_eq!(
        annotation_applies_to(db.db(), empty_target, "METHOD"),
        Some(true)
    );

    // A non-annotation source class has no ANNOTATION_DECL node -> None.
    let not_ann = resolve_type_id(db.db(), "", "NotAnAnnotation").expect("NotAnAnnotation");
    assert_eq!(annotation_applies_to(db.db(), not_ann, "TYPE"), None);
}

#[test]
fn annotation_applies_to_covers_all_twelve_element_types_individually() {
    let mut source = String::new();
    for (idx, &elem) in ALL_ELEMENT_TYPES.iter().enumerate() {
        source.push_str(&format!(
            "@Target(ElementType.{elem}) @interface Only{idx} {{}}\n"
        ));
    }
    let (db, _sf) = single_java_sealed(&source);

    for (idx, &expected) in ALL_ELEMENT_TYPES.iter().enumerate() {
        let name = format!("Only{idx}");
        let tid = resolve_type_id(db.db(), "", &name).expect("annotation resolved");
        for &elem in ALL_ELEMENT_TYPES {
            assert_eq!(
                annotation_applies_to(db.db(), tid, elem),
                Some(elem == expected),
                "{name} queried for {elem}"
            );
        }
    }
}

/// Builds a minimal Java 17 `@interface` class file (`ACC_PUBLIC | ACC_INTERFACE |
/// ACC_ABSTRACT | ACC_ANNOTATION`), optionally carrying a `RuntimeVisibleAnnotations`
/// `@java.lang.annotation.Target({ElementType...})` attribute.
fn synthetic_annotation_class(internal_name: &str, targets: Option<&[&str]>) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut entry = vec![1u8];
        entry.extend(u16::try_from(s.len()).expect("utf8 len fits").to_be_bytes());
        entry.extend_from_slice(s.as_bytes());
        entry
    };

    let mut pool = vec![
        utf8(internal_name),                     // #1
        vec![7, 0, 1],                           // #2 this_class
        utf8("java/lang/Object"),                // #3
        vec![7, 0, 3],                           // #4 super_class
        utf8("java/lang/annotation/Annotation"), // #5
        vec![7, 0, 5],                           // #6 interface
    ];
    if let Some(elems) = targets {
        pool.push(utf8("RuntimeVisibleAnnotations")); // #7
        pool.push(utf8("Ljava/lang/annotation/Target;")); // #8
        pool.push(utf8("value")); // #9
        pool.push(utf8("Ljava/lang/annotation/ElementType;")); // #10
        for elem in elems {
            pool.push(utf8(elem)); // #11 + i
        }
    }

    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61];
    out.extend(
        u16::try_from(pool.len() + 1)
            .expect("pool fits")
            .to_be_bytes(),
    );
    for entry in &pool {
        out.extend_from_slice(entry);
    }
    // access_flags: PUBLIC | INTERFACE | ABSTRACT | ANNOTATION
    out.extend(0x2601u16.to_be_bytes());
    // this_class = #2, super_class = #4, interfaces = [#6], fields = 0, methods = 0
    out.extend([0, 2, 0, 4, 0, 1, 0, 6, 0, 0, 0, 0]);

    match targets {
        None => out.extend([0, 0]),
        Some(elems) => {
            let mut attr = Vec::new();
            attr.extend(1u16.to_be_bytes()); // num_annotations
            attr.extend(8u16.to_be_bytes()); // type_index -> Target
            attr.extend(1u16.to_be_bytes()); // num_element_value_pairs
            attr.extend(9u16.to_be_bytes()); // element_name_index -> "value"
            attr.push(b'['); // array_value
            attr.extend(u16::try_from(elems.len()).expect("elems fit").to_be_bytes());
            for idx in 0..elems.len() {
                attr.push(b'e'); // enum_const_value
                attr.extend(10u16.to_be_bytes()); // ElementType descriptor
                attr.extend(u16::try_from(11 + idx).expect("cp idx fits").to_be_bytes());
            }
            out.extend(1u16.to_be_bytes()); // attributes_count
            out.extend(7u16.to_be_bytes()); // RuntimeVisibleAnnotations
            out.extend(
                u32::try_from(attr.len())
                    .expect("attr len fits")
                    .to_be_bytes(),
            );
            out.extend_from_slice(&attr);
        }
    }
    out
}

#[test]
fn annotation_applies_to_reads_bytecode_targets_from_synthetic_class_files() {
    let override_bytes = synthetic_annotation_class("java/lang/Override", Some(&["METHOD"]));
    let func_iface_bytes =
        synthetic_annotation_class("java/lang/FunctionalInterface", Some(&["TYPE"]));
    let target_bytes =
        synthetic_annotation_class("java/lang/annotation/Target", Some(&["ANNOTATION_TYPE"]));
    let deprecated_bytes = synthetic_annotation_class(
        "java/lang/Deprecated",
        Some(&[
            "CONSTRUCTOR",
            "FIELD",
            "LOCAL_VARIABLE",
            "METHOD",
            "PACKAGE",
            "MODULE",
            "PARAMETER",
            "TYPE",
        ]),
    );
    let unrestricted_bytes = synthetic_annotation_class("p/Unrestricted", None);

    let archives = MemoryArchiveReader::new();
    let jar_entry = archives.add_entries(
        "memory://ann-targets.jar",
        &[
            ("java/lang/Override.class", &override_bytes),
            ("java/lang/FunctionalInterface.class", &func_iface_bytes),
            ("java/lang/annotation/Target.class", &target_bytes),
            ("java/lang/Deprecated.class", &deprecated_bytes),
            ("p/Unrestricted.class", &unrestricted_bytes),
        ],
    );

    let mut db = TestDb::new();
    let _ = db.add_java("class Probe {}");
    db.db_mut().set_archive_reader(Arc::new(archives));
    let cp = ClasspathInput::new(db.db(), Arc::from([jar_entry]));
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    // java.lang.Override -> @Target(ElementType.METHOD)
    let override_tid =
        classpath_type_id(db.db(), "java.lang", "Override").expect("java.lang.Override");
    assert_eq!(annotation_decl_node(db.db(), override_tid), None);
    for &elem in ALL_ELEMENT_TYPES {
        assert_eq!(
            annotation_applies_to(db.db(), override_tid, elem),
            Some(elem == "METHOD"),
            "java.lang.Override for {elem}"
        );
    }

    // java.lang.FunctionalInterface -> @Target(ElementType.TYPE)
    let func_iface = classpath_type_id(db.db(), "java.lang", "FunctionalInterface")
        .expect("java.lang.FunctionalInterface");
    for &elem in ALL_ELEMENT_TYPES {
        assert_eq!(
            annotation_applies_to(db.db(), func_iface, elem),
            Some(elem == "TYPE"),
            "java.lang.FunctionalInterface for {elem}"
        );
    }

    // java.lang.annotation.Target -> @Target(ElementType.ANNOTATION_TYPE)
    let target_tid = classpath_type_id(db.db(), "java.lang.annotation", "Target")
        .expect("java.lang.annotation.Target");
    for &elem in ALL_ELEMENT_TYPES {
        assert_eq!(
            annotation_applies_to(db.db(), target_tid, elem),
            Some(elem == "ANNOTATION_TYPE"),
            "java.lang.annotation.Target for {elem}"
        );
    }

    // java.lang.Deprecated -> CONSTRUCTOR, FIELD, LOCAL_VARIABLE, METHOD, PACKAGE, MODULE, PARAMETER, TYPE
    let deprecated =
        classpath_type_id(db.db(), "java.lang", "Deprecated").expect("java.lang.Deprecated");
    for allowed in [
        "METHOD",
        "TYPE",
        "FIELD",
        "CONSTRUCTOR",
        "PARAMETER",
        "LOCAL_VARIABLE",
        "PACKAGE",
        "MODULE",
    ] {
        assert_eq!(
            annotation_applies_to(db.db(), deprecated, allowed),
            Some(true),
            "{allowed}"
        );
    }
    for disallowed in [
        "TYPE_USE",
        "TYPE_PARAMETER",
        "ANNOTATION_TYPE",
        "RECORD_COMPONENT",
    ] {
        assert_eq!(
            annotation_applies_to(db.db(), deprecated, disallowed),
            Some(false),
            "{disallowed}"
        );
    }

    // Bytecode annotation without @Target admits every element context.
    let unrestricted = classpath_type_id(db.db(), "p", "Unrestricted").expect("p.Unrestricted");
    assert_eq!(annotation_decl_node(db.db(), unrestricted), None);
    for &elem in ALL_ELEMENT_TYPES {
        assert_eq!(
            annotation_applies_to(db.db(), unrestricted, elem),
            Some(true),
            "{elem}"
        );
    }
}
