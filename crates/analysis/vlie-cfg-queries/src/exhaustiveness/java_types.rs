// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Selector classification, type normalization, local/enum lookup, and sealed
//! hierarchy expansion for Java switch coverage (`JLS 14.11.1.1`).

use rustc_hash::FxHashSet;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_hir_queries::{MemberId, local_class_item};
use vlie_item_tree::{ClassKind, MemberItem, Modifiers};
use vlie_salsa::{DeclOrigin, Language, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use super::base_type_id;
use super::java::{Coverage, CoverageBudget};

impl<'db> Coverage<'_, 'db> {
    pub(super) fn is_switch_type(&self, ty: Type<'db>) -> bool {
        match ty.kind(self.db) {
            TypeKind::Intersection(parts) => {
                !parts.is_empty() && parts.iter().all(|&part| self.is_switch_type(part))
            }
            TypeKind::Applied { base, .. } => {
                if !vlie_inference_bodies::nominal_type_is_readable(self.db, self.view, *base) {
                    return false;
                }
                match base.origin(self.db) {
                    DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => self
                        .db
                        .lookup_file(file)
                        .is_some_and(|sf| sf.language(self.db) == Language::Java),
                    DeclOrigin::Source(file) => {
                        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, *base);
                        decl.kind(self.db) == DeclKind::Enum
                            || self
                                .db
                                .lookup_file(file)
                                .is_some_and(|sf| sf.language(self.db) == Language::Java)
                    }
                    DeclOrigin::Bytecode => true,
                    _ => false,
                }
            }
            TypeKind::Primitive(
                PrimitiveType::Byte
                | PrimitiveType::Short
                | PrimitiveType::Char
                | PrimitiveType::Int,
            ) => true,
            TypeKind::Primitive(_) => self.preview,
            TypeKind::Array(_) => true,
            _ => false,
        }
    }

    pub(super) fn enum_constant_indices(&self, owner: TypeId<'db>) -> Option<Vec<u32>> {
        if matches!(owner.origin_ref(self.db), DeclOrigin::Local { .. }) {
            let item = local_class_item(self.db, owner)?;
            return (item.kind == ClassKind::Enum).then(|| {
                item.members
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, member)| {
                        matches!(member, MemberItem::EnumConstant(_)).then_some(idx as u32)
                    })
                    .collect()
            });
        }
        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, owner);
        (decl.kind(self.db) == DeclKind::Enum).then(|| {
            decl.members(self.db)
                .iter()
                .filter_map(|m| {
                    matches!(m.kind, MemberDeclKind::EnumConstant).then_some(m.member_index)
                })
                .collect()
        })
    }

    pub(super) fn is_enum_constant_member(&self, owner: TypeId<'db>, index: u32) -> bool {
        if matches!(owner.origin_ref(self.db), DeclOrigin::Local { .. }) {
            return local_class_item(self.db, owner).is_some_and(|item| {
                item.kind == ClassKind::Enum
                    && matches!(
                        item.members.get(index as usize),
                        Some(MemberItem::EnumConstant(_))
                    )
            });
        }
        vlie_declaration_index::type_decl_in(self.db, self.view, owner)
            .member(self.db, index)
            .is_some_and(|m| matches!(m.kind, MemberDeclKind::EnumConstant))
    }

    pub(super) fn enum_constant_by_name(
        &self,
        owner: TypeId<'db>,
        name: &str,
    ) -> Option<MemberId<'db>> {
        if matches!(owner.origin_ref(self.db), DeclOrigin::Local { .. }) {
            let item = local_class_item(self.db, owner)?;
            (item.kind == ClassKind::Enum).then_some(())?;
            return item
                .members
                .iter()
                .enumerate()
                .find(|(_, member)| {
                    matches!(member, MemberItem::EnumConstant(ec) if ec.name.as_str() == name)
                })
                .map(|(idx, _)| MemberId::new(owner, idx as u32));
        }
        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, owner);
        (decl.kind(self.db) == DeclKind::Enum).then_some(())?;
        decl.members(self.db)
            .iter()
            .find(|m| matches!(m.kind, MemberDeclKind::EnumConstant) && m.name.as_str() == name)
            .map(|m| MemberId::new(owner, m.member_index))
    }

    pub(super) fn is_enum_or_sealed_class(&self, base: TypeId<'db>) -> bool {
        match base.origin_ref(self.db) {
            DeclOrigin::Anonymous { .. } => false,
            DeclOrigin::Local { .. } => {
                local_class_item(self.db, base).is_some_and(|item| item.kind == ClassKind::Enum)
            }
            _ => {
                let decl = vlie_declaration_index::type_decl_in(self.db, self.view, base);
                decl.kind(self.db) == DeclKind::Enum || decl.modifiers(self.db).is_sealed()
            }
        }
    }

    pub(super) fn type_covers(&self, subject: Type<'db>, pattern: Type<'db>) -> Option<bool> {
        if let TypeKind::Intersection(parts) = subject.kind(self.db) {
            if parts.is_empty() {
                return None;
            }
            let mut saw_unknown = false;
            for &part in parts.iter() {
                match self.type_covers_single(part, pattern) {
                    Some(true) => return Some(true),
                    Some(false) => {}
                    None => saw_unknown = true,
                }
            }
            return (!saw_unknown).then_some(false);
        }
        self.type_covers_single(subject, pattern)
    }

    fn type_covers_single(&self, subject: Type<'db>, pattern: Type<'db>) -> Option<bool> {
        let subject = subject.capture_upper_bound(self.db);
        if subject.with_top_nullability(self.db, Nullability::NotNull)
            == pattern.with_top_nullability(self.db, Nullability::NotNull)
        {
            return Some(true);
        }
        if self.preview
            && let TypeKind::Primitive(to) = pattern.kind(self.db)
            && let Some(from) = self.primitive(subject)
        {
            return Some(vlie_inference_bodies::is_unconditionally_exact_primitive(
                from, *to,
            ));
        }
        let covers = match vlie_inference_bodies::is_unconditional_pattern_match(
            self.db, self.view, subject, pattern,
        ) {
            Some(covered) => covered,
            None => {
                let subject =
                    vlie_inference_bodies::parameter_erasure(self.db, self.view, subject)?;
                let pattern =
                    vlie_inference_bodies::parameter_erasure(self.db, self.view, pattern)?;
                if subject.has_error(self.db) || pattern.has_error(self.db) {
                    return None;
                }
                vlie_inference_bodies::SubtypeChecker::new(self.db, self.view)
                    .is_subtype(subject, pattern)
            }
        };
        if !covers
            && let Some(base) = self.class_id(subject)
            && !vlie_inference_bodies::supertypes_resolved(self.db, self.view, base)
        {
            return None;
        }
        Some(covers)
    }

    /// Resolve a selector or component type through captures, flexible wrappers,
    /// type-parameter bounds, and intersections into one concrete type or a flat
    /// intersection of canonical leaf components. Returns `None` on cycles,
    /// erroneous bounds, or unreadable types.
    pub fn column_type(&self, ty: Type<'db>) -> Option<Type<'db>> {
        let leaves = vlie_inference_bodies::expand_java_upper_bounds(self.db, self.view, ty)?;
        let mut components: Vec<Type<'db>> = Vec::with_capacity(leaves.len());
        for leaf in leaves {
            let canonical = self.canonical_type(leaf);
            if canonical.has_error(self.db) {
                return None;
            }
            if !components.contains(&canonical) {
                components.push(canonical);
            }
        }
        match components.len() {
            0 => None,
            1 => components.into_iter().next(),
            _ => Some(Type::new(
                self.db,
                TypeKind::Intersection(components.into_boxed_slice()),
                Nullability::NotNull,
            )),
        }
    }

    pub(super) fn primitive(&self, ty: Type<'db>) -> Option<PrimitiveType> {
        match ty.kind(self.db) {
            TypeKind::Primitive(primitive) => Some(*primitive),
            TypeKind::Applied { base, .. } => {
                vlie_inference_bodies::boxed_primitive_of(self.db, self.canonical_id(*base))
            }
            _ => None,
        }
    }

    /// Class identity used for coverage in the switching compilation.
    pub fn canonical_id(&self, base: TypeId<'db>) -> TypeId<'db> {
        vlie_declaration_index::canonical_in_view(self.db, self.view, base)
    }

    pub fn class_id(&self, ty: Type<'db>) -> Option<TypeId<'db>> {
        base_type_id(self.db, ty).map(|base| self.canonical_id(base))
    }

    pub(super) fn canonical_type(&self, ty: Type<'db>) -> Type<'db> {
        vlie_inference_bodies::canonicalize_identities_in_view(self.db, self.view, ty)
    }

    pub fn nominal(&self, base: TypeId<'db>) -> Type<'db> {
        Type::new(
            self.db,
            TypeKind::Applied {
                base: self.canonical_id(base),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    }

    pub(super) fn sealed_choices(
        &self,
        selector: Type<'db>,
        budget: &mut CoverageBudget,
    ) -> Option<Vec<Vec<Type<'db>>>> {
        let mut choices = Vec::new();
        if let TypeKind::Intersection(parts) = selector.kind(self.db) {
            for &part in parts.iter() {
                if let Some(leaves) = self.sealed_leaves_for_root(part, selector, budget)? {
                    choices.push(leaves);
                }
            }
        } else if let Some(leaves) = self.sealed_leaves_for_root(selector, selector, budget)? {
            choices.push(leaves);
        }
        Some(choices)
    }

    fn sealed_leaves_for_root(
        &self,
        root_ty: Type<'db>,
        filter_selector: Type<'db>,
        budget: &mut CoverageBudget,
    ) -> Option<Option<Vec<Type<'db>>>> {
        let Some(root) = self.class_id(root_ty) else {
            return Some(None);
        };
        if !self.sealed_classes
            || matches!(
                root.origin_ref(self.db),
                DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
            )
        {
            return Some(None);
        }
        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, root);
        if decl.kind(self.db) == DeclKind::Enum {
            return Some(None);
        }
        let Some((children, complete)) =
            vlie_name_resolution::permitted_subtypes_with_completeness(self.db, root, self.from)
        else {
            return (!decl.modifiers(self.db).is_sealed()).then_some(None);
        };
        if !complete || children.is_empty() {
            return None;
        }
        if !decl.kind(self.db).is_interface_like()
            && !decl.modifiers(self.db).contains(Modifiers::ABSTRACT)
        {
            return Some(None);
        }
        let mut pending = vec![root];
        let mut seen = FxHashSet::default();
        let mut leaves = Vec::new();
        while let Some(base) = pending.pop() {
            budget.charge(1)?;
            if !seen.insert(base) {
                continue;
            }
            let decl = vlie_declaration_index::type_decl_in(self.db, self.view, base);
            if decl.kind(self.db) == DeclKind::Error {
                return None;
            }
            let abstract_type = decl.kind(self.db).is_interface_like()
                || decl.modifiers(self.db).contains(Modifiers::ABSTRACT);
            let permitted = vlie_name_resolution::permitted_subtypes_with_completeness(
                self.db, base, self.from,
            );
            if decl.kind(self.db) == DeclKind::Enum {
                leaves.push(self.nominal(base));
            } else if let Some((children, complete)) = permitted {
                if !complete || children.is_empty() {
                    return None;
                }
                if abstract_type {
                    budget.charge(children.len())?;
                    for child in children {
                        let child = self.canonical_id(child);
                        if vlie_inference_bodies::pattern_subtype_applicable(
                            self.db,
                            self.view,
                            filter_selector,
                            child,
                        )? {
                            pending.push(child);
                        }
                    }
                } else {
                    leaves.push(self.nominal(base));
                }
            } else if decl.modifiers(self.db).is_sealed() {
                return None;
            } else {
                leaves.push(self.nominal(base));
            }
        }
        Some(Some(leaves))
    }
}
