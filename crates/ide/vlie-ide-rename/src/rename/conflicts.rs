// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// The name already declared where `symbol` is that `new_name` would clash
/// with: a member of the same kind and arity in the same type, a type of the
/// same package, or a local of the same body.
pub(super) fn conflict<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    new_name: &str,
) -> Option<SmolStr> {
    match symbol {
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let body = vlie_hir_queries::function_body(db, *body_owner);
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
                !vlie_declaration_index::ScopedTypeIndex::new(db, def_location(db, symbol)?.file)
                    .lookup(&fqn.package, new_name)
                    .is_empty()
            } else {
                let parent: Box<[SmolStr]> = fqn.class_path[..fqn.class_path.len() - 1].into();
                let parent = vlie_salsa::TypeId::new(
                    db,
                    tid.origin(db),
                    vlie_salsa::FqName::new(fqn.package, parent),
                );
                vlie_declaration_index::declared_nested_type_id(db, parent, new_name).is_some()
            };
            taken.then(|| new_name.into())
        }
        DefKind::Function(m) | DefKind::Field(m) | DefKind::Property(m) => {
            // Two methods of one class clash when their parameters erase
            // alike (JLS 8.4.2). A Kotlin call doesn't tell two functions
            // apart that differ only in `suspend` or in context parameters.
            let parameters = |index| {
                [
                    crate::moniker::erased_parameters(db, view, m.owner, index),
                    crate::moniker::erased_jvm_parameters(db, view, m.owner, index),
                ]
            };
            let mine = parameters(m.index);
            let same_erasure = |index| {
                let theirs = parameters(index);
                let mut pairs = mine.iter().zip(&theirs);
                pairs.any(|(mine, theirs)| crate::moniker::same_erasure(mine, theirs))
            };
            if let Some(items) = vlie_hir_queries::local_or_anon_members(db, m.owner) {
                let this = items.get(m.index as usize)?;
                return items
                    .iter()
                    .enumerate()
                    .any(|(i, other)| match (this, other) {
                        (
                            vlie_item_tree::MemberItem::Method(_),
                            vlie_item_tree::MemberItem::Method(method),
                        ) => method.name.as_str() == new_name && same_erasure(i as u32),
                        (
                            vlie_item_tree::MemberItem::Property(property),
                            vlie_item_tree::MemberItem::Property(other),
                        ) => {
                            other.name.as_str() == new_name
                                && same_property_receiver(
                                    db,
                                    m.owner,
                                    m.index,
                                    property.receiver_type.as_ref(),
                                    i as u32,
                                    other.receiver_type.as_ref(),
                                )
                        }
                        (
                            vlie_item_tree::MemberItem::Field(_),
                            vlie_item_tree::MemberItem::Field(field),
                        ) => field.name.as_str() == new_name,
                        _ => false,
                    })
                    .then(|| new_name.into());
            }
            let decl = type_decl(db, view, m.owner);
            let this = decl.member(db, m.index)?;
            let my_receiver = matches!(this.kind, MemberDeclKind::Property { .. })
                .then(|| crate::target::extension_receiver(db, *m))
                .flatten();
            decl.members_by_name(db, &vlie_item_tree::Name::new(new_name))
                .iter()
                .find(|d| match (&this.kind, &d.kind) {
                    (MemberDeclKind::Method { .. }, MemberDeclKind::Method { .. }) => {
                        same_erasure(d.member_index)
                    }
                    (MemberDeclKind::Property { .. }, MemberDeclKind::Property { .. }) => {
                        let their_receiver = crate::target::extension_receiver(
                            db,
                            MemberId::new(m.owner, d.member_index),
                        );
                        same_property_receiver(
                            db,
                            m.owner,
                            m.index,
                            my_receiver.as_ref(),
                            d.member_index,
                            their_receiver.as_ref(),
                        )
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

/// Whether two Kotlin properties declared in `owner` share an extension
/// receiver (or both have none) so they cannot share a name.
fn same_property_receiver(
    db: &dyn Db,
    owner: vlie_salsa::TypeId<'_>,
    left_index: u32,
    left: Option<&vlie_item_tree::TypeRef>,
    right_index: u32,
    right: Option<&vlie_item_tree::TypeRef>,
) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(l), Some(r)) => crate::moniker::same_erasure(
            &[(
                crate::moniker::parameter_erasure(db, owner, left_index, l),
                l.clone(),
            )],
            &[(
                crate::moniker::parameter_erasure(db, owner, right_index, r),
                r.clone(),
            )],
        ),
        _ => false,
    }
}
