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
pub use java::{fill_implicit_permits, implied_permits};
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

pub use constants::type_annotations;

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

/// Extract the header of a Kotlin class or object declaration. The returned
/// item has an empty member list. The header uses the same name, kind, type
/// parameter and supertype extraction as [`class_item_from_node`].
pub fn kotlin_class_header_from_node(file: FileId, node: &SyntaxNode) -> Option<ClassItem> {
    kotlin::decl::collect_class_header(&mut ItemTreeCollector::new(file), node)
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
