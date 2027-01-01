// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The classes and parameters that the names in a default argument
//! expression mean in the declaring class.

use vlie_hir_queries::MemberId;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind::*;
use vlie_type_model::{Type, TypeKind};

use super::default_reader::{Reader, dotted};
use super::family::member_imports;

impl<'db> Reader<'_, 'db> {
    /// The declared types of the parameters of `member`, `None` for one that
    /// doesn't resolve.
    pub(super) fn parameters(&self, member: MemberId<'db>) -> Vec<Option<Type<'db>>> {
        let fim = member_imports(self.db, member, self.primary.file);
        crate::moniker::param_type_refs(self.db, self.primary.view, member.owner, member.index)
            .iter()
            .map(|ty| {
                vlie_inference_bodies::resolve_member_type_ref(
                    self.db,
                    &fim,
                    member.owner,
                    member.index,
                    ty,
                )
            })
            .collect()
    }

    /// The class that the dotted name `node` means where no variable has it.
    pub(super) fn class_named(&self, node: &SyntaxNode) -> Option<TypeId<'db>> {
        let is_name = node
            .descendants()
            .all(|n| matches!(n.kind(), NAME_EXPR | FIELD_ACCESS_EXPR | NAME_REF | NAME));
        if !is_name {
            return None;
        }
        let mut names: Vec<vlie_item_tree::Name> = dotted(node)
            .iter()
            .map(|name| vlie_item_tree::Name::new(name.as_str()))
            .collect();
        let last = names.pop()?;
        let written = TypeRef::named(names, last);
        let ty = vlie_inference_bodies::resolve_type_ref_with_owner(
            self.db,
            &self.fim,
            &written,
            Some(self.primary.owner),
        );
        match ty.kind(self.db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        }
    }
}
