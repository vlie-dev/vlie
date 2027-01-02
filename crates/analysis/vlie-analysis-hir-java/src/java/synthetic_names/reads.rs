// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Enclosing-instance read analysis (`Lower.shouldEmitOuterThis`) for
//! synthetic field conflict detection (`J05016`).

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_hir_queries::{
    BodyWithSourceMap, DefKind, Expr, ExprId, FunctionLoc, HirNode, MemberId, TypeRefSource,
};
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::constant::Constant;

use super::{class_of_type, superclass, supertype_closure};

/// The receiver's enclosing-instance chain, including the receiver itself.
pub(super) fn enclosing_chain<'db>(
    class: TypeId<'db>,
    enclosing_instances: &FxHashMap<TypeId<'db>, TypeId<'db>>,
) -> Vec<TypeId<'db>> {
    let mut chain = Vec::new();
    let mut seen = FxHashSet::default();
    let mut current = Some(class);
    while let Some(class) = current {
        if !seen.insert(class) {
            break;
        }
        chain.push(class);
        current = enclosing_instances.get(&class).copied();
    }
    chain
}

/// Every class whose enclosing-instance field a body uses. javac's
/// `Lower.makeOuterThis` and `makeOwnerThis` mark each link on the way to
/// the exact receiver (JLS 15.8.4, 6.5.6.1 and 15.12.1). The first link
/// in a constructor is its parameter, so only later links keep fields.
pub(super) fn enclosing_reads<'db>(
    cx: &SemanticContext<'db>,
    bodies: &[FunctionLoc<'db>],
    enclosing_instances: &FxHashMap<TypeId<'db>, TypeId<'db>>,
) -> FxHashSet<TypeId<'db>> {
    let db = cx.db();
    let mut reads = FxHashSet::default();
    let mut supertypes = FxHashMap::default();
    for &func in bodies {
        let Some(class) = owner_of(cx, func) else {
            continue;
        };
        if !enclosing_instances.contains_key(&class) || is_static_member(cx, func) {
            continue;
        }
        let chain = enclosing_chain(class, enclosing_instances);
        let constructor = is_constructor(cx, func);
        let first = usize::from(constructor);
        let body = vlie_hir_queries::function_body(db, func);
        let inference = vlie_inference_bodies::inference(db, func);
        let mut constants = None;
        let mut pending: Vec<_> = body.body.roots().map(HirNode::Expr).collect();
        let mut seen = FxHashSet::default();
        while let Some(node) = pending.pop() {
            if !seen.insert(node) {
                continue;
            }
            let Some(id) = node.as_expr() else {
                vlie_hir_queries::each_child(&body.body, node, |child| pending.push(child));
                continue;
            };
            if let Expr::If {
                condition,
                then_branch,
                else_branch,
            } = &body.body.exprs[id]
                && body
                    .source_map
                    .expr_source(id)
                    .and_then(|p| p.as_ref())
                    .is_some_and(|p| {
                        matches!(p.kind(), SyntaxKind::IF_STMT | SyntaxKind::TERNARY_EXPR)
                    })
                && let Some(Constant::Boolean(value)) = constants
                    .get_or_insert_with(|| {
                        vlie_name_resolution::constant::body_constants_with(
                            db,
                            func,
                            &body,
                            &vlie_inference_bodies::InferredFacts,
                        )
                    })
                    .get(*condition)
            {
                let (kept, pruned) = if *value {
                    (Some(*then_branch), *else_branch)
                } else {
                    (*else_branch, Some(*then_branch))
                };
                if pruned.is_none_or(|branch| !contains_class_declaration(&body, branch)) {
                    pending.push(HirNode::Expr(*condition));
                    pending.extend(kept.map(HirNode::Expr));
                    continue;
                }
            }
            vlie_hir_queries::each_child(&body.body, node, |child| pending.push(child));
            let mut creation_target = |created, skip_receiver| {
                enclosing_creation_receiver(
                    cx,
                    &chain,
                    enclosing_instances,
                    &mut supertypes,
                    created,
                    skip_receiver,
                )
            };
            let target = match &body.body.exprs[id] {
                Expr::This { qualifier: Some(_) } => inference
                    .expr_types
                    .get(id)
                    .and_then(|ty| class_of_type(db, ty))
                    .and_then(|target| chain.iter().position(|class| *class == target)),
                Expr::Super {
                    qualifier: Some(_), ..
                } => inference
                    .type_ref_resolution(&TypeRefSource::SuperQualifier { expr: id })
                    .and_then(|ty| class_of_type(db, ty))
                    .and_then(|target| chain.iter().position(|class| *class == target)),
                Expr::New { outer: None, .. } => inference
                    .expr_types
                    .get(id)
                    .and_then(|ty| class_of_type(db, ty))
                    .and_then(|created| creation_target(created, false)),
                Expr::NewAnonymous {
                    anonymous_type_id,
                    outer,
                    ..
                } => {
                    let own = creation_target(*anonymous_type_id, false);
                    // The anonymous constructor also passes an enclosing
                    // instance to the superclass, unless the creation's
                    // explicit qualifier supplies it.
                    let parent = if outer.is_none() {
                        superclass(cx, *anonymous_type_id)
                            .and_then(|sup| creation_target(sup, false))
                    } else {
                        None
                    };
                    own.max(parent)
                }
                Expr::MethodRef { method_name, .. } if method_name == "new" => inference
                    .type_ref_resolution(&TypeRefSource::ConstructorReference { expr: id })
                    .and_then(|ty| class_of_type(db, ty))
                    .and_then(|created| creation_target(created, false)),
                Expr::Call {
                    receiver: None,
                    outer: None,
                    method_name,
                    ..
                } if constructor && method_name == "super" => {
                    superclass(cx, class).and_then(|sup| creation_target(sup, true))
                }
                Expr::Path(_) | Expr::Call { receiver: None, .. } => {
                    let resolved = match &body.body.exprs[id] {
                        Expr::Path(_) => inference.path_resolutions.get(id),
                        _ => inference.call_resolutions.get(id),
                    };
                    let Some(def) = resolved else {
                        continue;
                    };
                    let (DefKind::Field(member) | DefKind::Function(member)) = &def.kind else {
                        continue;
                    };
                    let Some(visibility) = instance_member_visibility(cx, member) else {
                        continue;
                    };
                    if matches!(def.kind, DefKind::Field(_))
                        && vlie_name_resolution::constant::field_constant(
                            db,
                            func.file(db),
                            member.owner,
                            member.index,
                        )
                        .is_some()
                    {
                        continue;
                    }
                    let field_name = match (&body.body.exprs[id], &def.kind) {
                        (Expr::Path(path), DefKind::Field(_)) => path.segments.last(),
                        _ => None,
                    };
                    chain.iter().position(|&class| {
                        member_inherits(cx, class, member.owner, visibility, &mut supertypes)
                            && (class == member.owner
                                || field_name.is_none_or(|name| {
                                    vlie_name_resolution::resolve::members_over_type_closure(
                                        db,
                                        class,
                                        name.as_str(),
                                        func.file(db),
                                    )
                                    .iter()
                                    .any(|resolved| {
                                        matches!(
                                            resolved,
                                            vlie_name_resolution::ResolvedName::Member {
                                                owner,
                                                member_index,
                                            } if *owner == member.owner
                                                && *member_index == member.index
                                        )
                                    })
                                }))
                    })
                }
                _ => None,
            };
            if let Some(target) = target {
                reads.extend(chain.iter().take(target).skip(first).copied());
            }
        }
    }
    reads
}

/// Lower prunes a constant conditional branch only when no class declaration
/// occurs inside it (Lower.noClassDefIn). Missing syntax stays observable.
fn contains_class_declaration<'db>(body: &BodyWithSourceMap<'db>, branch: ExprId<'db>) -> bool {
    let Some(branch) = body.source_map.expr_source(branch).and_then(|p| p.as_ref()) else {
        return true;
    };
    body.body
        .local_classes
        .iter()
        .any(|info| branch.contains_pointer_in_body(&info.declaration_site))
        || body.body.anonymous_classes.iter().any(|info| {
            info.declaration_site
                .as_ref()
                .is_some_and(|site| branch.contains_pointer_in_body(site))
        })
}

/// The implicit instance passed to a creation or superclass constructor
/// (Lower.visitNewClass/visitApply): a body class takes its exact accessible
/// lexical owner, a member class the nearest instance of its enclosing type
/// or a subclass. A super call cannot use the instance under construction.
fn enclosing_creation_receiver<'db>(
    cx: &SemanticContext<'db>,
    chain: &[TypeId<'db>],
    enclosing_instances: &FxHashMap<TypeId<'db>, TypeId<'db>>,
    supertypes: &mut FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>>,
    created: TypeId<'db>,
    skip_receiver: bool,
) -> Option<usize> {
    let db = cx.db();
    let body_class = vlie_hir_queries::is_local_or_anonymous(db, created);
    let target = if body_class {
        enclosing_instances.get(&created).copied()
    } else {
        vlie_declaration_index::enclosing_instance_class_in(db, cx.view(), created)
    }?;
    chain
        .iter()
        .enumerate()
        .skip(usize::from(skip_receiver))
        .find_map(|(index, &class)| {
            (class == target
                || (!body_class
                    && supertypes
                        .entry(class)
                        .or_insert_with(|| supertype_closure(cx, class))
                        .contains(&target)))
            .then_some(index)
        })
}

/// The visibility of a resolved instance field or method.
fn instance_member_visibility<'db>(
    cx: &SemanticContext<'db>,
    member: &MemberId<'db>,
) -> Option<vlie_item_tree::Visibility> {
    let db = cx.db();
    let (visibility, modifiers) =
        if let Some(items) = vlie_hir_queries::local_or_anon_members(db, member.owner) {
            match items.get(member.index as usize)? {
                vlie_item_tree::MemberItem::Field(field) => (field.visibility, field.modifiers),
                vlie_item_tree::MemberItem::Method(method) => (method.visibility, method.modifiers),
                _ => return None,
            }
        } else {
            let m = cx.type_decl(member.owner).member(db, member.index)?;
            (m.visibility, m.modifiers)
        };
    (!modifiers.contains(vlie_item_tree::Modifiers::STATIC)).then_some(visibility)
}

/// Whether the selected member's visibility allows `class` to inherit it
/// (Lower.makeOwnerThis, Symbol.isMemberOf, JLS 8.2). Package access must
/// survive every inheritance step. The member-closure lookup also tests
/// field hiding.
fn member_inherits<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
    visibility: vlie_item_tree::Visibility,
    supertypes: &mut FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>>,
) -> bool {
    if class == owner {
        return true;
    }
    if visibility == vlie_item_tree::Visibility::Private {
        return false;
    }
    if !supertypes
        .entry(class)
        .or_insert_with(|| supertype_closure(cx, class))
        .contains(&owner)
    {
        return false;
    }
    if visibility != vlie_item_tree::Visibility::PackagePrivate {
        return true;
    }
    let db = cx.db();
    let package_of = |class: TypeId<'db>| {
        vlie_hir_queries::declaring_body(db, class)
            .and_then(|(func, _)| {
                vlie_name_resolution::enclosing_type_ids(db, func)
                    .first()
                    .copied()
            })
            .unwrap_or(class)
            .fqn_ref(db)
            .package
            .as_str()
    };
    let package = package_of(owner);
    let mut pending = vec![class];
    let mut seen = FxHashSet::default();
    while let Some(class) = pending.pop() {
        if !seen.insert(class) || package_of(class) != package {
            continue;
        }
        if class == owner {
            return true;
        }
        pending.extend(vlie_inference_bodies::direct_supertypes(
            db,
            cx.view(),
            class,
        ));
    }
    false
}

/// The class the member `func` is a body of, including body classes.
pub(super) fn owner_of<'db>(
    cx: &SemanticContext<'db>,
    func: FunctionLoc<'db>,
) -> Option<TypeId<'db>> {
    let db = cx.db();
    vlie_hir_queries::inner_class_type_id(db, func).or_else(|| {
        vlie_name_resolution::enclosing_type_ids(db, func)
            .first()
            .copied()
    })
}

/// The member of its class the body `func` belongs to.
fn member_of<'db>(
    cx: &SemanticContext<'db>,
    func: FunctionLoc<'db>,
) -> Option<vlie_item_tree::MemberItem> {
    let db = cx.db();
    if func.inner_step(db).is_some() {
        return vlie_hir_queries::inner_member_item(db, func);
    }
    let sf = db.lookup_file(func.file(db))?;
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    func.class_member(db, tree).cloned()
}

pub(super) fn is_constructor<'db>(cx: &SemanticContext<'db>, func: FunctionLoc<'db>) -> bool {
    vlie_hir_queries::is_default_constructor(cx.db(), func)
        || matches!(
            member_of(cx, func),
            Some(vlie_item_tree::MemberItem::Constructor(_))
        )
}

/// Whether the member whose body `func` is is static, a static method,
/// initializer or field, where no enclosing instance exists.
pub(super) fn is_static_member<'db>(cx: &SemanticContext<'db>, func: FunctionLoc<'db>) -> bool {
    let db = cx.db();
    if func.inner_step(db).is_some() {
        return vlie_hir_queries::is_static_inner_member(db, func)
            || vlie_hir_queries::anonymous_method_item(db, func)
                .is_some_and(|m| m.modifiers.contains(vlie_item_tree::Modifiers::STATIC));
    }
    match member_of(cx, func) {
        Some(vlie_item_tree::MemberItem::Method(m)) => {
            m.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
        }
        Some(vlie_item_tree::MemberItem::Field(f)) => {
            f.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
        }
        Some(vlie_item_tree::MemberItem::Initializer(i)) => i.is_static,
        Some(vlie_item_tree::MemberItem::Constructor(_)) => false,
        // Only a default constructor supplies an instance without a member item.
        _ => !vlie_hir_queries::is_default_constructor(db, func),
    }
}
