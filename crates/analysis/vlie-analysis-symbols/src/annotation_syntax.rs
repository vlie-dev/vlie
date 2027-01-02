// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure CST and declaration helpers for Java annotations shared across
//! suppression, JPMS export-leak checking, and Java semantic checks.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_item_tree::{Name, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};
use vlie_syntax_kind::SyntaxKind;

/// The `IDENT` text of a `NAME_REF` node.
pub fn nameref_ident(nr: &SyntaxNode) -> Option<SmolStr> {
    nr.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// One `name = value` pair of an annotation, or its lone value.
pub struct ElementValue {
    /// The element's name: the one written, or `value` for a lone value.
    pub name: SmolStr,
    /// The written name, when the pair names one.
    pub name_node: Option<SyntaxNode>,
    /// The array initializer the value is written as, from its `{` to its
    /// `}`, when it is written in braces.
    pub braces: Option<rowan::TextRange>,
    /// The value: one node, or each element of a braced initializer.
    pub values: Vec<SyntaxNode>,
}

/// The element-value pairs `annotation` writes, in source order.
pub fn element_values(annotation: &SyntaxNode) -> Vec<ElementValue> {
    annotation
        .children()
        .filter(|c| c.kind() == SyntaxKind::ANNOTATION_ELEM)
        .map(|elem| {
            let named = elem
                .children_with_tokens()
                .any(|e| e.kind() == SyntaxKind::EQ);
            let name_node = named
                .then(|| elem.children().find(|c| c.kind() == SyntaxKind::NAME_REF))
                .flatten();
            let name = name_node
                .as_ref()
                .and_then(nameref_ident)
                .unwrap_or_else(|| SmolStr::new_inline("value"));
            let braces = elem
                .children_with_tokens()
                .find(|e| e.kind() == SyntaxKind::L_BRACE)
                .map(|open| {
                    rowan::TextRange::new(open.text_range().start(), elem.text_range().end())
                });
            let values = elem
                .children()
                .filter(|c| Some(c) != name_node.as_ref())
                .collect();
            ElementValue {
                name,
                name_node,
                braces,
                values,
            }
        })
        .collect()
}

/// The segments of an annotation use's type name.
pub fn annotation_type_segments(node: &SyntaxNode) -> Vec<SmolStr> {
    let mut segments = Vec::new();
    let on_unnamed_pattern = node
        .parent()
        .filter(|list| list.kind() == SyntaxKind::MODIFIER_LIST)
        .and_then(|list| list.parent())
        .is_some_and(|owner| owner.kind() == SyntaxKind::UNNAMED_PATTERN);
    if on_unnamed_pattern {
        return segments;
    }
    for child in node.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::L_PAREN => break,
            rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                if let Some(ident) = n
                    .descendants_with_tokens()
                    .filter_map(|c| c.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                {
                    segments.push(SmolStr::new(ident.text()));
                }
            }
            _ => {}
        }
    }
    segments
}

/// The simple name of an annotation use `@a.b.Foo` → `Foo`.
pub fn annotation_type_name(node: &SyntaxNode) -> Option<SmolStr> {
    annotation_type_segments(node).pop()
}

/// The annotation's whole type reference, qualifier included — `@Outer.Marker`
/// → qualifier `[Outer]`, name `Marker`.
pub fn annotation_type_ref(node: &SyntaxNode) -> Option<TypeRef> {
    let mut segments = annotation_type_segments(node);
    let name = segments.pop()?;
    Some(TypeRef::named(
        segments
            .iter()
            .map(|s| Name::new(s.as_str()))
            .collect::<Vec<_>>(),
        Name::new(name.as_str()),
    ))
}

/// Whether an annotation names `java.lang.annotation.<simple>` in the
/// source file where it is written. When the platform cannot be read, keep
/// recognizing an unresolved platform spelling, but never a resolved
/// annotation of another type or a differently qualified spelling.
pub fn is_platform_meta_annotation(
    db: &dyn Db,
    file: FileId,
    annotation: &SyntaxNode,
    simple: &str,
) -> bool {
    let Some(reference) = annotation_type_ref(annotation) else {
        return false;
    };
    let TypeRef::Named {
        qualifier, name, ..
    } = &reference
    else {
        return false;
    };
    if name.as_str() != simple {
        return false;
    }
    let Some(source) = db.lookup_file(file) else {
        return false;
    };
    let imports = vlie_name_resolution::file_import_map(db, source);
    let path = crate::scope_helpers::enclosing_class_path(db, file, annotation);
    if let Some(tid) =
        vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(db, &imports, &reference, &path)
    {
        return tid.fqn(db).is_named("java.lang.annotation", &[simple]);
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file);
    if vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang.annotation", simple)
        .is_some()
    {
        return false;
    }
    qualifier.is_empty()
        || qualifier
            .iter()
            .map(Name::as_str)
            .eq(["java", "lang", "annotation"])
}

/// The platform meta-annotation named `simple` on a source annotation
/// declaration, resolved in the file that declares the interface.
pub fn source_meta_annotation(
    db: &dyn Db,
    owner: TypeId<'_>,
    annotation_decl: &SyntaxNode,
    simple: &str,
) -> Option<SyntaxNode> {
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    annotation_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)?
        .children()
        .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
        .find(|a| is_platform_meta_annotation(db, file, a, simple))
}

const ELEMENT_TYPES: &[&str] = &[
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

/// The `ElementType` constants listed by an `@interface`'s `@Target`
/// meta-annotation. `None` when it is absent or unreadable; an explicit
/// empty list is `Some` of an empty set (JLS 9.6.4.1).
pub fn target_element_types(
    db: &dyn Db,
    owner: TypeId<'_>,
    annotation_decl: &SyntaxNode,
) -> Option<FxHashSet<String>> {
    let target = source_meta_annotation(db, owner, annotation_decl, "Target")?;
    let set: FxHashSet<String> = target
        .descendants_with_tokens()
        .filter_map(|c| c.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .filter(|t| ELEMENT_TYPES.contains(&t.text()))
        .map(|t| t.text().to_string())
        .collect();
    let explicit_empty = element_values(&target)
        .iter()
        .any(|pair| pair.name == "value" && pair.braces.is_some() && pair.values.is_empty());
    (!set.is_empty() || explicit_empty).then_some(set)
}

/// The `@interface` declaration of the source annotation interface `tid`,
/// or `None` for one a class file declares.
pub fn annotation_decl_node(db: &dyn Db, tid: TypeId<'_>) -> Option<SyntaxNode> {
    let DeclOrigin::Source(file_id) = tid.origin(db) else {
        return None;
    };
    let sf = db.lookup_file(file_id)?;
    let root = vlie_parse_queries::queries::full_cst(db, sf).cst();
    let want = tid.fqn(db).class_path;
    root.descendants()
        .filter(|n| n.kind() == SyntaxKind::ANNOTATION_DECL)
        .find(|n| {
            crate::scope_helpers::enclosing_class_path(db, file_id, n)
                .iter()
                .map(|s| s.as_str())
                .eq(want.iter().map(|n| n.as_str()))
        })
}

/// Whether the annotation interface `tid` may annotate a declaration of
/// `ElementType` `element`, by its `@Target` as its `@interface` or its
/// class file states it; no `@Target` admits every declaration context
/// (JLS 9.6.4.1). `None` when its declaration can't be read.
pub fn annotation_applies_to(db: &dyn Db, tid: TypeId<'_>, element: &str) -> Option<bool> {
    let targets: Option<FxHashSet<String>> = match tid.origin(db) {
        DeclOrigin::Source(_) => target_element_types(db, tid, &annotation_decl_node(db, tid)?),
        _ => vlie_declaration_index::type_decl(db, tid)
            .class_file_targets(db)
            .map(|targets| targets.iter().map(|t| t.to_string()).collect()),
    };
    Some(targets.is_none_or(|targets| targets.contains(element)))
}
