// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J29005 `AnonymousClassCouldBeLambda`: an anonymous class that only
//! implements the one method of a functional interface, which a lambda can
//! express (JLS 15.27), javac's `-XDfind=lambda` finding, off by default.
//!
//! A lambda can't stand in where the class body does more: declares a field,
//! an initializer, a nested type or another method, implements a generic
//! functional descriptor, makes its method generic, or uses the anonymous
//! instance as a receiver (`this`, `super`, direct-superinterface `I.super`,
//! or an unqualified member call or field reference that resolves to the
//! anonymous class layer).

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declaration_types::MemberDeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{BodyWithSourceMap, Expr, ExprId, FunctionLoc};
use vlie_inference_bodies::{
    FunctionalShape, SamRule, direct_supertypes, functional_shape, overridden_methods,
};
use vlie_item_tree::{MemberItem, Modifiers, Name, TypeRef};
use vlie_name_resolution::{
    Namespace, ResolvedName, WrittenFacts, file_import_map, members_over_type_closure,
    resolve_callee_in_body, resolve_name_in_body,
};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::{
    is_interface, java_declared_methods, java_declared_or_anonymous_class,
    resolve_class_including_local,
};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J29005 at an anonymous functional-interface implementation replaceable by a
/// lambda expression.
pub struct PotentialLambdaCheck;

impl SemanticCheck for PotentialLambdaCheck {
    fn name(&self) -> &'static str {
        "PotentialLambdaCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::AnonymousClassCouldBeLambda]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(PotentialLambdaVisitor)
    }
}

struct PotentialLambdaVisitor;

impl SemanticVisitor for PotentialLambdaVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::NEW_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::AnonymousClassCouldBeLambda;
        if !cx.check_enabled(kind) {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::AnonymousClassCouldBeLambda);
        let Some(body) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY) else {
            return;
        };
        let mut members = body.children();
        let (Some(method), None) = (members.next(), members.next()) else {
            return;
        };
        if !is_convertible_method_syntax(&method) || has_creation_qualifiers_or_args(node) {
            return;
        }
        let Some(type_node) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE) else {
            return;
        };
        let type_ref = vlie_item_tree::java_type_ref(&type_node);
        let Some(tid) = resolve_class_including_local(cx, &type_node, &type_ref) else {
            return;
        };
        let Some(anon_tid) = java_declared_or_anonymous_class(cx, node) else {
            return;
        };
        if !implements_selected_nongeneric_sam(cx, tid, anon_tid, node)
            || uses_anonymous_instance(cx, node, anon_tid)
        {
            return;
        }
        let name = tid
            .fqn(cx.db())
            .class_path
            .last()
            .map(|s| SmolStr::new(s.as_str()))
            .unwrap_or_default();
        out.push(Diagnostic::with_args(
            DiagnosticKind::AnonymousClassCouldBeLambda,
            body.text_range(),
            [name],
        ));
    }
}

fn has_creation_qualifiers_or_args(node: &SyntaxNode) -> bool {
    // Constructor type arguments, explicit constructor arguments, and
    // enclosing-instance qualifiers have no lambda counterpart (JLS 15.9, 15.27).
    if node
        .children()
        .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
    {
        return true;
    }
    if node.children().any(|c| {
        c.kind() == SyntaxKind::ARG_LIST
            && c.children_with_tokens().any(|e| {
                !matches!(e.kind(), SyntaxKind::L_PAREN | SyntaxKind::R_PAREN)
                    && !e.kind().is_trivia()
            })
    }) {
        return true;
    }
    node.children_with_tokens()
        .take_while(|e| e.kind() != SyntaxKind::NEW_KW)
        .any(|e| {
            e.as_node().is_some_and(|n| {
                !matches!(n.kind(), SyntaxKind::ANNOTATION | SyntaxKind::MODIFIER_LIST)
            })
        })
}

fn is_convertible_method_syntax(method: &SyntaxNode) -> bool {
    if method.kind() != SyntaxKind::METHOD_DECL
        || !method.children().any(|c| c.kind() == SyntaxKind::BLOCK)
        || method
            .children()
            .any(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
    {
        return false;
    }
    let has_disqualifying_modifier = method
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .is_some_and(|modifiers| {
            modifiers.children_with_tokens().any(|t| {
                matches!(
                    t.kind(),
                    SyntaxKind::STATIC_KW | SyntaxKind::PRIVATE_KW | SyntaxKind::ABSTRACT_KW
                )
            })
        });
    !has_disqualifying_modifier
}

/// Whether `anon_tid`'s sole declared method implements a non-generic selected
/// functional descriptor of `sam_interface` (JLS 9.8, 9.9, 15.27.3).
fn implements_selected_nongeneric_sam<'db>(
    cx: &SemanticContext<'db>,
    sam_interface: TypeId<'db>,
    anon_tid: TypeId<'db>,
    creation: &SyntaxNode,
) -> bool {
    let db = cx.db();
    let Some(FunctionalShape::Functional {
        method: primary,
        merged,
    }) = functional_shape(db, cx.view(), sam_interface, SamRule::Java)
    else {
        return false;
    };
    let Some(declared) = java_declared_methods(cx, anon_tid, creation) else {
        return false;
    };
    let [(anon_index, _, _)] = declared.as_slice() else {
        return false;
    };
    let Some(overridden) = overridden_methods(db, cx.file().file_id(db), anon_tid) else {
        return false;
    };
    let Some(targets) = overridden.get(anon_index) else {
        return false;
    };
    std::iter::once(primary)
        .chain(merged)
        .any(|(sam_owner, sam_index)| {
            !is_generic_method(cx, sam_owner, sam_index)
                && targets.contains(&(sam_owner, sam_index))
        })
}

fn is_generic_method<'db>(cx: &SemanticContext<'db>, owner: TypeId<'db>, index: u32) -> bool {
    let db = cx.db();
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
        return matches!(
            members.get(index as usize),
            Some(MemberItem::Method(m)) if !m.type_params.is_empty()
        );
    }
    cx.type_decl(owner).member_declares_type_params(db, index)
}

/// The enclosing class chain from `func`'s declaring class outward through
/// `anon_tid` (inclusive, innermost first), or `None` when `func` is not
/// declared inside `anon_tid`.
fn enclosing_layers_to_anonymous<'db>(
    cx: &SemanticContext<'db>,
    func: FunctionLoc<'db>,
    anon_tid: TypeId<'db>,
) -> Option<Vec<TypeId<'db>>> {
    let db = cx.db();
    let mut current = vlie_hir_queries::inner_class_type_id(db, func)?;
    let mut layers = Vec::new();
    let mut seen = FxHashSet::default();
    loop {
        if !seen.insert(current) {
            return None;
        }
        layers.push(current);
        if current == anon_tid {
            return Some(layers);
        }
        current = vlie_inference_bodies::lexically_enclosing_class(db, current)?;
    }
}

/// The lexically enclosing classes strictly outside `anon_tid`.
fn enclosing_classes_outside<'db>(
    cx: &SemanticContext<'db>,
    anon_tid: TypeId<'db>,
) -> FxHashSet<TypeId<'db>> {
    let db = cx.db();
    let mut out = FxHashSet::default();
    let mut current = vlie_inference_bodies::lexically_enclosing_class(db, anon_tid);
    while let Some(enclosing) = current {
        if !out.insert(enclosing) {
            break;
        }
        current = vlie_inference_bodies::lexically_enclosing_class(db, enclosing);
    }
    out
}

/// Resolve the written class or interface qualifier of a qualified `this` or
/// `super` expression in the lexical scope of `expr_id`.
fn resolve_qualifier_type<'db>(
    cx: &SemanticContext<'db>,
    root: &SyntaxNode,
    body_base: rowan::TextSize,
    bwsm: &BodyWithSourceMap<'db>,
    expr_id: ExprId<'db>,
    qualifier: &str,
) -> Option<TypeId<'db>> {
    let ptr = bwsm.source_map.expr_map_back.get(expr_id)?.as_ref()?;
    let syntax = ptr.node_in_file(root, body_base)?;
    let (prefix, last) = match qualifier.rsplit_once('.') {
        Some((prefix, last)) => (prefix.split('.').map(Name::new).collect(), Name::new(last)),
        None => (Vec::new(), Name::new(qualifier)),
    };
    let type_ref = TypeRef::named(prefix, last);
    resolve_class_including_local(cx, &syntax, &type_ref)
}

fn is_method_member<'db>(cx: &SemanticContext<'db>, owner: TypeId<'db>, member_index: u32) -> bool {
    let db = cx.db();
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
        return matches!(
            members.get(member_index as usize),
            Some(MemberItem::Method(_))
        );
    }
    cx.type_decl(owner)
        .member(db, member_index)
        .is_some_and(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
}

fn is_instance_method<'db>(
    cx: &SemanticContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    let db = cx.db();
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
        return matches!(
            members.get(member_index as usize),
            Some(MemberItem::Method(m)) if !m.modifiers.contains(Modifiers::STATIC)
        );
    }
    cx.type_decl(owner)
        .member(db, member_index)
        .is_some_and(|m| {
            matches!(m.kind, MemberDeclKind::Method { .. })
                && !m.modifiers.contains(Modifiers::STATIC)
        })
}

fn is_field_member<'db>(cx: &SemanticContext<'db>, owner: TypeId<'db>, member_index: u32) -> bool {
    let db = cx.db();
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
        return matches!(
            members.get(member_index as usize),
            Some(MemberItem::Field(_))
        );
    }
    cx.type_decl(owner)
        .member(db, member_index)
        .is_some_and(|m| {
            matches!(
                m.kind,
                MemberDeclKind::Field { .. } | MemberDeclKind::EnumConstant
            )
        })
}

/// Whether any body belonging to `anon_tid` (its SAM method and any nested
/// local or anonymous class bodies inside it) references `anon_tid` via `this`,
/// `super`, direct-superinterface `I.super`, or an unqualified invocation or
/// field access whose JLS 6.5.6.1 / 15.12.1 target class is `anon_tid`.
fn uses_anonymous_instance<'db>(
    cx: &SemanticContext<'db>,
    creation: &SyntaxNode,
    anon_tid: TypeId<'db>,
) -> bool {
    let db = cx.db();
    let view = cx.view();
    let file_id = cx.file().file_id(db);
    let imports = file_import_map(db, cx.file());
    let root = creation
        .ancestors()
        .last()
        .unwrap_or_else(|| creation.clone());
    let outer_enclosing = enclosing_classes_outside(cx, anon_tid);

    for func in cx
        .functions()
        .into_iter()
        .chain(vlie_hir_queries::file_field_initializers(db, cx.file()))
    {
        let Some(layers) = enclosing_layers_to_anonymous(cx, func, anon_tid) else {
            continue;
        };
        let bwsm = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let direct_in_anon = layers.len() == 1;
        let inner_layers = &layers[..layers.len() - 1];

        for (expr_id, expr) in bwsm.body.exprs.iter() {
            let scope = bwsm
                .scopes
                .expr_scopes
                .get(&expr_id)
                .copied()
                .unwrap_or(bwsm.scopes.root);
            match expr {
                Expr::This { qualifier: None } => {
                    if direct_in_anon {
                        return true;
                    }
                }
                Expr::This {
                    qualifier: Some(qualifier),
                } => {
                    let Some(target) =
                        resolve_qualifier_type(cx, &root, body_base, &bwsm, expr_id, qualifier)
                    else {
                        return true;
                    };
                    if !inner_layers.contains(&target) && !outer_enclosing.contains(&target) {
                        return true;
                    }
                }
                Expr::Super {
                    qualifier: None, ..
                } => {
                    if direct_in_anon {
                        return true;
                    }
                }
                Expr::Super {
                    qualifier: Some(qualifier),
                    ..
                } => {
                    let Some(target) =
                        resolve_qualifier_type(cx, &root, body_base, &bwsm, expr_id, qualifier)
                    else {
                        return true;
                    };
                    if is_interface(cx, target) {
                        if direct_in_anon
                            || !direct_supertypes(db, view, layers[0]).contains(&target)
                        {
                            return true;
                        }
                    } else if !inner_layers.contains(&target) && !outer_enclosing.contains(&target)
                    {
                        return true;
                    }
                }
                Expr::Call {
                    receiver: None,
                    method_name,
                    ..
                } => {
                    let name = method_name.as_str();
                    let resolved = resolve_callee_in_body(
                        db,
                        &imports,
                        func,
                        &bwsm,
                        scope,
                        name,
                        &WrittenFacts,
                    );
                    let method_cands: Vec<ResolvedName<'db>> = resolved
                        .into_iter()
                        .filter(|cand| match *cand {
                            ResolvedName::Member {
                                owner,
                                member_index,
                            } => is_method_member(cx, owner, member_index),
                            _ => false,
                        })
                        .collect();
                    if method_cands.is_empty() {
                        continue;
                    }
                    let handled_by_inner = inner_layers.iter().any(|&layer| {
                        let closure = members_over_type_closure(db, layer, name, file_id);
                        method_cands.iter().any(|cand| closure.contains(cand))
                    });
                    if handled_by_inner {
                        continue;
                    }
                    let anon_closure = members_over_type_closure(db, anon_tid, name, file_id);
                    let targets_anon = method_cands.iter().any(|cand| {
                        anon_closure.contains(cand)
                            && matches!(
                                *cand,
                                ResolvedName::Member {
                                    owner,
                                    member_index,
                                } if is_instance_method(cx, owner, member_index)
                            )
                    });
                    if targets_anon {
                        return true;
                    }
                }
                Expr::Path(path) if path.segments.len() == 1 => {
                    let seg = path.segments[0].as_str();
                    let resolved = resolve_name_in_body(
                        db,
                        &imports,
                        func,
                        &bwsm,
                        scope,
                        seg,
                        Namespace::Value,
                        &WrittenFacts,
                    );
                    let field_cands: Vec<ResolvedName<'db>> = resolved
                        .into_iter()
                        .filter(|cand| match *cand {
                            ResolvedName::Member {
                                owner,
                                member_index,
                            } => is_field_member(cx, owner, member_index),
                            _ => false,
                        })
                        .collect();
                    if field_cands.is_empty() {
                        continue;
                    }
                    let handled_by_inner = inner_layers.iter().any(|&layer| {
                        let closure = members_over_type_closure(db, layer, seg, file_id);
                        field_cands.iter().any(|cand| closure.contains(cand))
                    });
                    if handled_by_inner {
                        continue;
                    }
                    let anon_closure = members_over_type_closure(db, anon_tid, seg, file_id);
                    if field_cands.iter().any(|cand| anon_closure.contains(cand)) {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}
