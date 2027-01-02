// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helpers the Java and the Kotlin semantic checks both use. Each reads the
//! resolved model or a syntax shape both languages' trees share, so neither
//! language's module owns it.

use smol_str::SmolStr;
use vlie_declaration_types::DeclKind;
use vlie_item_tree::{ClassItem, FunctionItem, Name, TypeRef};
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
            Some(vlie_name_resolution::class_on_path(
                cx.db(),
                &cx.import_map(),
                &path,
            ))
        }
        _ => cx.resolve_type_ref_at(node, &self_ref),
    }
}

/// The resolved Java class declaration, including a local type whose
/// lexical declaration has a HIR class identity but no item-tree entry.
pub fn resolve_class_including_local<'db>(
    cx: &SemanticContext<'db>,
    node: &SyntaxNode,
    written: &TypeRef,
) -> Option<TypeId<'db>> {
    if let Some(tid) = cx.resolve_type_ref_at(node, written) {
        return Some(tid);
    }
    let TypeRef::Named {
        qualifier, name, ..
    } = written.unannotated()
    else {
        return None;
    };
    let head = qualifier.first().unwrap_or(name).as_str();
    if cx.names_type_variable(node, head) || super::is_header_type_parameter(node, head) {
        return None;
    }
    let declaration = cx.lexical_type_declaration(node, &named_ref(head))?;
    let owner = declared_class(cx, &declaration)?;
    if qualifier.is_empty() {
        return Some(owner);
    }
    qualifier[1..]
        .iter()
        .chain(std::iter::once(name))
        .try_fold(owner, |outer, segment| {
            vlie_inference_bodies::nested_type_in(cx.db(), cx.view(), outer, segment.as_str())
        })
}

/// Whether a type declaration is a top-level class or a member of one
/// through named classes alone, so its package and the names of its
/// enclosing classes are its binary name.
pub(crate) fn is_member_or_top_level(node: &SyntaxNode) -> bool {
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

/// The Java class whose body contains a written type, including a local or
/// anonymous class. A type in a declaration header is in the surrounding
/// body's scope.
pub fn enclosing_java_class<'db>(
    cx: &SemanticContext<'db>,
    node: &SyntaxNode,
) -> Option<TypeId<'db>> {
    let body = node
        .ancestors()
        .skip(1)
        .find(|node| matches!(node.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))?;
    let owner = body.parent()?;
    if matches!(
        owner.kind(),
        SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT
    ) {
        let position = super::anonymous_class_position(&owner)?;
        return super::anonymous_class_at(cx, position).map(|class| class.class);
    }
    declared_class(cx, &owner)
}

/// Attribute a written Java class type in its lexical scope, including a
/// body-local qualifier and the resolved type of its enclosing instance.
/// The result must agree with the syntax-based declaration identity when
/// that identity is available.
pub fn resolved_java_class_type<'db>(
    cx: &SemanticContext<'db>,
    node: &SyntaxNode,
    reference: &TypeRef,
) -> Option<(TypeId<'db>, vlie_type_model::Type<'db>)> {
    let TypeRef::Named {
        qualifier, name, ..
    } = reference.unannotated()
    else {
        return None;
    };
    let head = qualifier.first().unwrap_or(name).as_str();
    let resolved = resolve_class_including_local(cx, node, reference);
    if cx.names_type_variable(node, head) || super::is_header_type_parameter(node, head) {
        return None;
    }
    let local_type = |name: &str| {
        let decl = cx.lexical_type_declaration(node, &named_ref(name))?;
        declared_class(cx, &decl)
    };
    if resolved.is_none() && local_type(head).is_none() {
        return None;
    }
    let db = cx.db();
    let ty = vlie_inference_bodies::resolve_java_type_in_scope(
        db,
        &cx.import_map(),
        reference,
        enclosing_java_class(cx, node),
        &local_type,
    );
    let vlie_type_model::TypeKind::Applied { base, .. } = ty.kind(db) else {
        return None;
    };
    resolved
        .is_none_or(|expected| expected == *base)
        .then_some((*base, ty))
}

/// A bare `TypeRef::Named` from a simple class name, for resolution.
pub fn named_ref(name: &str) -> TypeRef {
    TypeRef::named([], Name::new(name))
}

/// Whether `tid` resolves to a declaration of interface kind (a plain interface
/// or a Kotlin `fun interface`), checking body-local declaration kind first.
pub fn is_interface(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> bool {
    if let Some(item) = vlie_hir_queries::local_class_item(cx.db(), tid) {
        return matches!(
            item.kind,
            vlie_item_tree::ClassKind::Interface | vlie_item_tree::ClassKind::AnnotationDecl
        );
    }
    matches!(
        cx.type_decl(tid).kind(cx.db()),
        DeclKind::Interface | DeclKind::FunInterface | DeclKind::AnnotationDecl
    )
}

/// The class declared by a named Java declaration, anonymous creation, enum
/// constant with a body, or a direct member type nested inside an anonymous,
/// enum-constant, or local class body.
pub fn java_declared_or_anonymous_class<'db>(
    cx: &SemanticContext<'db>,
    declaration: &SyntaxNode,
) -> Option<TypeId<'db>> {
    if matches!(
        declaration.kind(),
        SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT
    ) {
        if !declaration
            .children()
            .any(|child| child.kind() == SyntaxKind::CLASS_BODY)
        {
            return None;
        }
        let at = super::anonymous_class_position(declaration)?;
        return super::anonymous_class_at(cx, at).map(|class| class.class);
    }
    if let Some(tid) = declared_class(cx, declaration) {
        return Some(tid);
    }
    // Restrict any member-chain fallback strictly to direct member
    // declarations (`CLASS_BODY` / `ENUM_BODY`) so method-local classes never
    // walk past a block boundary into an enclosing anonymous or member class.
    let db = cx.db();
    let mut nested_names = vec![vlie_analysis_symbols::navigation::type_name(declaration)?];
    let mut cursor = declaration.clone();
    loop {
        let body = cursor.parent()?;
        if !matches!(body.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY) {
            return None;
        }
        let enclosing = body.parent()?;
        if matches!(
            enclosing.kind(),
            SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT
        ) {
            let mut tid = java_declared_or_anonymous_class(cx, &enclosing)?;
            for name in nested_names.into_iter().rev() {
                tid = vlie_hir_queries::local_or_anon_member_type(db, tid, name.as_str())?;
            }
            return Some(tid);
        }
        if let Some(mut tid) = declared_class(cx, &enclosing) {
            for name in nested_names.into_iter().rev() {
                tid = vlie_hir_queries::local_or_anon_member_type(db, tid, name.as_str())?;
            }
            return Some(tid);
        }
        nested_names.push(vlie_analysis_symbols::navigation::type_name(&enclosing)?);
        cursor = enclosing;
    }
}

/// The actual enclosing owner of a nonstatic Java member class. A local
/// class declared directly in a block is not a member of its lexical class.
pub fn java_inner_member_outer<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let db = cx.db();
    if vlie_hir_queries::is_local_or_anonymous(db, class) {
        if !vlie_hir_queries::is_inner_body_class(db, class) {
            return None;
        }
        let outer = vlie_inference_bodies::lexically_enclosing_class(db, class)?;
        let name = class.fqn(db).class_path.last()?.clone();
        return (vlie_hir_queries::local_or_anon_member_type(db, outer, name.as_str())
            == Some(class))
        .then_some(outer);
    }
    vlie_declaration_index::enclosing_instance_class_in(db, cx.view(), class)
}

/// The explicit source callables of a Java declaration, paired with the
/// member indexes that name resolution and inference use. Indexed classes
/// locate each declaration by its file AST ID, and body-declared classes
/// use the HIR explicit-member ordering. Synthesized members have no
/// method or constructor declaration node and are excluded.
pub fn java_declared_callables<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    declaration: &SyntaxNode,
) -> Option<Vec<(u32, vlie_item_tree::MemberItem, SyntaxNode)>> {
    use vlie_item_tree::MemberItem;
    let body = declaration
        .children()
        .find(|child| matches!(child.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))?;
    let nodes: Vec<_> = body
        .children()
        .filter(|child| {
            matches!(
                child.kind(),
                SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
            )
        })
        .collect();
    if nodes.is_empty() {
        return Some(Vec::new());
    }
    let db = cx.db();
    let ast_id = |member: &MemberItem| match member {
        MemberItem::Method(method) => Some(method.ast_id),
        MemberItem::Constructor(ctor) => Some(ctor.ast_id),
        _ => None,
    };
    if vlie_hir_queries::is_local_or_anonymous(db, class) {
        let callables = vlie_hir_queries::local_or_anon_declared_callables(db, class)?;
        if nodes.len() != callables.len() {
            return None;
        }
        return callables
            .into_iter()
            .zip(nodes)
            .map(|((index, member), syntax)| {
                let matches = match &member {
                    MemberItem::Method(method) => {
                        syntax.kind() == SyntaxKind::METHOD_DECL
                            && syntax
                                .children()
                                .find(|child| child.kind() == SyntaxKind::NAME)
                                .and_then(|name| last_ident(&name))
                                .is_some_and(|name| name == method.name.as_str())
                    }
                    MemberItem::Constructor(_) => syntax.kind() == SyntaxKind::CONSTRUCTOR_DECL,
                    _ => false,
                };
                matches.then_some((index, member, syntax))
            })
            .collect();
    }
    let item = class_item_of(cx, class)?;
    let names = vlie_hir_queries::decl_name_ranges(db, cx.file());
    let source_by_name: rustc_hash::FxHashMap<_, _> = nodes
        .into_iter()
        .filter_map(|node| {
            let name = node.children().find(|c| c.kind() == SyntaxKind::NAME)?;
            let token = name
                .children_with_tokens()
                .find(|t| t.kind() == SyntaxKind::IDENT)?;
            Some((token.text_range(), node))
        })
        .collect();
    Some(
        item.members
            .iter()
            .enumerate()
            .filter_map(|(index, member)| {
                let range = names.get(ast_id(member)?.0 as usize)?;
                let node = source_by_name.get(range)?;
                Some((index as u32, member.clone(), node.clone()))
            })
            .collect(),
    )
}

/// The written methods of a Java class, excluding constructors.
pub fn java_declared_methods<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    declaration: &SyntaxNode,
) -> Option<Vec<(u32, FunctionItem, SyntaxNode)>> {
    Some(
        java_declared_callables(cx, class, declaration)?
            .into_iter()
            .filter_map(|(index, member, syntax)| {
                let vlie_item_tree::MemberItem::Method(method) = member else {
                    return None;
                };
                Some((index, method, syntax))
            })
            .collect(),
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
