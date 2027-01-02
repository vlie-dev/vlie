// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Constructor early-context member checks (`J24002`, `J24003`) and recursive
//! constructor delegation checks (`J24004`).

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_analysis_declarations_java::construction::{
    class_body, ctor_body, early_construction_context,
};
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{MemberItem, Modifiers};
use vlie_parse_queries::ast::java::Block;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

/// J24002 and J24003 for a use or initialized-field assignment of the instance
/// under construction in a constructor's early construction context.
pub(in crate::java) struct EarlyInstanceMemberUseCheck;

impl HirFileCheck for EarlyInstanceMemberUseCheck {
    fn name(&self) -> &'static str {
        "EarlyInstanceMemberUseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ReferenceBeforeConstructorCalled,
            DiagnosticKind::AssignInitializedFieldBeforeConstructor,
        ]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        for node in cx.cst_root().descendants().filter(|n| {
            matches!(
                n.kind(),
                SyntaxKind::CLASS_DECL | SyntaxKind::ENUM_DECL | SyntaxKind::RECORD_DECL
            )
        }) {
            let Some(body) = class_body(&node) else {
                continue;
            };
            let Some(class) =
                vlie_analysis_semantic_context::semantic::common::declared_class(cx, &node)
            else {
                continue;
            };
            for ctor in body
                .children()
                .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
            {
                let Some(block) = ctor_body(&ctor) else {
                    continue;
                };
                let Some((_, early)) = early_construction_context(&block) else {
                    continue;
                };
                let ranges: Vec<rowan::TextRange> = early.iter().map(|n| n.text_range()).collect();
                early_instance_member_uses(cx, class, &block, &ranges, out);
            }
        }
    }
}

/// J24004 — a `this(...)` delegation chain that forms a cycle.
pub(in crate::java) struct RecursiveConstructorCheck;

impl HirFileCheck for RecursiveConstructorCheck {
    fn name(&self) -> &'static str {
        "RecursiveConstructorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::RecursiveConstructorInvocation]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let root = cx.cst_root();
        let db = cx.db();
        let tree = vlie_item_tree::queries::item_tree(db, cx.file());
        let mut graphs = FxHashMap::<TypeId<'_>, Vec<_>>::default();
        for func in cx.functions() {
            let index = if func.inner_step(db).is_some() {
                let Some((owner, index)) = vlie_hir_queries::inner_method_member(db, func) else {
                    continue;
                };
                let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) else {
                    continue;
                };
                if !matches!(
                    members.get(index as usize),
                    Some(MemberItem::Constructor(_))
                ) {
                    continue;
                }
                index
            } else {
                if !matches!(
                    func.class_member(db, tree),
                    Some(MemberItem::Constructor(_))
                ) {
                    continue;
                }
                let Some(index) = func.member(db) else {
                    continue;
                };
                index
            };
            let body = vlie_hir_queries::function_body(db, func);
            let base = vlie_hir_queries::body_base_offset(db, func);
            let Some(block) = body
                .body
                .body_expr
                .and_then(|id| body.source_map.expr_node(id, &root, base))
            else {
                continue;
            };
            let Some(call) = Block::cast(block)
                .and_then(|block| block.explicit_constructor_invocation())
                .and_then(|statement| statement.constructor_invocation())
                .filter(|call| {
                    call.constructor_invocation_keyword()
                        .is_some_and(|keyword| keyword.kind() == SyntaxKind::THIS_KW)
                })
            else {
                continue;
            };
            let Some(expr) = body.source_map.expr_for_node(call.syntax(), base) else {
                continue;
            };
            let inference = vlie_inference_bodies::inference(db, func);
            let Some(vlie_hir_queries::DefKind::Constructor(target)) =
                inference.constructor_resolution(expr).map(|def| def.kind)
            else {
                continue;
            };
            // A selected `this` invocation names a member of its own class.
            graphs.entry(target.owner).or_default().push((
                index,
                target.index,
                call.syntax().text_range(),
            ));
        }

        for edges in graphs.values_mut() {
            edges.sort_unstable_by_key(|&(caller, _, _)| caller);
            let successors: FxHashMap<_, _> = edges
                .iter()
                .map(|&(caller, target, range)| (caller, (target, range)))
                .collect();
            // Walk in declaration order, reporting the call that closes each
            // cycle. Edges reached by earlier walks are already settled.
            let mut settled = FxHashSet::default();
            let mut held = FxHashSet::default();
            for &(start, _, _) in edges.iter() {
                let mut path = Vec::new();
                let mut cur = start;
                while !settled.contains(&cur) {
                    if !held.insert(cur) {
                        if let Some((_, range)) =
                            path.last().and_then(|caller| successors.get(caller))
                        {
                            out.push(Diagnostic::new(
                                DiagnosticKind::RecursiveConstructorInvocation,
                                *range,
                            ));
                        }
                        break;
                    }
                    path.push(cur);
                    let Some(&(target, _)) = successors.get(&cur) else {
                        break;
                    };
                    cur = target;
                }
                for caller in path {
                    held.remove(&caller);
                    settled.insert(caller);
                }
            }
        }
    }
}

/// J24002 and J24003 for each expression of the constructor whose body is
/// `block`, lying in `ranges`, that uses the instance under construction
/// through one of its members (JLS 8.8.7.1, 15.9.2, 15.13.1): a name read that
/// resolves to an instance field of `class` or a supertype, an unqualified
/// call that resolves to an instance method of one, and the unqualified
/// creation or constructor reference of an inner class whose enclosing
/// instance is the one under construction. A parameter or local named like a
/// field is no such use. Assignment checks distinguish an initialized field of
/// the current class from an uninitialized field, an inherited field and a
/// local.
fn early_instance_member_uses<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    block: &SyntaxNode,
    ranges: &[rowan::TextRange],
    out: &mut Vec<Diagnostic>,
) {
    use vlie_hir_queries::Expr;
    let db = cx.db();
    let Some(func) = cx.functions().into_iter().find(|f| {
        let bwsm = vlie_hir_queries::function_body(db, *f);
        bwsm.body
            .body_expr
            .and_then(|e| bwsm.source_map.expr_source(e).cloned().flatten())
            .is_some_and(|p| {
                p.file_range(vlie_hir_queries::body_base_offset(db, *f)) == block.text_range()
            })
    }) else {
        return;
    };
    let bwsm = vlie_hir_queries::function_body(db, func);
    let body_base = vlie_hir_queries::body_base_offset(db, func);
    let inference = vlie_inference_bodies::inference(db, func);
    let fim = cx.import_map();
    let root = cx.cst_root();
    let assigned: FxHashSet<vlie_hir_queries::ExprId<'_>> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    let updated: FxHashSet<_> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::CompoundAssign { target, .. }
            | Expr::PreIncrement { target }
            | Expr::PostIncrement { target }
            | Expr::PreDecrement { target }
            | Expr::PostDecrement { target } => Some(*target),
            _ => None,
        })
        .collect();
    let own_members = vlie_hir_queries::local_or_anon_members(db, class);
    let tree = vlie_item_tree::queries::item_tree(db, cx.file());
    let source_members = func
        .item_loc(db)
        .and_then(|loc| vlie_declaration_index::navigate_class_item(tree, loc))
        .map(|item| item.members.as_ref());
    let initialized = |index: u32| {
        let members = own_members.as_deref().or(source_members);
        matches!(
            members.and_then(|m| m.get(index as usize)),
            Some(MemberItem::Field(field))
                if field.has_initializer && !field.modifiers.contains(Modifiers::STATIC)
        )
    };
    let mut checker = vlie_inference_bodies::SubtypeChecker::new(db, cx.view());
    let applied = |tid| {
        vlie_type_model::Type::new(
            db,
            vlie_type_model::TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        )
    };
    // Whether `owner` is `class` or one of its supertypes, whose instance
    // members are the instance under construction's.
    let mut is_self =
        |owner: TypeId<'db>| owner == class || checker.is_subtype(applied(class), applied(owner));
    // The immediately enclosing instance class of `tid` when `tid` is an
    // inner class (JLS 8.1.3, 15.9.2). Block-local classes declared in a
    // prologue skip the instance under construction, while non-static member
    // classes of a local class still require their enclosing local instance.
    let inner_enclosing = |tid: TypeId<'db>| -> Option<TypeId<'db>> {
        match tid.origin(db) {
            vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode => {
                vlie_declaration_index::enclosing_instance_class_in(db, cx.view(), tid)
            }
            vlie_salsa::DeclOrigin::Local { .. } => {
                let (declaring, index) = vlie_hir_queries::declaring_body(db, tid)?;
                let declaring_body = vlie_hir_queries::function_body(db, declaring);
                let is_member = declaring_body
                    .body
                    .local_classes
                    .get(index as usize)
                    .is_some_and(|info| {
                        info.parent_local_index.is_some() || info.parent_anonymous_index.is_some()
                    });
                (is_member && vlie_hir_queries::is_inner_body_class(db, tid))
                    .then(|| vlie_inference_bodies::lexically_enclosing_class(db, tid))
                    .flatten()
            }
            _ => None,
        }
    };
    // Whether `owner`'s member `index` is an instance field or method.
    let is_instance_member = |owner: TypeId<'db>, index: u32, method: bool| {
        if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
            return members.get(index as usize).is_some_and(|member| {
                let (modifiers, visibility) = match member {
                    MemberItem::Method(m) if method => (m.modifiers, m.visibility),
                    MemberItem::Field(f) if !method => (f.modifiers, f.visibility),
                    _ => return false,
                };
                !modifiers.contains(Modifiers::STATIC)
                    && (owner == class || visibility != vlie_item_tree::Visibility::Private)
            });
        }
        cx.type_decl(owner).member(db, index).is_some_and(|m| {
            let kind_matches = if method {
                matches!(
                    m.kind,
                    vlie_declaration_types::MemberDeclKind::Method { .. }
                )
            } else {
                matches!(m.kind, vlie_declaration_types::MemberDeclKind::Field { .. })
            };
            kind_matches
                && !m.modifiers.contains(Modifiers::STATIC)
                // Private members are not inherited (JLS 8.2); a private
                // member selected in an enclosing class uses that instance.
                && (owner == class || m.visibility != vlie_item_tree::Visibility::Private)
        })
    };
    for (expr_id, expr) in bwsm.body.exprs.iter() {
        let Some(range) = bwsm
            .source_map
            .expr_source(expr_id)
            .and_then(|p| p.as_ref())
            .map(|p| p.file_range(body_base))
        else {
            continue;
        };
        if !ranges.iter().any(|r| r.contains_range(range)) {
            continue;
        }
        let scope = bwsm
            .scopes
            .expr_scopes
            .get(&expr_id)
            .copied()
            .unwrap_or(bwsm.scopes.root);
        // The first token of `range` spelling `text`: a node's range starts at
        // its leading trivia.
        let token_range = |text: &str| {
            let node = match root.covering_element(range) {
                rowan::NodeOrToken::Node(n) => n,
                rowan::NodeOrToken::Token(t) => t.parent()?,
            };
            node.descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.text() == text && range.contains_range(t.text_range()))
                .map(|t| t.text_range())
        };
        let non_trivia_range = || {
            let node = match root.covering_element(range) {
                rowan::NodeOrToken::Node(n) => n,
                rowan::NodeOrToken::Token(t) => t.parent()?,
            };
            let mut tokens = node
                .descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| !t.kind().is_trivia() && range.contains_range(t.text_range()));
            let first = tokens.next()?;
            let end = tokens
                .last()
                .map_or(first.text_range().end(), |t| t.text_range().end());
            Some(rowan::TextRange::new(first.text_range().start(), end))
        };
        // An inner class created or referenced with no explicit outer instance
        // takes the instance under construction as its enclosing one
        // (JLS 15.9.2, 15.13.1).
        if let Expr::New {
            type_ref,
            outer: None,
            ..
        } = expr
        {
            let created = inference
                .expr_types
                .get(expr_id)
                .and_then(|ty| match ty.kind(db) {
                    vlie_type_model::TypeKind::Applied { base, .. } => Some(*base),
                    _ => None,
                });
            if created.and_then(inner_enclosing).is_some_and(&mut is_self)
                && let Some(at) = token_range("new")
            {
                let name = match type_ref.unannotated() {
                    vlie_item_tree::TypeRef::Named { name, .. } => SmolStr::new(name.as_str()),
                    _ => SmolStr::new("new"),
                };
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ReferenceBeforeConstructorCalled,
                    at,
                    [name],
                ));
            }
            continue;
        }
        if let Expr::NewAnonymous {
            anonymous_type_id,
            outer: None,
            ..
        } = expr
        {
            let super_needs_this =
                vlie_inference_bodies::direct_supertypes(db, cx.view(), *anonymous_type_id)
                    .into_iter()
                    .filter_map(inner_enclosing)
                    .any(&mut is_self);
            if super_needs_this && let Some(at) = token_range("new") {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ReferenceBeforeConstructorCalled,
                    at,
                    [SmolStr::new_static("this")],
                ));
            }
            continue;
        }
        if let Expr::MethodRef {
            receiver: None,
            method_name,
            ..
        } = expr
            && method_name == "new"
        {
            let created = match inference.method_ref_resolution(expr_id).map(|def| def.kind) {
                Some(vlie_hir_queries::DefKind::Constructor(ctor)) => Some(ctor.owner),
                None => inference
                    .type_ref_resolution(&vlie_hir_queries::TypeRefSource::ConstructorReference {
                        expr: expr_id,
                    })
                    .and_then(|ty| match ty.kind(db) {
                        vlie_type_model::TypeKind::Applied { base, .. } => Some(*base),
                        _ => None,
                    })
                    .filter(|&owner| {
                        let has_explicit_ctor = if let Some(items) =
                            vlie_hir_queries::local_or_anon_members(db, owner)
                        {
                            items
                                .iter()
                                .any(|m| matches!(m, MemberItem::Constructor(_)))
                        } else {
                            cx.type_decl(owner).members(db).iter().any(|m| {
                                matches!(
                                    m.kind,
                                    vlie_declaration_types::MemberDeclKind::Constructor { .. }
                                )
                            })
                        };
                        !has_explicit_ctor
                            && inference.expr_types.get(expr_id).is_some_and(|ty| {
                                matches!(ty.kind(db), vlie_type_model::TypeKind::Applied { .. })
                            })
                            && !inference
                                .diagnostics_at(body_base)
                                .any(|d| range.contains_range(d.range))
                    }),
                _ => None,
            };
            if created.and_then(inner_enclosing).is_some_and(&mut is_self)
                && let Some(at) = non_trivia_range()
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ReferenceBeforeConstructorCalled,
                    at,
                    [SmolStr::new_static("this")],
                ));
            }
            continue;
        }
        // A selected field is in the early context only when its receiver
        // is the current instance. A compound write also reads that instance;
        // the structural `this` check reports the read independently.
        if let Expr::FieldAccess { receiver, name } = expr
            && (assigned.contains(&expr_id) || updated.contains(&expr_id))
        {
            let self_receiver = match &bwsm.body.exprs[*receiver] {
                Expr::This { qualifier: None } => true,
                Expr::This { qualifier: Some(_) } => {
                    inference.expr_types.get(*receiver).is_some_and(|ty| {
                        matches!(
                            ty.kind(db),
                            vlie_type_model::TypeKind::Applied { base, .. } if *base == class
                        )
                    })
                }
                _ => false,
            };
            if self_receiver
                && let Some(def) = inference.field_resolutions.get(expr_id)
                && let vlie_hir_queries::DefKind::Field(member) = def.kind
                && is_instance_member(member.owner, member.index, false)
                && is_self(member.owner)
                && let Some(at) = bwsm.source_map.member_name_at(&expr_id, body_base)
            {
                let kind = if member.owner == class && initialized(member.index) {
                    Some(DiagnosticKind::AssignInitializedFieldBeforeConstructor)
                } else if member.owner != class && assigned.contains(&expr_id) {
                    Some(DiagnosticKind::ReferenceBeforeConstructorCalled)
                } else {
                    None
                };
                if let Some(kind) = kind {
                    out.push(Diagnostic::with_args(
                        kind,
                        vlie_parse_queries::positioning::member_selection(&root, at),
                        [name.clone()],
                    ));
                }
            }
            continue;
        }
        let (name, method) = match expr {
            Expr::Path(path) if path.segments.len() == 1 => (path.segments[0].clone(), false),
            Expr::Call {
                receiver: None,
                method_name,
                ..
            } => (method_name.clone(), true),
            _ => continue,
        };
        // A call uses the method overload resolution selected, so a static
        // overload beside an instance one of the name is no use of the
        // instance (JLS 15.12.3), as error-prone's `this(canonicalName(..))`
        // calls the static `canonicalName(String, BugPattern)`.
        let (owner, member_index) = if method {
            let Some(def) = inference.call_resolutions.get(expr_id) else {
                continue;
            };
            let vlie_hir_queries::DefKind::Function(member) = &def.kind else {
                continue;
            };
            (member.owner, member.index)
        } else {
            let resolved = vlie_inference_bodies::resolve_name_in_body(
                db,
                &fim,
                func,
                &bwsm,
                scope,
                name.as_str(),
                vlie_name_resolution::Namespace::Value,
                &vlie_inference_bodies::InferredFacts,
            );
            let Some(&vlie_name_resolution::ResolvedName::Member {
                owner,
                member_index,
            }) = resolved.first()
            else {
                continue;
            };
            (owner, member_index)
        };
        if is_instance_member(owner, member_index, method)
            && is_self(owner)
            && let Some(at) = token_range(name.as_str())
        {
            let kind = if !method && assigned.contains(&expr_id) && owner == class {
                if !initialized(member_index) {
                    continue;
                }
                DiagnosticKind::AssignInitializedFieldBeforeConstructor
            } else {
                DiagnosticKind::ReferenceBeforeConstructorCalled
            };
            out.push(Diagnostic::with_args(kind, at, [name]));
        }
    }
}
