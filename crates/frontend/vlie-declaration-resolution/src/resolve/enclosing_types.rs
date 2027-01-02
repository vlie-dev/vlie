// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Navigation of declarations enclosing a function.

use vlie_hir_queries::FunctionLoc;
use vlie_salsa::{Db, DeclOrigin, TypeId};

/// The name of a method or a variable a class declares. A member class is
/// neither.
pub(super) fn member_name(member: &vlie_item_tree::MemberItem) -> Option<&str> {
    use vlie_item_tree::MemberItem;
    match member {
        MemberItem::Method(m) => Some(m.name.as_str()),
        MemberItem::Field(f) => Some(f.name.as_str()),
        MemberItem::Property(p) => Some(p.name.as_str()),
        MemberItem::EnumConstant(c) => Some(c.name.as_str()),
        MemberItem::Nested(_)
        | MemberItem::Constructor(_)
        | MemberItem::TypeAlias(_)
        | MemberItem::Initializer(_) => None,
    }
}

/// The classes enclosing `func`, innermost first: the class it is a member of,
/// then each class around that one, out to the top-level class.
pub fn enclosing_type_ids<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Vec<TypeId<'db>> {
    let Some(loc) = func.item_loc(db) else {
        return Vec::new();
    };
    let file = func.file(db);
    let Some(source_file) = db.lookup_file(file) else {
        return Vec::new();
    };
    let tree = vlie_item_tree::queries::item_tree(db, source_file);
    if !matches!(
        tree.items.get(loc.top_level as usize),
        Some(vlie_item_tree::Item::Class(_))
    ) {
        return Vec::new();
    }
    (0..=loc.nesting.len())
        .rev()
        .filter_map(|depth| {
            let prefix = vlie_declaration_types::ItemLoc {
                top_level: loc.top_level,
                nesting: loc.nesting[..depth].into(),
            };
            let fqn = vlie_declaration_index::compute_fqn(file, tree, &prefix);
            (!fqn.class_path.is_empty()).then(|| TypeId::new(db, DeclOrigin::Source(file), fqn))
        })
        .collect()
}
