// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// The name already declared where `symbol` is that `new_name` would clash
/// with: a member of the same kind and arity in the same type, a type of the
/// same package, or a local of the same body.
pub(super) fn conflict<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    new_name: &str,
) -> Option<SmolStr> {
    match symbol {
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let body = vlie_hir::function_body(db, *body_owner);
            body.body
                .bindings
                .iter()
                .any(|(id, b)| {
                    id != *binding && b.name == new_name && scopes_overlap(&body, id, *binding)
                })
                .then(|| new_name.into())
        }
        DefKind::Type(tid) => {
            let fqn = tid.fqn(db);
            let taken = if fqn.class_path.len() == 1 {
                !vlie_def::ScopedTypeIndex::new(db, def_location(db, symbol)?.file)
                    .lookup(&fqn.package, new_name)
                    .is_empty()
            } else {
                let parent: Box<[SmolStr]> = fqn.class_path[..fqn.class_path.len() - 1].into();
                let parent = vlie_salsa::TypeId::new(
                    db,
                    tid.origin(db),
                    vlie_salsa::FqName::new(fqn.package, parent),
                );
                vlie_def::declared_nested_type_id(db, parent, new_name).is_some()
            };
            taken.then(|| new_name.into())
        }
        DefKind::Function(m) | DefKind::Field(m) | DefKind::Property(m) => {
            // Two methods of one class clash when their parameters erase
            // alike (JLS 8.4.2). A type variable erases to its leftmost
            // bound, or `Object`. A parameter whose erasure doesn't resolve
            // otherwise is compared as written, and two that neither
            // resolves nor spells count as alike, so an unsure rename is
            // refused.
            let parameters = |index| {
                let types = crate::moniker::param_type_refs(db, view, m.owner, index);
                crate::moniker::param_erasures(db, view, m.owner, index)
                    .into_iter()
                    .zip(types)
                    .map(|(erasure, ty)| {
                        let erasure = erasure.or_else(|| match ty.unannotated() {
                            vlie_def::TypeRef::Named { name, .. } => {
                                crate::moniker::type_variable_erasure(
                                    db,
                                    m.owner,
                                    index,
                                    name.as_str(),
                                )
                            }
                            _ => None,
                        });
                        (erasure, ty)
                    })
                    .collect::<Vec<_>>()
            };
            let mine = parameters(m.index);
            let same_erasure = |index| {
                let theirs = parameters(index);
                theirs.len() == mine.len()
                    && mine
                        .iter()
                        .zip(&theirs)
                        .all(|((a, a_ref), (b, b_ref))| match (a, b) {
                            (Some(a), Some(b)) => a == b,
                            _ => match (written_erasure(a_ref), written_erasure(b_ref)) {
                                (Some(a), Some(b)) => a == b,
                                _ => true,
                            },
                        })
            };
            if let Some(items) = vlie_hir::local_or_anon_members(db, m.owner) {
                let this = items.get(m.index as usize)?;
                return items
                    .iter()
                    .enumerate()
                    .any(|(i, other)| match (this, other) {
                        (vlie_def::MemberItem::Method(_), vlie_def::MemberItem::Method(method)) => {
                            method.name.as_str() == new_name && same_erasure(i as u32)
                        }
                        (
                            vlie_def::MemberItem::Property(property),
                            vlie_def::MemberItem::Property(other),
                        ) => {
                            other.name.as_str() == new_name
                                && property.receiver_type == other.receiver_type
                        }
                        (vlie_def::MemberItem::Field(_), vlie_def::MemberItem::Field(field)) => {
                            field.name.as_str() == new_name
                        }
                        _ => false,
                    })
                    .then(|| new_name.into());
            }
            let decl = type_decl(db, view, m.owner);
            let this = decl.member(db, m.index)?;
            decl.members_by_name(db, &vlie_def::Name::new(new_name))
                .iter()
                .find(|d| match (&this.kind, &d.kind) {
                    (MemberDeclKind::Method { .. }, MemberDeclKind::Method { .. }) => {
                        same_erasure(d.member_index)
                    }
                    (MemberDeclKind::Method { .. }, _) | (_, MemberDeclKind::Method { .. }) => {
                        false
                    }
                    _ => true,
                })
                .map(|d| d.name.as_str().into())
        }
        _ => None,
    }
}

/// The erasure of `ty` as the source spells it, without type arguments, for
/// a parameter whose type doesn't resolve; `None` for a form it can't spell.
fn written_erasure(ty: &vlie_def::TypeRef) -> Option<String> {
    match ty.unannotated() {
        vlie_def::TypeRef::Named {
            qualifier, name, ..
        } => Some(
            qualifier
                .iter()
                .chain(std::iter::once(name))
                .map(|segment| segment.as_str())
                .collect::<Vec<_>>()
                .join("."),
        ),
        vlie_def::TypeRef::Array { element, .. } => written_erasure(element).map(|e| e + "[]"),
        vlie_def::TypeRef::Primitive(primitive) => Some(format!("{primitive:?}")),
        _ => None,
    }
}
