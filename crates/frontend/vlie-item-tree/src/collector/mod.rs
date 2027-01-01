// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! ItemTree extraction: walks a diet-parsed CST and produces an [`ItemTree`].
//!
//! Entry point: [`extract_item_tree`].

mod constants;
pub(crate) mod java;
pub(crate) mod kotlin;
pub(crate) mod types;

pub use java::class::synthesize_enum_members;
pub use java::implied_permits;
pub use kotlin::annot::kt_annotation_entry as kotlin_annotation_entry;
pub(crate) use kotlin::annot::{
    kt_annotation_entries as kotlin_annotation_entries, use_site_target as kotlin_use_site_target,
};
pub use types::primitive_from_name;
pub use types::{
    java_array_of, java_dimensions, java_named_type, java_trailing_dimensions, java_type_arg_list,
    java_type_params, java_type_ref, java_variable_arity, kotlin_merge_where_constraints,
    kotlin_type_arg_list, kotlin_type_params, kotlin_type_ref,
};

use vlie_core::{FileId, Language};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::ImportSpan;

// Re-export item_tree types so submodules can `use super::*` or `use super::Foo`.
pub(crate) use crate::item_tree::{
    Annotation, AnnotationArgument, ClassItem, ClassKind, ConstructorItem, EnumConstantItem,
    FieldItem, FileAstId, FunctionItem, ImportItem, InitializerItem, Item, ItemTree, MemberItem,
    Modifiers, ModuleExports, ModuleItem, ModuleOpens, ModuleProvides, ModuleRequires, Name,
    PackageName, ParamItem, PrimitiveType, PropertyItem, TypeAliasItem, TypeParam, TypeRef,
    Variance, Visibility, WildcardBound,
};

/// Extract an [`ItemTree`] from a CST root node.
///
/// Works correctly on both diet-parsed and fully-parsed CSTs — the output must
/// be identical for both (structural-consistency guarantee, §8).
pub fn extract_item_tree(file: FileId, root: &SyntaxNode, language: Language) -> ItemTree {
    let mut col = ItemTreeCollector::new(file);
    match language {
        Language::Java => java::collect_java(&mut col, root),
        Language::Kotlin | Language::KotlinScript => kotlin::collect_kotlin(&mut col, root),
        _ => {}
    }
    col.finish()
}

#[cfg(test)]
pub(crate) use constants::type_annotations;

/// Where each import [`extract_item_tree`] reads from `root` is written,
/// index for index with its [`ItemTree::imports`]: both read each import
/// node through one function, so an import enters both or neither.
pub fn extract_import_spans(root: &SyntaxNode, language: Language) -> Vec<ImportSpan> {
    root.children()
        .filter_map(|child| match (language, child.kind()) {
            (Language::Java, SyntaxKind::IMPORT_DECL) => java::import_decl(&child),
            (Language::Java, SyntaxKind::IMPORT_MODULE_DECL) => java::module_import(&child),
            (Language::Kotlin | Language::KotlinScript, SyntaxKind::KT_IMPORT_DIRECTIVE) => {
                kotlin::import_directive(&child)
            }
            _ => None,
        })
        .map(|(_, span)| span)
        .collect()
}

/// Extract a single method's declared signature (name, type params, params,
/// return type, modifiers) directly from its own method-declaration CST
/// node, without walking a whole class body.
///
/// A local class (`class Foo { ... }` declared inside a method body) or an
/// anonymous class/object-literal has no `ItemTree` entry of its own — only
/// a lowering-time `CstPtr` (text range + kind) back into the enclosing
/// file's full CST, recorded on `vlie_hir_queries::AnonMethodInfo`. This is the one
/// piece `ItemTree`'s per-file extraction was never meant to reach (it walks
/// declaration nodes only, never descending into a method body to find a
/// nested class); reusing the exact per-method extraction the ordinary
/// class-body walk already does, on just the one node the caller already
/// resolved, avoids re-deriving the same param/return/type-param resolution
/// logic a second time for this one case.
pub fn method_item_from_node(
    file: FileId,
    node: &SyntaxNode,
    language: Language,
) -> Option<FunctionItem> {
    let mut col = ItemTreeCollector::new(file);
    match language {
        Language::Java => java::class::collect_method(&mut col, node),
        Language::Kotlin | Language::KotlinScript => kotlin::decl::collect_function(&mut col, node),
        _ => None,
    }
}

/// The constructor a Java constructor declaration node declares, read the way
/// the item tree reads a member constructor; the counterpart of
/// [`method_item_from_node`] for a local class's constructors. `None` for a
/// node that declares no constructor.
pub fn java_constructor_item_from_node(file: FileId, node: &SyntaxNode) -> Option<ConstructorItem> {
    if node.kind() != SyntaxKind::CONSTRUCTOR_DECL {
        return None;
    }
    let mut col = ItemTreeCollector::new(file);
    java::class::collect_constructor(&mut col, node)
}

/// The fields a Java field declaration node of a class body declares, one
/// per variable, read the way the item tree reads a member field; the
/// counterpart of [`method_item_from_node`] for the field initializers of an
/// anonymous or local class. Empty for any other language.
pub fn java_field_items_from_node(file: FileId, node: &SyntaxNode) -> Vec<FieldItem> {
    let mut col = ItemTreeCollector::new(file);
    java::class::collect_fields(&mut col, node, ClassKind::Class)
}

/// The members a Java anonymous class body declares, read the way the item
/// tree reads a named class's body: one member per field variable, then each
/// method, initializer and member type in source order. An anonymous class
/// has no declaration node of its own for [`class_item_from_node`] to read,
/// only the `CLASS_BODY` of the creation that declares it.
pub fn java_anonymous_class_members(file: FileId, body: &SyntaxNode) -> Box<[MemberItem]> {
    let mut col = ItemTreeCollector::new(file);
    java::class::collect_class_body(&mut col, body, ClassKind::Class)
}

/// The property the `KT_PROPERTY_DECL` `node` of a class declared inside a
/// body declares, read the way the item tree reads a member property.
pub fn kotlin_property_item_from_node(file: FileId, node: &SyntaxNode) -> Option<PropertyItem> {
    kotlin::decl::collect_property(&mut ItemTreeCollector::new(file), node)
}

/// The constructor the `KT_SECONDARY_CONSTRUCTOR` `node` of a class declared
/// inside a body declares, read the way the item tree reads a member one.
pub fn kotlin_constructor_item_from_node(
    file: FileId,
    node: &SyntaxNode,
) -> Option<ConstructorItem> {
    kotlin::decl::collect_secondary_constructor(&mut ItemTreeCollector::new(file), node)
}

/// The members a Kotlin object expression's body declares, read the way the
/// item tree reads an `object` declaration's body, which a `KT_CLASS_BODY`
/// of the expression shares with it. An object expression has no declaration
/// node of its own for the item tree to read, only the body of the expression
/// that declares it.
pub fn kotlin_object_literal_members(file: FileId, body: &SyntaxNode) -> Box<[MemberItem]> {
    let mut col = ItemTreeCollector::new(file);
    kotlin::decl::collect_class_body(&mut col, body, ClassKind::Object)
}

/// The names of `val`/`var` properties declared in the primary constructor of
/// a Kotlin class declaration node, in source order, matching the collector's
/// own normalized property names.
pub fn kotlin_primary_constructor_property_names(node: &SyntaxNode) -> Vec<Name> {
    kotlin::decl::primary_constructor_property_names(node)
}

/// Extract a full [`ClassItem`] — fields, methods, supertypes, everything an
/// ordinary top-level/nested class's own `ItemTree` entry carries — directly
/// from a local class's declaration-site CST node, without walking the whole
/// file's item tree (which never descends into a method body to find one).
///
/// Mirrors [`method_item_from_node`] for the same reason (see its doc
/// comment): a local class has no `ItemTree` entry of its own, only a
/// lowering-time `CstPtr` back into the file's full CST
/// (`vlie_hir_queries::LocalClassInfo::declaration_site`). Used to answer field
/// lookup on a local class, which `method_item_from_node` alone can't: it
/// only ever extracts one already-located method, never the class's other
/// members.
///
/// `node.kind()` must be one of the four Java class-like declaration kinds a
/// local class can take (`CLASS_DECL`, `INTERFACE_DECL`, `ENUM_DECL`,
/// `RECORD_DECL`; a local `@interface` is not legal Java), or Kotlin's
/// `KT_CLASS_DECL` or `KT_OBJECT_DECL`.
pub fn class_item_from_node(
    file: FileId,
    node: &SyntaxNode,
    language: Language,
) -> Option<ClassItem> {
    let mut col = ItemTreeCollector::new(file);
    if !matches!(language, Language::Java) {
        return match node.kind() {
            SyntaxKind::KT_CLASS_DECL => kotlin::decl::collect_class(&mut col, node),
            SyntaxKind::KT_OBJECT_DECL => {
                kotlin::decl::collect_object(&mut col, node, ClassKind::Object)
            }
            _ => None,
        };
    }
    let kind = match node.kind() {
        SyntaxKind::CLASS_DECL => ClassKind::Class,
        SyntaxKind::INTERFACE_DECL => ClassKind::Interface,
        SyntaxKind::ENUM_DECL => ClassKind::Enum,
        SyntaxKind::RECORD_DECL => ClassKind::Record,
        _ => return None,
    };
    java::class::collect_class(&mut col, node, kind)
}

// ── Collector state ──────────────────────────────────────────────────────────

pub(crate) struct ItemTreeCollector {
    file: FileId,
    pub(crate) items: Vec<Item>,
    pub(crate) imports: Vec<ImportItem>,
    pub(crate) package: Option<PackageName>,
    pub(crate) file_annotations: Vec<Annotation>,
    next_ast_id: u32,
}

impl ItemTreeCollector {
    fn new(file: FileId) -> Self {
        Self {
            file,
            items: Vec::new(),
            imports: Vec::new(),
            package: None,
            file_annotations: Vec::new(),
            next_ast_id: 0,
        }
    }

    /// Allocate a stable ID for a declaration node.
    pub(crate) fn alloc_id(&mut self) -> FileAstId {
        let id = FileAstId(self.next_ast_id);
        self.next_ast_id += 1;
        id
    }

    fn finish(self) -> ItemTree {
        ItemTree {
            file: self.file,
            items: self.items.into_boxed_slice(),
            imports: self.imports.into_boxed_slice(),
            package: self.package,
            file_annotations: self.file_annotations.into_boxed_slice(),
        }
    }
}

// ── Token helpers ────────────────────────────────────────────────────────────

/// Collect a dot-separated qualified name path from IDENT + DOT tokens.
pub(crate) fn collect_qualified_name(node: &SyntaxNode) -> Box<[Name]> {
    use rowan::NodeOrToken;
    // Each segment is wrapped in a NAME / NAME_REF node; fall back to bare IDENT tokens
    // for segments that have not (yet) been wrapped.
    node.children_with_tokens()
        .filter_map(|c| match c {
            NodeOrToken::Node(n)
                if matches!(
                    n.kind(),
                    SyntaxKind::NAME
                        | SyntaxKind::NAME_REF
                        | SyntaxKind::KT_NAME
                        | SyntaxKind::KT_NAME_REF
                ) =>
            {
                n.children_with_tokens()
                    .filter_map(|c| c.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| Name::new(vlie_parse_queries::identifier_name(t.text())))
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                Some(Name::new(vlie_parse_queries::identifier_name(t.text())))
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .into_boxed_slice()
}

/// Find the first child node with the given kind.
pub(crate) fn child_node(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxNode> {
    node.children().find(|c| c.kind() == kind)
}

/// Collect all child nodes with the given kind.
pub(crate) fn child_nodes(node: &SyntaxNode, kind: SyntaxKind) -> Vec<SyntaxNode> {
    node.children().filter(|c| c.kind() == kind).collect()
}

#[cfg(test)]
mod tests {
    //! Tests for ItemTree extraction from Java and Kotlin CSTs.

    use vlie_core::{FileId, Language};
    use vlie_parse_queries::{AstNode, ParseMode, parse_java, parse_kotlin};

    use crate::{
        Annotation, AnnotationArgument, ClassItem, ClassKind, FileAstId, Item, MemberItem,
        Modifiers, Name, PropertyItem, TypeRef, Visibility, extract_item_tree,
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
                explicit_field: Some(crate::item_tree::ExplicitBackingField {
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
        crate::ItemTree,
        crate::ItemTree,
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
        let has_initializer = |tree: &crate::ItemTree| {
            let Item::Class(class) = &tree.items[2] else {
                panic!("class C")
            };
            class
                .members
                .iter()
                .filter_map(|m| match m {
                    MemberItem::Property(p) => {
                        Some((p.name.as_str().to_owned(), p.has_initializer))
                    }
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
}
