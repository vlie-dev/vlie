// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helpers the Java and the Kotlin semantic checks both use. Each reads the
//! resolved model or a syntax shape both languages' trees share, so neither
//! language's module owns it.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::{ClassItem, DeclKind, Name, TypeRef};
use vlie_parser::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId};

use super::SemanticContext;

/// Node-count backstop for the supertype walk — far beyond any real hierarchy.
pub(super) const MAX_SUPERTYPE_NODES: usize = 4096;

/// The identifier text under a node (first `IDENT` token, skipping trivia).
///
/// A `NAME` or `NAME_REF` node owns its leading whitespace and comments, so
/// its text is never its identifier: `<X, /** c */ Y>` gives the second
/// parameter's `NAME` the text `/** c */ Y`. Every check reads a simple name
/// through this function, and a `NAME_EXPR` through its `NAME_REF`.
pub(super) fn ident_text(node: &SyntaxNode) -> Option<String> {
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

pub(super) use vlie_parser::positioning::{significant_text, source_text};

/// A bare `Applied` type (no arguments) for `tid`, for subtype comparisons.
pub(super) fn applied<'db>(db: &'db dyn vlie_salsa::Db, tid: TypeId<'db>) -> vlie_types::Type<'db> {
    vlie_types::Type::new(
        db,
        vlie_types::TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        vlie_types::Nullability::NotNull,
    )
}

/// The last `IDENT` token in `node`'s subtree — the simple name of a
/// (possibly qualified) `CLASS_TYPE` reference (`a.b.C` → `C`).
pub(super) fn last_ident(node: &SyntaxNode) -> Option<SmolStr> {
    node.descendants_with_tokens()
        .filter_map(|c| c.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .last()
        .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
}

/// A [`TypeRef`] naming the class `node` declares, qualified by its enclosing
/// class chain (`Outer.Inner`).
///
/// JLS §6.5.5.1 resolves a simple type name against enclosing class scopes
/// before the package, so identifying a *nested* class by its bare name and
/// resolving that through the file's import map can land on an unrelated
/// same-named type: jackson-databind's test tree declares 24 nested `Animal`
/// classes, 11 of them in one package, and `ExistingPropertyTest.Dog` resolved
/// to a bare `Dog` in the package whose supertypes declare nothing the class
/// actually overrides.
pub(crate) fn qualified_class_ref(node: &SyntaxNode) -> Option<TypeRef> {
    let own = declared_name(node)?;
    let mut qualifier: Vec<vlie_def::Name> = node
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
        .filter_map(|a| declared_name(&a))
        .map(|n| vlie_def::Name::new(n.as_str()))
        .collect();
    qualifier.reverse(); // ancestors() is innermost-first; a qualifier is outermost-first
    Some(TypeRef::named(qualifier, vlie_def::Name::new(own.as_str())))
}

/// Whether the Kotlin declaration `node` is declared in a body, so it is
/// visible there alone.
pub(crate) fn is_kotlin_local(node: &SyntaxNode) -> bool {
    node.ancestors().skip(1).any(|around| {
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
/// class around it. A local class has no class path, so its name is resolved
/// where it is written.
pub(crate) fn declared_class<'db>(
    cx: &SemanticContext<'db>,
    node: &SyntaxNode,
) -> Option<TypeId<'db>> {
    let self_ref = qualified_class_ref(node)?;
    match &self_ref {
        TypeRef::Named {
            qualifier, name, ..
        } if !is_kotlin_local(node) => {
            let path: Vec<SmolStr> = qualifier
                .iter()
                .chain([name])
                .map(|segment| SmolStr::new(segment.as_str()))
                .collect();
            Some(vlie_resolve::class_on_path(
                cx.db(),
                &cx.import_map(),
                &path,
            ))
        }
        _ => cx.resolve_type_ref_at(node, &self_ref),
    }
}

/// The name the class `node` declares is known by.
fn declared_name(node: &SyntaxNode) -> Option<SmolStr> {
    node.children()
        .find(|c| matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::KT_NAME))
        .and_then(|n| last_ident(&n))
        // Only a companion object can be a class without a name.
        .or_else(|| {
            (node.kind() == SyntaxKind::KT_OBJECT_DECL).then(|| SmolStr::new_static("Companion"))
        })
}

/// A bare `TypeRef::Named` from a simple class name, for resolution.
pub(super) fn named_ref(name: &str) -> TypeRef {
    TypeRef::named([], Name::new(name))
}

/// Whether `tid` resolves to a declaration of interface kind (a plain interface
/// or a Kotlin `fun interface`).
pub(super) fn is_interface(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> bool {
    matches!(
        cx.type_decl(tid).kind(cx.db()),
        DeclKind::Interface | DeclKind::FunInterface | DeclKind::AnnotationDecl
    )
}

/// The source-declared [`ClassItem`] for `tid`, if it is a class defined in this
/// workspace's sources.
pub(crate) fn class_item_of(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> Option<ClassItem> {
    let DeclOrigin::Source(file_id) = cx.type_decl(tid).origin() else {
        return None;
    };
    let sf = cx.db().lookup_file(file_id)?;
    let tree = vlie_def::declarations_in(cx.db(), cx.view(), sf);
    // `class_path` is the *full* nesting (`["ConcurrentBag",
    // "IConcurrentBagEntry"]` for a nested type) — only the first segment
    // names a top-level `Item::Class`; each later segment must navigate one
    // level of nesting via `locate_class_path`, not be discarded.
    let loc = vlie_def::locate_class_path(tree, &tid.fqn(cx.db()).class_path)?;
    vlie_def::navigate_class_item(tree, &loc).cloned()
}

/// Where the source declaration of `tid` stands, as its file's path and its
/// ordinal in the file, which grows with its position; `None` for a type with
/// no source declaration.
pub(super) fn declaration_place(
    cx: &SemanticContext<'_>,
    tid: TypeId<'_>,
) -> Option<(String, u32)> {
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
pub(crate) fn resolve_in_owner<'db>(
    cx: &SemanticContext<'db>,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    match owner.origin(cx.db()) {
        vlie_salsa::DeclOrigin::Source(_) => {
            vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), owner, type_ref)
        }
        _ => vlie_resolve::resolve_type_ref_to_id(cx.db(), &cx.import_map(), type_ref),
    }
}

/// An erasure key for `type_ref` used to match override signatures — resolved
/// nominal identity for named types, the primitive for primitives, a wrapped
/// key for arrays. `None` when the type does not resolve (so the caller treats
/// the signatures as non-matching, conservatively). `owner` is the type whose
/// declaration `type_ref` was written in, which [`resolve_in_owner`] reads it
/// in.
pub(super) fn erasure_key(
    cx: &SemanticContext<'_>,
    type_ref: &TypeRef,
    owner: TypeId<'_>,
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

/// Whether two parameter lists have the same erased signature. `a_owner` and
/// `b_owner` are the types that declared `a` and `b` — see [`erasure_key`].
pub(super) fn params_match(
    cx: &SemanticContext<'_>,
    a: &[vlie_def::ParamItem],
    a_owner: TypeId<'_>,
    b: &[vlie_def::ParamItem],
    b_owner: TypeId<'_>,
) -> bool {
    a.len() == b.len()
        && a.iter().zip(b.iter()).all(|(pa, pb)| {
            match (
                erasure_key(cx, &pa.type_ref, a_owner),
                erasure_key(cx, &pb.type_ref, b_owner),
            ) {
                (Some(ka), Some(kb)) => ka == kb,
                _ => false,
            }
        })
}
