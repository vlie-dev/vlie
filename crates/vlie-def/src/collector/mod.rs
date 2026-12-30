// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! ItemTree extraction: walks a diet-parsed CST and produces an [`ItemTree`].
//!
//! Entry point: [`extract_item_tree`].

mod constants;
pub(crate) mod java;
pub(crate) mod kotlin;
pub(crate) mod types;

pub(crate) use java::class::is_java_type as java_is_type;
pub use java::implied_permits;
pub use kotlin::annot::kt_annotation_entry as kotlin_annotation_entry;
pub(crate) use kotlin::annot::{
    kt_annotation_entries as kotlin_annotation_entries, kt_annotations as kotlin_annotations,
    use_site_target as kotlin_use_site_target,
};
pub(crate) use types::primitive_from_name;
pub use types::{
    java_array_of, java_dimensions, java_named_type, java_trailing_dimensions, java_type_arg_list,
    java_type_params, java_type_ref, java_variable_arity, kotlin_merge_where_constraints,
    kotlin_type_arg_list, kotlin_type_params, kotlin_type_ref,
};

use vlie_common::{FileId, Language, SyntaxKind};
use vlie_parser::SyntaxNode;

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
/// file's full CST, recorded on `vlie_hir::AnonMethodInfo`. This is the one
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
/// (`vlie_hir::LocalClassInfo::declaration_site`). Used to answer field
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
                    .map(|t| Name::new(vlie_parser::identifier_name(t.text())))
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                Some(Name::new(vlie_parser::identifier_name(t.text())))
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

    use vlie_common::{FileId, Language};
    use vlie_parser::{AstNode, ParseMode, parse_java, parse_kotlin};

    use crate::{
        ClassKind, ImportItem, Item, MemberItem, Modifiers, Name, PrimitiveType, TypeRef,
        Visibility, extract_item_tree,
    };

    fn java_tree(src: &str) -> crate::ItemTree {
        let parse = parse_java(src, ParseMode::Diet);
        let root = parse.tree().syntax().clone();
        extract_item_tree(FileId::new(0), &root, Language::Java)
    }

    fn kotlin_tree(src: &str) -> crate::ItemTree {
        let parse = parse_kotlin(src, ParseMode::Diet);
        let root = parse.tree().syntax().clone();
        extract_item_tree(FileId::new(0), &root, Language::Kotlin)
    }

    // ── Java tests ────────────────────────────────────────────────────────────────

    /// ADR-0687: a Java annotation argument records an array initializer's
    /// elements and a class literal's written name.
    #[test]
    fn java_annotation_captures_arrays_and_class_literals() {
        let tree = java_tree(
            "@A(prefix = {\"m\", \"_\"}, types = java.util.List.class, none = int.class, \
             arr = String[].class) @B({X.class, Y.class}) class C {}",
        );
        let Some(Item::Class(class)) = tree.items.first() else {
            panic!("no class");
        };
        let names = |segments: &[Name]| {
            segments
                .iter()
                .map(Name::as_str)
                .collect::<Vec<_>>()
                .join(".")
        };
        let a = &class.annotations[0];
        let prefix = a.arguments[0].elements.as_deref().unwrap();
        let strings: Vec<_> = prefix
            .iter()
            .map(|e| e.string_value.as_deref().unwrap())
            .collect();
        assert_eq!(strings, ["m", "_"]);
        assert_eq!(
            names(a.arguments[1].class_literal.as_deref().unwrap()),
            "java.util.List"
        );
        assert!(a.arguments[2].class_literal.is_none());
        assert!(a.arguments[3].class_literal.is_none());
        let b = &class.annotations[1];
        let classes: Vec<_> = b.arguments[0]
            .elements
            .as_deref()
            .unwrap()
            .iter()
            .map(|e| names(e.class_literal.as_deref().unwrap()))
            .collect();
        assert_eq!(classes, ["X", "Y"]);
    }

    /// ADR-0391 step 4: a sealed type with no `permits` clause permits the
    /// file's direct subtypes, nested ones by their path, and nothing else.
    #[test]
    fn java_sealed_type_without_permits_permits_its_file_subtypes() {
        let tree = java_tree(
            "sealed interface S { final class In implements S {} }\n\
             final class A implements S {}\n\
             class Other {}\n\
             sealed class Lone {}",
        );
        let class = |name: &str| {
            tree.items.iter().find_map(|item| match item {
                Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == name) => Some(c),
                _ => None,
            })
        };
        let permitted: Vec<String> = class("S")
            .expect("S")
            .permits
            .iter()
            .map(|p| match p {
                TypeRef::Named {
                    qualifier, name, ..
                } => qualifier
                    .iter()
                    .chain([name])
                    .map(|n| n.as_str())
                    .collect::<Vec<_>>()
                    .join("."),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(permitted, ["S.In", "A"]);
        assert!(class("Lone").expect("Lone").permits.is_empty());
    }

    #[test]
    fn java_empty_file() {
        let tree = java_tree("");
        assert!(tree.items.is_empty());
        assert!(tree.imports.is_empty());
        assert!(tree.package.is_none());
    }

    #[test]
    fn java_package() {
        let tree = java_tree("package com.example.app;");
        let pkg = tree.package.expect("package expected");
        let segs: Vec<&str> = pkg.segments().iter().map(|n| n.as_str()).collect();
        assert_eq!(segs, ["com", "example", "app"]);
    }

    #[test]
    fn java_named_import() {
        let tree = java_tree("import java.util.List;");
        assert_eq!(tree.imports.len(), 1);
        match &tree.imports[0] {
            ImportItem::Named {
                path, alias: None, ..
            } => {
                let segs: Vec<&str> = path.iter().map(|n| n.as_str()).collect();
                assert_eq!(segs, ["java", "util", "List"]);
            }
            other => panic!("expected Named import, got {other:?}"),
        }
    }

    #[test]
    fn java_wildcard_import() {
        let tree = java_tree("import java.util.*;");
        assert_eq!(tree.imports.len(), 1);
        match &tree.imports[0] {
            ImportItem::Star { path, .. } => {
                let segs: Vec<&str> = path.iter().map(|n| n.as_str()).collect();
                assert_eq!(segs, ["java", "util"]);
            }
            other => panic!("expected Star import, got {other:?}"),
        }
    }

    #[test]
    fn java_static_import() {
        let tree = java_tree("import static java.lang.Math.PI;");
        assert_eq!(tree.imports.len(), 1);
        match &tree.imports[0] {
            ImportItem::StaticNamed {
                path,
                member,
                alias: None,
                ..
            } => {
                let segs: Vec<&str> = path.iter().map(|n| n.as_str()).collect();
                assert_eq!(segs, ["java", "lang", "Math"]);
                assert_eq!(member.as_str(), "PI");
            }
            other => panic!("expected StaticNamed import, got {other:?}"),
        }
    }

    #[test]
    fn java_simple_class() {
        let tree = java_tree("public class Foo {}");
        assert_eq!(tree.items.len(), 1);
        let Item::Class(cls) = &tree.items[0] else {
            panic!("expected Class item")
        };
        assert_eq!(cls.name.as_ref().map(Name::as_str), Some("Foo"));
        assert_eq!(cls.kind, ClassKind::Class);
        assert_eq!(cls.visibility, Visibility::Public);
        assert!(cls.members.is_empty());
    }

    #[test]
    fn java_doc_comment_before_modifierless_method_does_not_corrupt_its_primitive_return_type() {
        // A doc comment directly before a modifier-less method (no
        // `default`/`public`/`abstract`/... — the common shape of a plain
        // interface abstract method) has nowhere else in the CST to attach:
        // `MODIFIER_LIST` closes empty (it bumped no real token), so the
        // comment's leading trivia lands as a sibling *inside* the following
        // `PRIMITIVE_TYPE` node instead, ahead of the real keyword token.
        // Before the fix, `java_primitive` read the whole node's
        // concatenated text (including that embedded comment) instead of
        // the primitive keyword token's own text, never matched a primitive
        // name, and silently produced `TypeRef::Error` — corrupting the
        // return type of every such method (real-world instance: vavr's
        // `Value.isEmpty()`) and cascading into `Cannot find method` on
        // every use of its result.
        let tree =
            java_tree("interface Value {\n    /**\n     * doc\n     */\n    boolean isEmpty();\n}");
        let Item::Class(cls) = &tree.items[0] else {
            panic!("expected Class item")
        };
        let MemberItem::Method(m) = &cls.members[0] else {
            panic!("expected Method member")
        };
        assert_eq!(m.name.as_str(), "isEmpty");
        assert_eq!(
            m.return_type,
            Some(TypeRef::Primitive(PrimitiveType::Boolean)),
            "a doc comment before a modifier-less method must not corrupt its return type"
        );
    }

    /// `ty` with each annotation where the type model holds it: `@A^n T` for
    /// one `n` classes out of the class `T` names.
    fn annotated_shape(ty: &TypeRef) -> String {
        let list = |types: &[TypeRef]| {
            types
                .iter()
                .map(annotated_shape)
                .collect::<Vec<_>>()
                .join(", ")
        };
        match ty {
            TypeRef::Annotated {
                annotations,
                outward,
                inner,
            } => {
                let mut out = String::new();
                for annotation in annotations.iter() {
                    out.push_str(&format!("@{}^{outward} ", annotation.name.as_str()));
                }
                out + &annotated_shape(inner)
            }
            TypeRef::Array { element, .. } => format!("array({})", annotated_shape(element)),
            TypeRef::Wildcard {
                bound: Some((kind, bound)),
            } => format!("? {kind:?} {}", annotated_shape(bound)),
            TypeRef::Intersection(parts) => format!("({})", list(parts)),
            TypeRef::Named {
                name, type_args, ..
            } if type_args.is_empty() => name.as_str().to_string(),
            TypeRef::Named {
                name, type_args, ..
            } => format!("{}<{}>", name.as_str(), list(type_args)),
            other => format!("{other:?}"),
        }
    }

    /// REQ-1003: a Java type keeps each type-use annotation on the class,
    /// dimension, argument or bound it stands on (JLS 9.7.4).
    #[test]
    fn java_type_keeps_its_type_use_annotations() {
        let tree = java_tree(
            "class C<T extends @A Object & @B Runnable> extends @A Base implements @B I {
                List<@A String> argument;
                List<? extends @A String> bound;
                String @A [] @B [] dimensions;
                String @A [] trailing @B [], second;
                Outer.@B Inner member;
                a.b.@A Outer.@B Inner both;
                <U> @A String result() throws @B E { return null; }
                void variable(String @A ... xs, String @A [] @B ... ys) {}
                @A String declaration;
            }",
        );
        let Some(Item::Class(class)) = tree.items.first() else {
            panic!("no class");
        };
        let field = |name: &str| {
            class
                .members
                .iter()
                .find_map(|m| match m {
                    MemberItem::Field(f) if f.name.as_str() == name => {
                        Some(annotated_shape(&f.type_ref))
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(field("argument"), "List<@A^0 String>");
        assert_eq!(field("bound"), "List<? Extends @A^0 String>");
        assert_eq!(field("dimensions"), "@A^0 array(@B^0 array(String))");
        // The dimensions after a name stand outside the type's own
        // (JLS 10.2).
        assert_eq!(field("trailing"), "@B^0 array(@A^0 array(String))");
        assert_eq!(field("second"), "@A^0 array(String)");
        assert_eq!(field("member"), "@B^0 Inner");
        assert_eq!(field("both"), "@A^1 @B^0 Inner");
        // An annotation before a declaration's type is the declaration's.
        assert_eq!(field("declaration"), "String");

        let method = |name: &str| {
            class
                .members
                .iter()
                .find_map(|m| match m {
                    MemberItem::Method(f) if f.name.as_str() == name => Some(f),
                    _ => None,
                })
                .unwrap()
        };
        let result = method("result");
        assert_eq!(
            annotated_shape(result.return_type.as_ref().unwrap()),
            "@A^0 String"
        );
        let variable: Vec<String> = method("variable")
            .params
            .iter()
            .map(|p| annotated_shape(&p.type_ref))
            .collect();
        assert_eq!(
            variable,
            ["@A^0 array(String)", "@A^0 array(@B^0 array(String))"]
        );

        let supertypes: Vec<String> = class
            .superclass
            .iter()
            .chain(class.interfaces.iter())
            .map(annotated_shape)
            .collect();
        assert_eq!(supertypes, ["@A^0 Base", "@B^0 I"]);
        let bounds: Vec<String> = class.type_params[0]
            .bounds
            .iter()
            .map(annotated_shape)
            .collect();
        assert_eq!(bounds.join(" & "), "(@A^0 Object, @B^0 Runnable)");
    }

    #[test]
    fn java_abstract_class() {
        let tree = java_tree("public abstract class Base {}");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(cls.visibility, Visibility::Public);
        assert!(cls.modifiers.contains(Modifiers::ABSTRACT));
    }

    #[test]
    fn java_interface() {
        let tree = java_tree("public interface Runnable { void run(); }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(cls.kind, ClassKind::Interface);
        assert_eq!(cls.name.as_ref().map(Name::as_str), Some("Runnable"));
    }

    #[test]
    fn java_interface_field_without_modifier_is_implicitly_public_static_final() {
        // JLS 9.3: an interface field with no modifiers written at all is
        // still implicitly `public static final` — regression test for a bug
        // where such a field defaulted to `Visibility::PackagePrivate` (the
        // ordinary class-member default), making it inaccessible by its
        // unqualified name from an implementing class in another package.
        let tree = java_tree("interface IEntry { int STATE_IN_USE = 1; }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let MemberItem::Field(f) = &cls.members[0] else {
            panic!("expected Field member")
        };
        assert_eq!(f.visibility, Visibility::Public);
        assert!(f.modifiers.contains(Modifiers::STATIC));
        assert!(f.modifiers.contains(Modifiers::FINAL));
    }

    #[test]
    fn java_annotation_element_without_modifier_is_implicitly_public_abstract() {
        // JLS 9.6.1: an annotation type element is implicitly `public
        // abstract`. Collecting the written modifiers verbatim left
        // byte-buddy's `public @interface Proxied { String value(); }` with a
        // package-private `value`, so reading it from another package
        // (`getAnnotation(Proxied.class).value()`) reported J04001.
        let tree = java_tree("public @interface Proxied { String value(); }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let MemberItem::Method(m) = &cls.members[0] else {
            panic!("expected Method member")
        };
        assert_eq!(m.visibility, Visibility::Public);
        assert!(m.modifiers.contains(Modifiers::ABSTRACT));
    }

    #[test]
    fn java_interface_method_without_modifier_is_implicitly_public() {
        // JLS 9.4: an interface method with no access modifier is implicitly
        // `public`, not package-private.
        let tree = java_tree("interface Greeter { String greet(); }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let MemberItem::Method(m) = &cls.members[0] else {
            panic!("expected Method member")
        };
        assert_eq!(m.visibility, Visibility::Public);
    }

    /// Regression test (#327): a C-style array parameter (`String args[]`,
    /// dims after the name) puts its `DIMENSIONS` node as a trailing sibling
    /// on the `PARAM` node rather than on the preceding type node. The
    /// collector used to read only the type node in front of the name, so
    /// `args` collected as plain `String` instead of `String[]` — `args[0]`
    /// would then falsely report `J08004 ArrayRequired` against a type that
    /// (per the source) really is an array.
    #[test]
    fn java_c_style_array_param_collects_as_array_type() {
        let tree = java_tree("class Main { static void main(String args[]) {} }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!("expected Class item")
        };
        let MemberItem::Method(m) = &cls.members[0] else {
            panic!("expected Method member")
        };
        assert_eq!(m.params.len(), 1);
        assert!(
            matches!(m.params[0].type_ref, crate::TypeRef::Array { .. }),
            "expected `String args[]` to collect as TypeRef::Array, got {:?}",
            m.params[0].type_ref
        );
    }

    #[test]
    fn java_interface_member_type_is_implicitly_public() {
        // JLS 9.5: a member type of an interface with no explicit access
        // modifier is implicitly `public`, unlike a member type of a class.
        let tree = java_tree("interface Owner { class Bound {} }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let MemberItem::Nested(nested) = &cls.members[0] else {
            panic!("expected nested class member")
        };
        assert_eq!(nested.name.as_ref().map(Name::as_str), Some("Bound"));
        assert_eq!(nested.visibility, Visibility::Public);
    }

    #[test]
    fn java_nested_type_that_is_implicitly_static_carries_the_modifier() {
        // JLS 8.5.1/8.9/8.10.1: a member interface, enum or record of a class
        // is implicitly `static`, and 9.5/9.6 make *every* member type of an
        // interface or annotation type static too — including a plain `class`.
        // The item tree stored only the written modifiers, so each consumer
        // re-derived the rule from the kinds, and byte-buddy's `class Binder`
        // inside `@interface FieldProxy` read as an inner class.
        for (src, what) in [
            ("class Owner { interface Member {} }", "nested interface"),
            ("class Owner { enum Member { A } }", "nested enum"),
            ("class Owner { record Member(int x) {} }", "nested record"),
            (
                "interface Owner { class Member {} }",
                "interface member class",
            ),
            (
                "@interface Owner { class Member {} }",
                "annotation member class",
            ),
        ] {
            let tree = java_tree(src);
            let Item::Class(cls) = &tree.items[0] else {
                panic!("{what}: expected class item")
            };
            let MemberItem::Nested(nested) = &cls.members[0] else {
                panic!("{what}: expected nested member")
            };
            assert!(
                nested.modifiers.contains(Modifiers::STATIC),
                "{what} must carry an implicit `static`"
            );
        }
    }

    #[test]
    fn java_inner_class_of_a_class_is_not_static() {
        // The other half of the rule: a plain member class of a *class* is an
        // inner class unless `static` is written.
        let tree = java_tree("class Owner { class Inner {} }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let MemberItem::Nested(nested) = &cls.members[0] else {
            panic!("expected nested class member")
        };
        assert!(!nested.modifiers.contains(Modifiers::STATIC));
    }

    #[test]
    fn java_enum() {
        let tree = java_tree("public enum Color { RED, GREEN, BLUE }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(cls.kind, ClassKind::Enum);
        // Enum constants are members
        let constants: Vec<&str> = cls
            .members
            .iter()
            .filter_map(|m| {
                if let MemberItem::EnumConstant(ec) = m {
                    Some(ec.name.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(constants, ["RED", "GREEN", "BLUE"]);
    }

    #[test]
    fn java_record() {
        let tree = java_tree("public record Point(int x, int y) {}");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(cls.kind, ClassKind::Record);
        assert_eq!(cls.name.as_ref().map(Name::as_str), Some("Point"));
        assert_eq!(cls.record_components.len(), 2);
        assert_eq!(cls.record_components[0].name.as_str(), "x");
        assert_eq!(cls.record_components[1].name.as_str(), "y");
    }

    #[test]
    fn java_record_component_keeps_its_annotations() {
        // A component holds its annotations with no modifier list around
        // them, and a processor plugin reads them, Lombok's `@Delegate`.
        let tree = java_tree("record Names(@Delegate @A.B java.util.List<String> names, int n) {}");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let names: Vec<Vec<(Vec<&str>, &str)>> = cls
            .record_components
            .iter()
            .map(|c| {
                c.annotations
                    .iter()
                    .map(|a| {
                        let qualifier = a.qualifier.iter().flatten().map(|q| q.as_str()).collect();
                        (qualifier, a.name.as_str())
                    })
                    .collect()
            })
            .collect();
        assert_eq!(
            names,
            [vec![(vec![], "Delegate"), (vec!["A"], "B")], vec![]]
        );
    }

    #[test]
    fn java_record_component_written_annotations() {
        use vlie_types::Nullability;

        let tree = java_tree(
            "record Person(@Nullable String nickname, @NonNull String name,
                           @example.Nullable String[] unresolved,
                           @javax.annotation.Nullable String @A ... aliases) {}",
        );
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let [nickname, name, unresolved, aliases] = cls.record_components.as_ref() else {
            panic!("expected four record components")
        };
        assert!(matches!(
            nickname.type_ref,
            TypeRef::Named {
                nullable: Nullability::Unknown,
                ..
            }
        ));
        assert!(matches!(
            name.type_ref,
            TypeRef::Named {
                nullable: Nullability::Unknown,
                ..
            }
        ));
        assert!(matches!(
            &unresolved.type_ref,
            TypeRef::Array { element, nullable: Nullability::Unknown }
                if matches!(element.as_ref(), TypeRef::Named { nullable: Nullability::Unknown, .. })
        ));
        assert_eq!(nickname.annotations[0].name.as_str(), "Nullable");
        assert_eq!(name.annotations[0].name.as_str(), "NonNull");
        assert_eq!(aliases.annotations[0].name.as_str(), "Nullable");
        assert!(aliases.modifiers.contains(Modifiers::VARARG));
        assert_eq!(annotated_shape(&aliases.type_ref), "@A^0 array(String)");
        assert!(matches!(
            aliases.type_ref.unannotated(),
            TypeRef::Array { element, nullable: Nullability::Unknown }
                if matches!(element.as_ref(), TypeRef::Named { nullable: Nullability::Unknown, .. })
        ));

        let constructor = cls
            .members
            .iter()
            .find_map(|member| match member {
                MemberItem::Constructor(constructor) => Some(constructor),
                _ => None,
            })
            .expect("expected the implicit canonical constructor");
        assert_eq!(constructor.params, cls.record_components);

        for component in &cls.record_components {
            assert!(cls.members.iter().any(|member| matches!(
                member,
                MemberItem::Field(field)
                    if field.name == component.name && field.type_ref == component.type_ref
            )));
            assert!(cls.members.iter().any(|member| matches!(
                member,
                MemberItem::Method(method)
                    if method.name == component.name
                    && method.return_type.as_ref() == Some(&component.type_ref)
            )));
        }
    }

    #[test]
    fn java_record_synthesizes_canonical_constructor_and_accessors() {
        let tree = java_tree("public record Point(int x, int y) {}");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let ctor = cls
            .members
            .iter()
            .find_map(|m| match m {
                MemberItem::Constructor(c) => Some(c),
                _ => None,
            })
            .expect("expected synthesized canonical constructor");
        assert_eq!(ctor.params.len(), 2);
        assert_eq!(ctor.visibility, Visibility::Public);

        let accessors: Vec<&str> = cls
            .members
            .iter()
            .filter_map(|m| match m {
                MemberItem::Method(f) if f.params.is_empty() => Some(f.name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(accessors, ["x", "y"]);
    }

    #[test]
    fn java_record_explicit_accessor_override_is_not_duplicated() {
        let tree =
            java_tree("record Point(int x, int y) { public int x() { return Math.abs(x); } }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let x_accessors = cls
            .members
            .iter()
            .filter(|m| matches!(m, MemberItem::Method(f) if f.name.as_str() == "x" && f.params.is_empty()))
            .count();
        assert_eq!(x_accessors, 1);
        // The explicit override has a body; the synthesized "y" accessor does not.
        let explicit_x_has_body = cls
            .members
            .iter()
            .any(|m| matches!(m, MemberItem::Method(f) if f.name.as_str() == "x" && f.has_body));
        assert!(explicit_x_has_body);
    }

    #[test]
    fn java_record_explicit_canonical_constructor_is_not_duplicated() {
        let tree = java_tree(
            "record Point(int x, int y) { public Point(int x, int y) { this.x = x; this.y = y; } }",
        );
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let ctor_count = cls
            .members
            .iter()
            .filter(|m| matches!(m, MemberItem::Constructor(c) if c.params.len() == 2))
            .count();
        assert_eq!(ctor_count, 1);
    }

    /// A constructor whose parameter names another package's `Foo` is not
    /// the canonical one, so the record still gets its own (JLS 8.10.4),
    /// while a qualifier only one side writes still matches.
    #[test]
    fn java_record_constructor_with_another_qualified_type_is_not_canonical() {
        let count_ctors = |source: &str| {
            let tree = java_tree(source);
            let Item::Class(cls) = &tree.items[0] else {
                panic!()
            };
            cls.members
                .iter()
                .filter(|m| matches!(m, MemberItem::Constructor(c) if c.params.len() == 1))
                .count()
        };
        assert_eq!(
            count_ctors("record R(a.Foo x) { R(b.Foo x) { this.x = null; } }"),
            2
        );
        assert_eq!(
            count_ctors("record R(a.Foo x) { R(Foo x) { this.x = x; } }"),
            1
        );
        assert_eq!(
            count_ctors(
                "record R(java.util.Map.Entry<String, String> e) { R(Map.Entry<String, String> e) { this.e = e; } }"
            ),
            1
        );
    }

    #[test]
    fn java_annotation_type() {
        let tree = java_tree("public @interface MyAnnotation {}");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(cls.kind, ClassKind::AnnotationDecl);
    }

    #[test]
    fn java_class_with_method() {
        let tree = java_tree("class Foo { public void run() {} }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let methods: Vec<&str> = cls
            .members
            .iter()
            .filter_map(|m| {
                if let MemberItem::Method(f) = m {
                    Some(f.name.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(methods, ["run"]);
    }

    #[test]
    fn java_class_with_fields() {
        let tree =
            java_tree("class Foo { private int x; public static final String NAME = \"foo\"; }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let fields: Vec<&str> = cls
            .members
            .iter()
            .filter_map(|m| {
                if let MemberItem::Field(f) = m {
                    Some(f.name.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(fields, ["x", "NAME"]);
    }

    #[test]
    fn java_class_with_constructor() {
        let tree = java_tree("class Foo { public Foo(int x) {} }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert!(
            cls.members
                .iter()
                .any(|m| matches!(m, MemberItem::Constructor(_)))
        );
    }

    #[test]
    fn java_nested_class() {
        let tree = java_tree("class Outer { static class Inner {} }");
        let Item::Class(outer) = &tree.items[0] else {
            panic!()
        };
        let nested: Vec<_> = outer
            .members
            .iter()
            .filter_map(|m| {
                if let MemberItem::Nested(c) = m {
                    Some(c)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(nested.len(), 1);
        assert_eq!(nested[0].name.as_ref().map(Name::as_str), Some("Inner"));
    }

    #[test]
    fn java_class_multiple_items() {
        let src = "
        package com.example;
        import java.util.List;
        public class Foo {}
        public class Bar {}
    ";
        let tree = java_tree(src);
        assert!(tree.package.is_some());
        assert_eq!(tree.imports.len(), 1);
        assert_eq!(tree.items.len(), 2);
    }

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

    // ── Kotlin tests ──────────────────────────────────────────────────────────────

    #[test]
    fn kotlin_empty_file() {
        let tree = kotlin_tree("");
        assert!(tree.items.is_empty());
        assert!(tree.imports.is_empty());
        assert!(tree.package.is_none());
    }

    #[test]
    fn kotlin_package() {
        let tree = kotlin_tree("package com.example.app");
        let pkg = tree.package.expect("package expected");
        let segs: Vec<&str> = pkg.segments().iter().map(|n| n.as_str()).collect();
        assert_eq!(segs, ["com", "example", "app"]);
    }

    #[test]
    fn kotlin_import() {
        let tree = kotlin_tree("import kotlin.collections.List");
        assert_eq!(tree.imports.len(), 1);
        match &tree.imports[0] {
            ImportItem::Named {
                path, alias: None, ..
            } => {
                let segs: Vec<&str> = path.iter().map(|n| n.as_str()).collect();
                assert_eq!(segs, ["kotlin", "collections", "List"]);
            }
            other => panic!("expected Named import, got {other:?}"),
        }
    }

    #[test]
    fn kotlin_import_with_alias() {
        let tree = kotlin_tree("import java.util.ArrayList as JList");
        match &tree.imports[0] {
            ImportItem::Named {
                path: _,
                alias: Some(a),
                ..
            } => {
                assert_eq!(a.as_str(), "JList");
            }
            other => panic!("expected aliased import, got {other:?}"),
        }
    }

    #[test]
    fn kotlin_star_import() {
        let tree = kotlin_tree("import kotlin.collections.*");
        match &tree.imports[0] {
            ImportItem::Star { path, .. } => {
                let segs: Vec<&str> = path.iter().map(|n| n.as_str()).collect();
                assert_eq!(segs, ["kotlin", "collections"]);
            }
            other => panic!("expected Star import, got {other:?}"),
        }
    }

    #[test]
    fn kotlin_simple_class() {
        let tree = kotlin_tree("class Foo");
        assert_eq!(tree.items.len(), 1);
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(cls.name.as_ref().map(Name::as_str), Some("Foo"));
        assert_eq!(cls.kind, ClassKind::Class);
    }

    #[test]
    fn kotlin_data_class() {
        let tree = kotlin_tree("data class Point(val x: Int, val y: Int)");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert!(cls.modifiers.contains(Modifiers::DATA));
    }

    #[test]
    fn kotlin_object() {
        let tree = kotlin_tree("object MySingleton {}");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(cls.kind, ClassKind::Object);
        assert_eq!(cls.name.as_ref().map(Name::as_str), Some("MySingleton"));
    }

    #[test]
    fn kotlin_top_level_function() {
        let tree = kotlin_tree("fun greet(name: String): String = \"Hello, $name\"");
        assert_eq!(tree.items.len(), 1);
        let Item::Function(f) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(f.name.as_str(), "greet");
        assert_eq!(f.params.len(), 1);
        assert_eq!(f.params[0].name.as_str(), "name");
    }

    #[test]
    fn kotlin_top_level_property() {
        let tree = kotlin_tree("val PI: Double = 3.14");
        assert_eq!(tree.items.len(), 1);
        let Item::Property(p) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(p.name.as_str(), "PI");
        assert!(!p.is_var);
        assert!(p.has_initializer);
    }

    #[test]
    fn kotlin_var_property() {
        let tree = kotlin_tree("var count: Int = 0");
        let Item::Property(p) = &tree.items[0] else {
            panic!()
        };
        assert!(p.is_var);
    }

    #[test]
    fn kotlin_typealias() {
        let tree = kotlin_tree("typealias StringList = List<String>");
        assert_eq!(tree.items.len(), 1);
        let Item::TypeAlias(ta) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(ta.name.as_str(), "StringList");
    }

    #[test]
    fn kotlin_enum_class() {
        let tree = kotlin_tree("enum class Direction { NORTH, SOUTH, EAST, WEST }");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(cls.kind, ClassKind::Enum);
        let constants: Vec<&str> = cls
            .members
            .iter()
            .filter_map(|m| {
                if let MemberItem::EnumConstant(ec) = m {
                    Some(ec.name.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(constants, ["NORTH", "SOUTH", "EAST", "WEST"]);
    }

    #[test]
    fn kotlin_annotation_class() {
        let tree = kotlin_tree("annotation class MyAnno");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(cls.kind, ClassKind::AnnotationDecl);
    }

    /// A helper: the class-literal segments of a function's first annotation's
    /// first argument, as `&str`s.
    fn first_arg_class_literal(tree: &super::ItemTree) -> Option<Vec<String>> {
        let Item::Function(f) = &tree.items[0] else {
            panic!("expected a function item")
        };
        f.annotations[0].arguments[0]
            .class_literal
            .as_deref()
            .map(|segs| segs.iter().map(|n| n.as_str().to_string()).collect())
    }

    #[test]
    fn kotlin_annotation_class_literal_simple() {
        let tree = kotlin_tree("@OptIn(Marker::class) fun f() {}");
        let Item::Function(f) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(f.annotations[0].name.as_str(), "OptIn");
        assert_eq!(
            first_arg_class_literal(&tree),
            Some(vec!["Marker".to_string()])
        );
    }

    #[test]
    fn kotlin_annotation_class_literal_qualified() {
        let tree = kotlin_tree("@OptIn(a.b.Marker::class) fun f() {}");
        assert_eq!(
            first_arg_class_literal(&tree),
            Some(vec!["a".to_string(), "b".to_string(), "Marker".to_string()])
        );
    }

    #[test]
    fn kotlin_annotation_non_class_literal_argument_is_none() {
        let tree = kotlin_tree("@Suppress(\"unused\") fun f() {}");
        assert_eq!(first_arg_class_literal(&tree), None);
    }

    #[test]
    fn kotlin_optin_marker_class_detected() {
        let tree = kotlin_tree("@RequiresOptIn annotation class Unstable");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert!(cls.is_optin_marker());
    }

    #[test]
    fn kotlin_plain_annotation_class_is_not_marker() {
        let tree = kotlin_tree("annotation class Tag");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert!(!cls.is_optin_marker());
    }

    #[test]
    fn kotlin_optin_marker_requires_annotation_kind() {
        // A regular class carrying @RequiresOptIn is not a marker.
        let tree = kotlin_tree("@RequiresOptIn class NotAnAnnotation");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert!(!cls.is_optin_marker());
    }

    #[test]
    fn kotlin_optin_argument_markers_enumerated() {
        let tree = kotlin_tree("@OptIn(A::class, B::class) fun f() {}");
        let Item::Function(f) = &tree.items[0] else {
            panic!()
        };
        let markers: Vec<Vec<String>> = f.annotations[0]
            .class_literal_args()
            .map(|segs| segs.iter().map(|n| n.as_str().to_string()).collect())
            .collect();
        assert_eq!(markers, vec![vec!["A".to_string()], vec!["B".to_string()]]);
    }

    #[test]
    fn kotlin_annotation_named_class_literal_argument() {
        // A named `markerClass = Marker::class` argument still captures the target,
        // and the label is not mistaken for the class literal.
        let tree = kotlin_tree("@OptIn(markerClass = Marker::class) fun f() {}");
        assert_eq!(
            first_arg_class_literal(&tree),
            Some(vec!["Marker".to_string()])
        );
    }

    /// A helper: the enum-constant target of a function's first annotation's
    /// first argument, as a `&str`.
    fn first_arg_enum_constant(tree: &super::ItemTree) -> Option<String> {
        let Item::Function(f) = &tree.items[0] else {
            panic!("expected a function item")
        };
        f.annotations[0].arguments[0]
            .enum_constant
            .as_ref()
            .map(|n| n.as_str().to_string())
    }

    #[test]
    fn kotlin_annotation_enum_constant_bare() {
        let tree = kotlin_tree("@RequiresOptIn(level = ERROR) fun f() {}");
        assert_eq!(first_arg_enum_constant(&tree), Some("ERROR".to_string()));
    }

    #[test]
    fn kotlin_annotation_enum_constant_qualified() {
        let tree = kotlin_tree("@RequiresOptIn(level = RequiresOptIn.Level.ERROR) fun f() {}");
        assert_eq!(first_arg_enum_constant(&tree), Some("ERROR".to_string()));
    }

    #[test]
    fn kotlin_annotation_enum_constant_positional() {
        let tree = kotlin_tree("@RequiresOptIn(RequiresOptIn.Level.WARNING) fun f() {}");
        assert_eq!(first_arg_enum_constant(&tree), Some("WARNING".to_string()));
    }

    #[test]
    fn kotlin_annotation_enum_constant_is_none_for_class_literal() {
        let tree = kotlin_tree("@OptIn(Marker::class) fun f() {}");
        assert_eq!(first_arg_enum_constant(&tree), None);
    }

    #[test]
    fn kotlin_annotation_enum_constant_is_none_for_string_literal() {
        let tree = kotlin_tree("@Suppress(\"unused\") fun f() {}");
        assert_eq!(first_arg_enum_constant(&tree), None);
    }

    #[test]
    fn kotlin_annotation_enum_constant_is_none_for_call() {
        let tree = kotlin_tree("@RequiresOptIn(level = someFunc()) fun f() {}");
        assert_eq!(first_arg_enum_constant(&tree), None);
    }

    #[test]
    fn kotlin_sealed_class() {
        let tree = kotlin_tree("sealed class Result");
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert!(cls.modifiers.contains(Modifiers::SEALED));
    }

    #[test]
    fn kotlin_extension_function() {
        let tree = kotlin_tree("fun String.greet(): String = \"Hello, $this\"");
        let Item::Function(f) = &tree.items[0] else {
            panic!()
        };
        assert_eq!(f.name.as_str(), "greet");
        assert!(
            f.receiver_type.is_some(),
            "extension function should have receiver type"
        );
    }

    /// The first property member's `requires_backing_field_init`, for a
    /// single-property class body.
    fn first_property_requires_init(src: &str) -> bool {
        let tree = kotlin_tree(src);
        let Item::Class(cls) = &tree.items[0] else {
            panic!("expected a class item")
        };
        let prop = cls
            .members
            .iter()
            .find_map(|m| match m {
                MemberItem::Property(p) => Some(p),
                _ => None,
            })
            .expect("a property member");
        prop.requires_backing_field_init()
    }

    #[test]
    fn kotlin_uninitialized_property_requires_init() {
        assert!(first_property_requires_init("class C { val x: Int }"));
        assert!(first_property_requires_init("class C { var x: Int }"));
    }

    #[test]
    fn kotlin_initialized_or_exempt_property_does_not_require_init() {
        // Initializer, delegate, lateinit, abstract, custom getter, and extension
        // properties each supply their value another way (or have no backing
        // field), so none requires constructor/init assignment.
        assert!(!first_property_requires_init("class C { val x: Int = 0 }"));
        assert!(!first_property_requires_init(
            "class C { val x: Int by lazy { 0 } }"
        ));
        assert!(!first_property_requires_init(
            "class C { lateinit var x: String }"
        ));
        assert!(!first_property_requires_init(
            "abstract class C { abstract val x: Int }"
        ));
        assert!(!first_property_requires_init(
            "class C { val x: Int get() = 0 }"
        ));
        assert!(!first_property_requires_init(
            "class C { val Int.x: Int get() = 0 }"
        ));
    }

    #[test]
    fn kotlin_property_keeps_its_explicit_backing_field() {
        let field = |src: &str| {
            let tree = kotlin_tree(src);
            let Item::Property(p) = &tree.items[0] else {
                panic!("expected a property")
            };
            p.explicit_field.clone()
        };
        let typed = field("val x: List<Int>\n    field: MutableList<Int> = mutableListOf()")
            .expect("an explicit field");
        assert!(
            matches!(&typed.type_ref, Some(TypeRef::Named { name, .. }) if name.as_str() == "MutableList")
        );
        assert!(typed.has_initializer);
        let inferred =
            field("val x: List<Int>\n    field = mutableListOf()").expect("an explicit field");
        assert_eq!(inferred.type_ref, None);
        assert!(inferred.has_initializer);
        assert_eq!(field("val x: Int = 0\n    get() = field"), None);
        // The field's initializer gives the property its value.
        assert!(!first_property_requires_init(
            "class C { val x: List<Int>\n field = mutableListOf() }"
        ));
    }

    #[test]
    fn kotlin_class_with_members() {
        let tree = kotlin_tree(
            "class Foo {
            val x: Int = 0
            fun bar(): Unit {}
        }",
        );
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        assert!(
            cls.members
                .iter()
                .any(|m| matches!(m, MemberItem::Property(_)))
        );
        assert!(
            cls.members
                .iter()
                .any(|m| matches!(m, MemberItem::Method(_)))
        );
    }

    #[test]
    fn kotlin_companion_object_in_class() {
        let tree = kotlin_tree(
            "class Foo {
            companion object {
                val INSTANCE: Foo = Foo()
            }
        }",
        );
        let Item::Class(cls) = &tree.items[0] else {
            panic!()
        };
        let companions: Vec<_> = cls
            .members
            .iter()
            .filter_map(|m| {
                if let MemberItem::Nested(c) = m {
                    Some(c)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(companions.len(), 1);
        assert_eq!(companions[0].kind, ClassKind::CompanionObject);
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

    #[test]
    fn kotlin_file_annotation() {
        let tree = kotlin_tree("@file:JvmName(\"Foo\")\npackage com.example");
        assert!(
            !tree.file_annotations.is_empty(),
            "file annotations should be extracted"
        );
        assert_eq!(tree.file_annotations[0].name.as_str(), "JvmName");
    }

    #[test]
    fn kotlin_ast_ids_are_preorder() {
        let src = "
        class Outer {
            class Inner {}
        }
        class Last {}
    ";
        let tree = kotlin_tree(src);
        let Item::Class(outer) = &tree.items[0] else {
            panic!()
        };
        let Item::Class(last) = &tree.items[1] else {
            panic!()
        };
        // Outer gets a lower ID than Last
        assert!(outer.ast_id.0 < last.ast_id.0);
    }

    // ── Diet vs full parity ───────────────────────────────────────────────────────

    /// Parses `src` in both modes and returns the two roots and the two item trees.
    fn diet_and_full(
        src: &str,
        language: Language,
    ) -> (
        vlie_parser::SyntaxNode,
        vlie_parser::SyntaxNode,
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
    fn node_texts(root: &vlie_parser::SyntaxNode, kind: vlie_common::SyntaxKind) -> Vec<String> {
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
        let args = node_texts(&diet, vlie_common::SyntaxKind::ANNOTATION);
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
            node_texts(&diet, vlie_common::SyntaxKind::MODULE_DIRECTIVE).len(),
            6,
            "every directive stays in the diet tree"
        );
        assert!(!node_texts(&diet, vlie_common::SyntaxKind::ANNOTATION).is_empty());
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
        use vlie_common::SyntaxKind;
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
            node_texts(&diet, vlie_common::SyntaxKind::BLOCK_STUB),
            [" { return A; }"]
        );
        // The initializers are parsed expression nodes in both modes, not stubs.
        for init in ["1 << 3", "\"a\" + \"b\""] {
            let nodes = |root: &vlie_parser::SyntaxNode| {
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
        let property = |root: &vlie_parser::SyntaxNode, name: &str| {
            root.descendants()
                .filter(|n| n.kind() == vlie_common::SyntaxKind::KT_PROPERTY_DECL)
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
                    .any(|n| n.kind() == vlie_common::SyntaxKind::EXPRESSION_BODY_STUB),
                "const initializer must not be stubbed: {name}"
            );
            assert_eq!(text, property(&full, name).text().to_string());
        }
        // A non-const initializer is stubbed in diet mode only.
        let inferred = property(&diet, "inferred");
        assert!(
            inferred
                .children()
                .any(|n| n.kind() == vlie_common::SyntaxKind::EXPRESSION_BODY_STUB)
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
            node_texts(&diet, vlie_common::SyntaxKind::KT_ANNOTATION)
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
        let function = |root: &vlie_parser::SyntaxNode| {
            root.descendants()
                .find(|n| n.kind() == vlie_common::SyntaxKind::KT_FUN_DECL)
                .map(|n| format!("{n:#?}"))
                .expect("inline function")
        };
        assert_eq!(function(&diet), function(&full));
    }
}
