// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source declarations of classes defined inside bodies.

use rowan::{TextRange, TextSize};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};

use crate::navigation::{NavTarget, header_name};

/// The class without a symbol at `offset`: the local class whose own name is
/// there, or else the anonymous class whose `new` expression holds it.
pub fn body_class_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Option<TypeId<'db>> {
    let named = |tid: &TypeId<'db>| {
        body_class_target(db, *tid).is_some_and(|t| t.focus_range.contains_inclusive(offset))
    };
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let local = (0u32..)
            .take(body.body.local_classes.len())
            .filter_map(|at| vlie_hir_queries::local_class_type_id(db, &body.body, func, at))
            .find(named);
        if local.is_some() {
            return local;
        }
    }
    anonymous_at(db, file, offset)
}

/// The local or anonymous class whose declaration most closely holds `offset`.
pub fn enclosing_body_class_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Option<TypeId<'db>> {
    let mut best: Option<(TextRange, TypeId<'db>)> = None;
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        for (index, local) in body.body.local_classes.iter().enumerate() {
            let range = local.declaration_site.file_range(body_base);
            let holds = range.contains(offset) || range.end() == offset;
            if holds
                && best.as_ref().is_none_or(|(r, _)| range.len() < r.len())
                && let Some(tid) = vlie_hir_queries::local_class_type_id(db, &body.body, func, index as u32)
            {
                best = Some((range, tid));
            }
        }
        for (range, tid) in anonymous_classes(db, func) {
            let holds = range.contains(offset) || range.end() == offset;
            if holds && best.as_ref().is_none_or(|(r, _)| range.len() < r.len()) {
                best = Some((range, tid));
            }
        }
    }
    best.map(|(_, tid)| tid)
}

/// The anonymous class whose `new` expression, or whose enum constant, most
/// closely holds `offset`.
pub fn anonymous_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Option<TypeId<'db>> {
    crate::navigation::file_bodies(db, file)
        .into_iter()
        .flat_map(|func| anonymous_classes(db, func))
        .filter(|(range, _)| range.contains(offset) || range.end() == offset)
        .min_by_key(|(range, _)| range.len())
        .map(|(_, tid)| tid)
}

/// The anonymous classes the body of `func` creates, each with the range of
/// the declaration that holds its class body. The creation an enum constant
/// stands for is recorded at its arguments or name, which don't hold it.
fn anonymous_classes<'db>(
    db: &'db dyn Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
) -> Vec<(TextRange, TypeId<'db>)> {
    let body = vlie_hir_queries::function_body(db, func);
    let body_base = vlie_hir_queries::body_base_offset(db, func);
    (0u32..)
        .zip(&body.body.anonymous_classes)
        .filter_map(|(index, class)| {
            let range = class.declaration_site.as_ref()?.file_range(body_base);
            Some((range, vlie_hir_queries::anonymous_class_type_id(db, func, index)))
        })
        .collect()
}

/// The file and node that declare `tid`, a class declared inside a body: a
/// local class's declaration, or an anonymous class's `new` expression or
/// enum constant.
fn body_class_node(db: &dyn Db, tid: TypeId<'_>) -> Option<(vlie_core::FileId, SyntaxNode)> {
    let (func, index) = vlie_hir_queries::declaring_body(db, tid)?;
    let body = vlie_hir_queries::function_body(db, func);
    let index = index as usize;
    let site = match tid.origin(db) {
        DeclOrigin::Local { .. } => body.body.local_classes.get(index)?.declaration_site.clone(),
        DeclOrigin::Anonymous { .. } => body
            .body
            .anonymous_classes
            .get(index)?
            .declaration_site
            .clone()?,
        _ => return None,
    };
    let file = func.file(db);
    let source = db.lookup_file(file)?;
    let root = SyntaxNode::new_root(vlie_parse_queries::queries::full_cst(db, source).green().clone());
    Some((
        file,
        site.node_in_file(&root, vlie_hir_queries::body_base_offset(db, func))?,
    ))
}

/// The members of the local or anonymous class `tid` with their positions in
/// its class body, which is the index name resolution gives such a member
/// (`vlie_hir_queries::local_or_anon_member_method`), and the file that holds it.
pub fn body_class_members(
    db: &dyn Db,
    tid: TypeId<'_>,
) -> Option<(vlie_core::FileId, Vec<(u32, SyntaxNode)>)> {
    let (file, declaration) = body_class_node(db, tid)?;
    let source = db.lookup_file(file)?;
    let body_nodes = declaration.children().find(|n| is_class_body(n.kind()));
    // A Kotlin `val` or `var` of the primary constructor is a property
    // declared in the header, and its class may have no body.
    let header = declaration
        .children()
        .filter(|n| n.kind() == vlie_syntax_kind::SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        .flat_map(|n| n.descendants())
        .filter(|n| {
            n.kind() == vlie_syntax_kind::SyntaxKind::KT_CLASS_PARAM
                && n.children_with_tokens().any(|el| {
                    matches!(
                        el.kind(),
                        vlie_syntax_kind::SyntaxKind::KT_VAL_KW
                            | vlie_syntax_kind::SyntaxKind::KT_VAR_KW
                    )
                })
        });
    // The HIR collector counts members (including multiple field variables),
    // not syntax children. Match declared methods, properties and fields in
    // order.
    let mut nodes: Vec<SyntaxNode> = header.collect();
    for child in body_nodes.iter().flat_map(SyntaxNode::children) {
        if child.kind() == vlie_syntax_kind::SyntaxKind::FIELD_DECL {
            let mut declarators = child
                .children()
                .filter(|n| n.kind() == vlie_syntax_kind::SyntaxKind::DECLARATOR)
                .peekable();
            if declarators.peek().is_some() {
                nodes.extend(declarators);
            } else {
                nodes.push(child);
            }
        } else {
            nodes.push(child);
        }
    }
    let members = vlie_hir_queries::local_or_anon_members(db, tid)?;
    let members = members
        .iter()
        .enumerate()
        .filter_map(|(i, member)| {
            let (name, kinds): (_, &[_]) = match member {
                vlie_item_tree::MemberItem::Method(m) => (
                    m.name.as_str(),
                    if source.language(db) == vlie_core::Language::Java {
                        &[vlie_syntax_kind::SyntaxKind::METHOD_DECL]
                    } else {
                        &[vlie_syntax_kind::SyntaxKind::KT_FUN_DECL]
                    },
                ),
                vlie_item_tree::MemberItem::Property(p) => (
                    p.name.as_str(),
                    &[
                        vlie_syntax_kind::SyntaxKind::KT_PROPERTY_DECL,
                        vlie_syntax_kind::SyntaxKind::KT_CLASS_PARAM,
                    ],
                ),
                vlie_item_tree::MemberItem::Field(f) => (
                    f.name.as_str(),
                    &[
                        vlie_syntax_kind::SyntaxKind::DECLARATOR,
                        vlie_syntax_kind::SyntaxKind::FIELD_DECL,
                    ],
                ),
                _ => return None,
            };
            let at = nodes.iter().position(|node| {
                kinds.contains(&node.kind())
                    && crate::navigation::header_name(node)
                        .is_some_and(|token| crate::navigation::names(&token, name))
            })?;
            Some((u32::try_from(i).ok()?, nodes.remove(at)))
        })
        .collect();
    Some((file, members))
}

/// Whether a node of `kind` is the braces of a class and its members.
pub fn is_class_body(kind: vlie_syntax_kind::SyntaxKind) -> bool {
    matches!(
        kind,
        vlie_syntax_kind::SyntaxKind::CLASS_BODY
            | vlie_syntax_kind::SyntaxKind::ENUM_BODY
            | vlie_syntax_kind::SyntaxKind::KT_CLASS_BODY
    )
}

/// The declaration of the local or anonymous class `tid`, focused on a local
/// class's name and on the type an anonymous class extends. The class of an
/// enum constant is its body, focused on the opening brace, since the name
/// before it is the constant's.
pub fn body_class_target(db: &dyn Db, tid: TypeId<'_>) -> Option<NavTarget> {
    let (file, node) = body_class_node(db, tid)?;
    if matches!(
        node.kind(),
        vlie_syntax_kind::SyntaxKind::ENUM_CONSTANT | vlie_syntax_kind::SyntaxKind::KT_ENUM_ENTRY
    ) {
        let body = node.children().find(|n| is_class_body(n.kind()))?;
        let brace = body
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|token| !token.kind().is_trivia())?;
        return Some(NavTarget {
            file,
            full_range: crate::navigation::declaration_range(&body),
            focus_range: brace.text_range(),
        });
    }
    let focus = if matches!(tid.origin(db), DeclOrigin::Local { .. }) {
        header_name(&node)?.text_range()
    } else {
        // A Java `new` names its type as a child; a Kotlin object expression
        // lists it in its supertype list, whose first entry the focus names.
        let named = node
            .children()
            .find(|n| crate::navigation::is_name_reference(n.kind()))
            .or_else(|| {
                node.children()
                    .find(|n| n.kind() == vlie_syntax_kind::SyntaxKind::KT_SUPER_TYPE_LIST)?
                    .descendants()
                    .find(|n| crate::navigation::is_name_reference(n.kind()))
            });
        named
            .and_then(|n| crate::navigation::name_segments(&n).pop())
            .map_or(node.text_range(), |t| t.text_range())
    };
    Some(NavTarget {
        file,
        full_range: crate::navigation::declaration_range(&node),
        focus_range: focus,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn non_property_constructor_param_does_not_shadow_body_property() {
        let (mut db, file) =
            TestDb::single_kotlin("fun f() { class Local(x: Int) { val x = 1 } }\n");
        db.seal_workspace();
        let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
        let local_tok = root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.text() == "Local")
            .expect("Local token");
        let tid =
            body_class_at(db.db(), file, local_tok.text_range().start()).expect("Local TypeId");
        let (_, members) = body_class_members(db.db(), tid).expect("Local members");
        assert_eq!(members.len(), 1);
        assert_eq!(
            members[0].1.kind(),
            vlie_syntax_kind::SyntaxKind::KT_PROPERTY_DECL
        );
    }
}
