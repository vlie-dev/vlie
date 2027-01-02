// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helpers the Java and the Kotlin semantic checks both use. Each reads the
//! resolved model or a syntax shape both languages' trees share, so neither
//! language's module owns it.

use smol_str::SmolStr;
use vlie_declaration_types::DeclKind;
use vlie_item_tree::{ClassItem, Name, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_syntax_kind::SyntaxKind;

use super::SemanticContext;

/// Node-count backstop for the supertype walk — far beyond any real hierarchy.
pub const MAX_SUPERTYPE_NODES: usize = 4096;

/// The identifier text under a node (first `IDENT` token, skipping trivia).
///
/// A `NAME` or `NAME_REF` node owns its leading whitespace and comments, so
/// its text is never its identifier: `<X, /** c */ Y>` gives the second
/// parameter's `NAME` the text `/** c */ Y`. Every check reads a simple name
/// through this function, and a `NAME_EXPR` through its `NAME_REF`.
pub fn ident_text(node: &SyntaxNode) -> Option<String> {
    let node = if node.kind() == SyntaxKind::NAME_EXPR {
        node.children().find(|c| c.kind() == SyntaxKind::NAME_REF)?
    } else {
        node.clone()
    };
    node.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| t.text().to_string())
}

pub use vlie_parse_queries::positioning::{significant_text, source_text};

/// The last `IDENT` token in `node`'s subtree — the simple name of a
/// (possibly qualified) `CLASS_TYPE` reference (`a.b.C` → `C`).
pub fn last_ident(node: &SyntaxNode) -> Option<SmolStr> {
    node.descendants_with_tokens()
        .filter_map(|c| c.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .last()
        .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())))
}

/// A Kotlin class's written name qualified by its enclosing class chain
/// (`Outer.Inner`), including unnamed companion objects.
fn qualified_class_ref(node: &SyntaxNode) -> Option<TypeRef> {
    let own = vlie_analysis_symbols::navigation::type_name(node)?;
    let mut qualifier: Vec<vlie_item_tree::Name> = node
        .ancestors()
        .skip(1) // `ancestors()` yields `node` itself first
        .filter(|a| {
            matches!(
                a.kind(),
                SyntaxKind::CLASS_DECL
                    | SyntaxKind::INTERFACE_DECL
                    | SyntaxKind::ENUM_DECL
                    | SyntaxKind::RECORD_DECL
                    | SyntaxKind::ANNOTATION_DECL
                    | SyntaxKind::KT_CLASS_DECL
                    | SyntaxKind::KT_OBJECT_DECL
            )
        })
        .filter_map(|a| vlie_analysis_symbols::navigation::type_name(&a))
        .map(|n| vlie_item_tree::Name::new(n.as_str()))
        .collect();
    qualifier.reverse(); // ancestors() is innermost-first; a qualifier is outermost-first
    Some(TypeRef::named(
        qualifier,
        vlie_item_tree::Name::new(own.as_str()),
    ))
}

/// Whether `node` is a Kotlin anonymous object or a declaration local to
/// a body, whose class scope has no nominal declaration path.
pub fn is_kotlin_local(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::KT_OBJECT_LITERAL
        || node.ancestors().skip(1).any(|around| {
            matches!(
                around.kind(),
                SyntaxKind::KT_FUN_DECL
                    | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
                    | SyntaxKind::KT_LAMBDA_EXPR
                    | SyntaxKind::KT_OBJECT_LITERAL
                    | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
                    | SyntaxKind::KT_GETTER
                    | SyntaxKind::KT_SETTER
                    | SyntaxKind::KT_INIT_BLOCK
            )
        })
}

/// The class `node` declares, identified by its file and class path: a lookup
/// of its name can find a namesake, such as a member class named like the
/// class around it. Java body-local classes use the declaration identity
/// recorded by HIR; Kotlin local classes resolve in their lexical scope.
pub fn declared_class<'db>(cx: &SemanticContext<'db>, node: &SyntaxNode) -> Option<TypeId<'db>> {
    if !cx.language().is_kotlin() {
        if !(super::is_java_type_decl(node.kind()) || node.kind() == SyntaxKind::ANNOTATION_DECL) {
            return None;
        }
        // A Java declaration's own identity is independent of name lookup
        // in its body (JLS 6.4.1, 8.5). In particular, an inherited member
        // type may have the declaration's simple name.
        vlie_analysis_symbols::navigation::type_name(node)?;
        return if is_member_or_top_level(node) {
            cx.class_at(&cx.import_map(), node)
        } else {
            cx.body_sites()
                .classes
                .get(&(node.text_range(), node.kind()))
                .copied()
        };
    }
    if !matches!(
        node.kind(),
        SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
    ) {
        return None;
    }
    if is_kotlin_local(node) {
        return cx
            .body_sites()
            .classes
            .get(&(node.text_range(), node.kind()))
            .copied();
    }
    let self_ref = qualified_class_ref(node)?;
    match &self_ref {
        TypeRef::Named {
            qualifier, name, ..
        } => {
            let path: Vec<SmolStr> = qualifier
                .iter()
                .chain([name])
                .map(|segment| SmolStr::new(segment.as_str()))
                .collect();
            Some(vlie_name_resolution::class_on_path(
                cx.db(),
                &cx.import_map(),
                &path,
            ))
        }
        _ => cx.resolve_type_ref_at(node, &self_ref),
    }
}

/// Whether a type declaration is a top-level class or a member of one
/// through named classes alone, so its package and the names of its
/// enclosing classes are its binary name.
fn is_member_or_top_level(node: &SyntaxNode) -> bool {
    node.ancestors().skip(1).all(|a| {
        matches!(
            a.kind(),
            SyntaxKind::CLASS_BODY
                | SyntaxKind::ENUM_BODY
                | SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
                | SyntaxKind::SOURCE_FILE
        )
    })
}

/// A bare `TypeRef::Named` from a simple class name, for resolution.
pub fn named_ref(name: &str) -> TypeRef {
    TypeRef::named([], Name::new(name))
}

/// Whether `tid` resolves to a declaration of interface kind (a plain interface
/// or a Kotlin `fun interface`).
pub fn is_interface(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> bool {
    matches!(
        cx.type_decl(tid).kind(cx.db()),
        DeclKind::Interface | DeclKind::FunInterface | DeclKind::AnnotationDecl
    )
}

/// The source-declared [`ClassItem`] for `tid`, if it is a class defined in this
/// workspace's sources.
pub fn class_item_of<'db>(cx: &SemanticContext<'db>, tid: TypeId<'_>) -> Option<&'db ClassItem> {
    let DeclOrigin::Source(file_id) = cx.type_decl(tid).origin() else {
        return None;
    };
    let sf = cx.db().lookup_file(file_id)?;
    let tree = vlie_declaration_index::declarations_in(cx.db(), cx.view(), sf);
    // `class_path` is the *full* nesting (`["ConcurrentBag",
    // "IConcurrentBagEntry"]` for a nested type) — only the first segment
    // names a top-level `Item::Class`; each later segment must navigate one
    // level of nesting via `locate_class_path`, not be discarded.
    let loc = vlie_declaration_index::locate_class_path(tree, &tid.fqn(cx.db()).class_path)?;
    vlie_declaration_index::navigate_class_item(tree, &loc)
}

/// The classes of its compilation unit that the source type `tid` permits
/// where no `permits` clause is read (JLS 8.1.6), none for a type that
/// isn't declared in source.
pub fn implied_permits_of(
    cx: &SemanticContext<'_>,
    tid: TypeId<'_>,
) -> Box<[vlie_item_tree::TypeRef]> {
    let DeclOrigin::Source(file_id) = cx.type_decl(tid).origin() else {
        return Box::default();
    };
    cx.db()
        .lookup_file(file_id)
        .map(|sf| {
            let tree = vlie_declaration_index::declarations_in(cx.db(), cx.view(), sf);
            vlie_item_tree::implied_permits(tree, &tid.fqn(cx.db()).class_path)
        })
        .unwrap_or_default()
}

/// Where the source declaration of `tid` stands, as its file's path and its
/// ordinal in the file, which grows with its position; `None` for a type with
/// no source declaration.
pub fn declaration_place(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> Option<(String, u32)> {
    let DeclOrigin::Source(file_id) = cx.type_decl(tid).origin() else {
        return None;
    };
    let path = cx.db().lookup_file(file_id)?.path(cx.db()).to_string();
    Some((path, class_item_of(cx, tid)?.ast_id.0))
}

/// `type_ref` as the type `owner` declares it in. A source type resolves it
/// through its own file's imports and member types, so a supertype from
/// another file reads its signatures as that file wrote them; a class file
/// stores its types qualified, so any file's imports resolve them alike.
pub fn resolve_in_owner<'db>(
    cx: &SemanticContext<'db>,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    match owner.origin(cx.db()) {
        vlie_salsa::DeclOrigin::Source(_) => {
            vlie_name_resolution::resolve_type_ref_in_class_in(cx.db(), cx.view(), owner, type_ref)
        }
        _ => vlie_name_resolution::resolve_type_ref_to_id(cx.db(), &cx.import_map(), type_ref),
    }
}

/// An erasure key for `type_ref` used to match override signatures — resolved
/// nominal identity for named types, the primitive for primitives, a wrapped
/// key for arrays. `None` when the type does not resolve (so the caller treats
/// the signatures as non-matching, conservatively). `owner` is the type whose
/// declaration `type_ref` was written in, which [`resolve_in_owner`] reads it
/// in.
pub fn erasure_key<'db>(
    cx: &SemanticContext<'db>,
    type_ref: &TypeRef,
    owner: TypeId<'db>,
) -> Option<String> {
    match type_ref.unannotated() {
        TypeRef::Named { .. } => {
            resolve_in_owner(cx, owner, type_ref).map(|t| format!("n:{:?}", t.fqn(cx.db())))
        }
        TypeRef::Primitive(p) => Some(format!("p:{p:?}")),
        TypeRef::Array { element, .. } => Some(format!("[{}]", erasure_key(cx, element, owner)?)),
        _ => None,
    }
}
