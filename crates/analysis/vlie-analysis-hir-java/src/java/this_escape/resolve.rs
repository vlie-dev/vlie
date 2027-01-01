// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scope, declaration, override, type, and CST range lookup helpers for Java
//! `this`-escape analysis (`J24011`).

use smol_str::SmolStr;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{ExprId, FunctionLoc, InnerClass, InnerMember, InnerStep};
use vlie_item_tree::{ClassItem, ClassKind, MemberItem, Modifiers, Visibility};
use vlie_parse_queries::AstNode;
use vlie_parse_queries::ast::java::Block;
use vlie_salsa::{Db, DeclOrigin, TypeId, WellKnownType};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeKind};

use super::refs::RefVal;
use super::state::{InScopeCallee, Scope};
use super::{class_at, extensible, is_public_chain, source_type_id};

impl<'a, 'db> Scope<'a, 'db> {
    /// Whether a constructor body contains an explicit `this(...)` or
    /// `super(...)` invocation anywhere in its top-level statements (JLS 8.8.7).
    pub(super) fn has_explicit_ctor_invocation(
        &self,
        func: vlie_hir_queries::FunctionLoc<'db>,
        bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
    ) -> bool {
        let Some(root) = bwsm.body.body_expr else {
            return false;
        };
        let Some(block) = bwsm
            .source_map
            .expr_source(root)
            .and_then(|p| p.as_ref())
            .and_then(|p| {
                p.node_in_file(self.root, vlie_hir_queries::body_base_offset(self.db, func))
            })
        else {
            return false;
        };
        Block::cast(block)
            .and_then(|b| b.explicit_constructor_invocation())
            .and_then(|e| e.constructor_invocation())
            .is_some()
    }

    /// Exclude pure `OUTER` references belonging to non-public, local, or
    /// anonymous classes from triggering leaks at unknown calls, matching
    /// javac's `triggersUnknownInvokeLeak`.
    pub(super) fn triggers_unknown_leak(&mut self, r: RefVal<'db>) -> bool {
        if !r.indirection.is_only_outer() {
            return true;
        }
        let Some(ty) = r.ty else {
            return true;
        };
        !self.is_non_public_outer(ty)
    }

    fn is_non_public_outer(&mut self, ty: TypeId<'db>) -> bool {
        if let Some(&cached) = self.non_public_cache.get(&ty) {
            return cached;
        }
        let non_public = match ty.origin(self.db) {
            DeclOrigin::Anonymous { .. } | DeclOrigin::Local { .. } => true,
            DeclOrigin::Source(_) => self
                .class_loc(ty)
                .is_some_and(|loc| !is_public_chain(self.tree, &loc)),
            _ => false,
        };
        self.non_public_cache.insert(ty, non_public);
        non_public
    }

    pub(super) fn in_scope(&self, owner: TypeId<'db>) -> bool {
        match owner.origin(self.db) {
            DeclOrigin::Source(file) => {
                vlie_salsa::same_declaring_file(self.db, file, self.file_id)
                    && owner.fqn(self.db).class_path.first() == Some(&self.top_name)
            }
            DeclOrigin::Local {
                file, top_level, ..
            }
            | DeclOrigin::Anonymous {
                file, top_level, ..
            } => {
                vlie_salsa::same_declaring_file(self.db, file, self.file_id)
                    && top_level
                        .and_then(|idx| self.tree.items.get(idx as usize))
                        .and_then(|item| match item {
                            vlie_item_tree::Item::Class(c) => c.name.as_ref(),
                            _ => None,
                        })
                        .is_some_and(|name| name.as_str() == self.top_name.as_str())
            }
            _ => false,
        }
    }

    pub(super) fn class_loc(&self, owner: TypeId<'db>) -> Option<ItemLoc> {
        if !matches!(owner.origin(self.db), DeclOrigin::Source(_)) || !self.in_scope(owner) {
            return None;
        }
        vlie_declaration_index::locate_class_path(self.tree, &owner.fqn(self.db).class_path)
    }

    pub(super) fn invokable_method(
        &mut self,
        owner: TypeId<'db>,
        index: u32,
    ) -> Option<InScopeCallee<'db>> {
        if !self.in_scope(owner) {
            return None;
        }
        match owner.origin(self.db) {
            DeclOrigin::Source(_) => {
                let loc = self.class_loc(owner)?;
                let class = class_at(self.tree, &loc)?;
                let MemberItem::Method(method) = class.members.get(index as usize)? else {
                    return None;
                };
                let finalish = method.visibility == Visibility::Private
                    || method.modifiers.contains(Modifiers::STATIC)
                    || method.modifiers.contains(Modifiers::FINAL);
                let externally_extensible = !self.is_non_public_outer(owner) && extensible(class);
                if externally_extensible && !finalish {
                    return None;
                }
                let func = FunctionLoc::of_member(self.db, self.file_id, loc, index);
                Some(InScopeCallee {
                    func,
                    owner,
                    is_constructor: false,
                })
            }
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
                let func = vlie_hir_queries::inner_member_function(self.db, owner, index)?;
                Some(InScopeCallee {
                    func,
                    owner,
                    is_constructor: false,
                })
            }
            _ => None,
        }
    }

    /// Resolve the method declared by `concrete` that overrides
    /// `(target_owner, target_index)` according to JLS 8.4.8.1 via
    /// [`vlie_inference_bodies::overridden_methods`], covering overloaded methods and
    /// bound method references of any arity on named, local, and anonymous
    /// classes.
    pub(super) fn find_target_method(
        &mut self,
        concrete: TypeId<'db>,
        target_owner: TypeId<'db>,
        target_index: u32,
    ) -> Option<InScopeCallee<'db>> {
        if !self.in_scope(concrete) {
            return None;
        }
        let db = self.db;
        let file_id = self.file_id;
        let overridden = self
            .overrides_cache
            .entry(concrete)
            .or_insert_with(|| vlie_inference_bodies::overridden_methods(db, file_id, concrete));
        let map = overridden.as_ref()?;
        // Pick the lowest member index deterministically if multiple entries
        // ever exist, matching declaration order.
        let mut matched: Option<u32> = None;
        for (&member_idx, targets) in map {
            if targets.contains(&(target_owner, target_index))
                && matched.is_none_or(|prev| member_idx < prev)
            {
                matched = Some(member_idx);
            }
        }
        let idx = matched?;
        self.invokable_method(concrete, idx)
    }

    pub(super) fn in_scope_constructor(
        &self,
        owner: TypeId<'db>,
        member_index: Option<u32>,
    ) -> Option<InScopeCallee<'db>> {
        let index = member_index?;
        match owner.origin(self.db) {
            DeclOrigin::Source(_) => {
                let loc = self.class_loc(owner)?;
                let class = class_at(self.tree, &loc)?;
                if !matches!(
                    class.members.get(index as usize),
                    Some(MemberItem::Constructor(_))
                ) {
                    return None;
                }
                let func = FunctionLoc::of_member(self.db, self.file_id, loc, index);
                Some(InScopeCallee {
                    func,
                    owner,
                    is_constructor: true,
                })
            }
            DeclOrigin::Local { .. } => {
                let func = self.local_constructor_function(owner, index)?;
                Some(InScopeCallee {
                    func,
                    owner,
                    is_constructor: true,
                })
            }
            _ => None,
        }
    }

    /// Map a `MemberItem::Constructor` index in `local_or_anon_members` to its
    /// `FunctionLoc` in the declaring body's `local_classes`.
    fn local_constructor_function(
        &self,
        class: TypeId<'db>,
        member_index: u32,
    ) -> Option<FunctionLoc<'db>> {
        let (creator, local_index) = vlie_hir_queries::declaring_body(self.db, class)?;
        let members = vlie_hir_queries::local_or_anon_members(self.db, class)?;
        if !matches!(
            members.get(member_index as usize),
            Some(MemberItem::Constructor(_))
        ) {
            return None;
        }
        let ordinal = members[..member_index as usize]
            .iter()
            .filter(|m| matches!(m, MemberItem::Constructor(_)))
            .count();
        let body = &vlie_hir_queries::function_body(self.db, creator).body;
        let inner = InnerClass::Local(local_index);
        let (method_index, _) = (0..)
            .map_while(|i| {
                vlie_hir_queries::inner_method_info(body, inner, i).map(|info| (i, info))
            })
            .filter(|(_, info)| info.is_constructor())
            .nth(ordinal)?;
        Some(creator.child(
            self.db,
            InnerStep {
                class: inner,
                member: InnerMember::Method(method_index),
            },
        ))
    }

    pub(super) fn member_is_static(&self, owner: TypeId<'db>, index: u32) -> bool {
        match owner.origin(self.db) {
            DeclOrigin::Source(_) | DeclOrigin::Bytecode => {
                vlie_declaration_index::type_decl_from(self.db, self.file_id, owner)
                    .member(self.db, index)
                    .is_some_and(|m| m.modifiers.contains(Modifiers::STATIC))
            }
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
                vlie_hir_queries::local_or_anon_member_method(self.db, owner, index)
                    .is_some_and(|m| m.modifiers.contains(Modifiers::STATIC))
            }
            _ => false,
        }
    }

    pub(super) fn is_object_final_method(&self, owner: TypeId<'db>, index: u32) -> bool {
        if !owner.is(self.db, WellKnownType::JavaLangObject) {
            return false;
        }
        vlie_declaration_index::type_decl_from(self.db, self.file_id, owner)
            .member(self.db, index)
            .is_some_and(|m| m.modifiers.contains(Modifiers::FINAL))
    }

    pub(super) fn is_interface(&self, ty: TypeId<'db>) -> bool {
        match ty.origin(self.db) {
            DeclOrigin::Source(_) | DeclOrigin::Bytecode => {
                vlie_declaration_index::type_decl_from(self.db, self.file_id, ty)
                    .kind(self.db)
                    .is_interface_like()
            }
            _ => false,
        }
    }

    pub(super) fn type_simple_name(&self, ty: TypeId<'db>) -> Option<SmolStr> {
        ty.fqn(self.db).class_path.last().cloned()
    }

    /// The immediately enclosing class of `ty` (for a nested, local, or
    /// anonymous class).
    pub(super) fn enclosing_class(&self, ty: TypeId<'db>) -> Option<TypeId<'db>> {
        match ty.origin(self.db) {
            DeclOrigin::Source(_) => {
                let mut loc = self.class_loc(ty)?;
                let mut nesting = loc.nesting.to_vec();
                nesting.pop()?;
                loc.nesting = nesting.into_boxed_slice();
                source_type_id(self.db, self.file_id, self.tree, &loc)
            }
            DeclOrigin::Local { .. } => {
                let (creator, local_index) = vlie_hir_queries::declaring_body(self.db, ty)?;
                let bwsm = vlie_hir_queries::function_body(self.db, creator);
                let info = bwsm.body.local_classes.get(local_index as usize)?;
                if let Some(p) = info.parent_local_index {
                    return vlie_hir_queries::local_class_type_id(self.db, &bwsm.body, creator, p);
                }
                if let Some(a) = info.parent_anonymous_index {
                    return Some(vlie_hir_queries::anonymous_class_type_id(
                        self.db, creator, a,
                    ));
                }
                self.owner_class_of_func(creator)
            }
            DeclOrigin::Anonymous { .. } => {
                let (creator, _) = vlie_hir_queries::declaring_body(self.db, ty)?;
                self.owner_class_of_func(creator)
            }
            _ => None,
        }
    }

    fn owner_class_of_func(&self, func: FunctionLoc<'db>) -> Option<TypeId<'db>> {
        if let Some(inner) = vlie_hir_queries::inner_class_type_id(self.db, func) {
            return Some(inner);
        }
        let loc = func.item_loc(self.db)?;
        source_type_id(self.db, self.file_id, self.tree, loc)
    }

    /// Whether an unqualified `new target()` inside `current_class` captures
    /// `current_class`'s `this` as an implicit outer instance.
    pub(super) fn has_implicit_outer_instance(
        &mut self,
        current_class: TypeId<'db>,
        target: TypeId<'db>,
    ) -> bool {
        if target == current_class {
            return false;
        }
        let has_outer = match target.origin(self.db) {
            DeclOrigin::Source(_) => {
                let Some(loc) = self.class_loc(target) else {
                    return false;
                };
                if loc.nesting.is_empty() {
                    return false;
                }
                let Some(class) = class_at(self.tree, &loc) else {
                    return false;
                };
                if class.kind != ClassKind::Class || class.modifiers.contains(Modifiers::STATIC) {
                    return false;
                }
                let mut parent_loc = loc;
                let mut nesting = parent_loc.nesting.to_vec();
                nesting.pop();
                parent_loc.nesting = nesting.into_boxed_slice();
                class_at(self.tree, &parent_loc)
                    .is_some_and(|p| !p.kind.members_are_implicitly_public())
            }
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
                vlie_hir_queries::is_inner_body_class(self.db, target)
            }
            _ => false,
        };
        if !has_outer {
            return false;
        }
        self.enclosing_class(target)
            .is_some_and(|enclosing| self.is_self_or_supertype(current_class, enclosing))
    }

    pub(super) fn is_self_or_supertype(&mut self, class: TypeId<'db>, owner: TypeId<'db>) -> bool {
        if class == owner {
            return true;
        }
        let db = self.db;
        self.supertypes
            .entry(class)
            .or_insert_with(|| {
                let ty = Type::new(
                    db,
                    TypeKind::Applied {
                        base: class,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                );
                vlie_inference_bodies::parameterized_supertypes(
                    db,
                    vlie_declaration_index::ClassViewKey::of_file(db, self.file_id),
                    ty,
                )
                .iter()
                .filter_map(|t| match t.kind(db) {
                    TypeKind::Applied { base, .. } => Some(*base),
                    _ => None,
                })
                .collect()
            })
            .contains(&owner)
    }

    pub(super) fn is_for_stmt(
        &self,
        bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
        id: ExprId<'db>,
    ) -> bool {
        bwsm.source_map
            .expr_source(id)
            .and_then(|p| p.as_ref())
            .is_some_and(|p| p.kind() == SyntaxKind::FOR_STMT)
    }

    pub(super) fn is_ternary(
        &self,
        bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
        id: ExprId<'db>,
    ) -> bool {
        bwsm.source_map
            .expr_source(id)
            .and_then(|p| p.as_ref())
            .is_some_and(|p| p.kind() == SyntaxKind::TERNARY_EXPR)
    }

    pub(super) fn expr_range(&self, id: ExprId<'db>) -> Option<rowan::TextRange> {
        let frame = self.frames.last()?;
        let body_base = vlie_hir_queries::body_base_offset(self.db, frame.func);
        frame
            .bwsm
            .source_map
            .expr_source(id)?
            .as_ref()
            .map(|p| p.file_range(body_base))
    }

    /// javac's position of a call: the `(` of its argument list.
    pub(super) fn paren(&self, id: ExprId<'db>) -> Option<rowan::TextRange> {
        let frame = self.frames.last()?;
        let body_base = vlie_hir_queries::body_base_offset(self.db, frame.func);
        let ptr = frame.bwsm.source_map.expr_source(id)?.as_ref()?;
        let call = ptr.node_in_file(self.root, body_base)?;
        let args = call.children().find(|c| c.kind() == SyntaxKind::ARG_LIST)?;
        args.children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::L_PAREN)
            .map(|t| t.text_range())
    }

    /// javac's position of a passed argument: the `?` of a conditional, and
    /// the argument itself otherwise.
    pub(super) fn argument(&self, id: ExprId<'db>) -> Option<rowan::TextRange> {
        let frame = self.frames.last()?;
        let body_base = vlie_hir_queries::body_base_offset(self.db, frame.func);
        let ptr = frame.bwsm.source_map.expr_source(id)?.as_ref()?;
        if ptr.kind() == SyntaxKind::TERNARY_EXPR {
            let node = ptr.node_in_file(self.root, body_base)?;
            return node
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::QUESTION)
                .map(|t| t.text_range());
        }
        Some(ptr.file_range(body_base))
    }

    pub(super) fn class_range(&self, class: &ClassItem) -> rowan::TextRange {
        let nodes = vlie_item_tree::declaration_nodes(self.root, vlie_core::Language::Java);
        nodes
            .get(class.ast_id.0 as usize)
            .map(|n| n.text_range())
            .unwrap_or_default()
    }
}

pub(super) fn expr_class_type<'db>(
    db: &'db dyn Db,
    inference: &vlie_hir_queries::InferenceResult<'db>,
    id: ExprId<'db>,
) -> Option<TypeId<'db>> {
    match inference.expr_types.get(id)?.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

pub(super) fn has_static_modifier(node: &vlie_parse_queries::SyntaxNode) -> bool {
    node.children_with_tokens().any(|el| match el {
        rowan::NodeOrToken::Token(t) => t.kind() == SyntaxKind::STATIC_KW,
        rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::MODIFIER_LIST => n
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .any(|t| t.kind() == SyntaxKind::STATIC_KW),
        _ => false,
    })
}
