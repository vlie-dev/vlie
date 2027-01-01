// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin expressions whose type comes from a function or property
//! with an omitted type.
//!
//! The implicit-return graph decides which of those types depend on a
//! cycle. K10001 reports at each expression that reads such a type, as
//! kotlinc's `RECURSION_IN_IMPLICIT_TYPES` does: a call, an operator that
//! stands for one, a callable reference, a property read, and a read or call
//! of a local that holds one of them. This pass runs after name resolution
//! for the body is complete, so the results are independent of walk order.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::Language;
use vlie_hir_queries::{BindingId, Body, Expr, ExprId, FunctionLoc, ImplicitReturnRead, Pat, Stmt};
use vlie_item_tree::{Item, MemberItem};
use vlie_name_resolution::{ConventionName, Namespace, ResolvedName};
use vlie_salsa::{DeclOrigin, TypeId};

use vlie_inference_context::context::InferenceContext;

/// Record the function or property body that gives each Kotlin expression
/// its type when it reads an implicit type.
pub fn record_implicit_return_calls(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language == Language::Java {
        return;
    }
    let calls: Vec<(ExprId<'_>, (TypeId<'_>, u32))> = ctx
        .in_progress
        .call_resolutions
        .iter()
        .filter_map(|(call, resolved)| Some((call, (*resolved)?)))
        .chain(
            ctx.invoked_operators
                .iter()
                .map(|(&call, &invoke)| (call, invoke)),
        )
        .collect();
    // The call a `?.` guards is lowered without a source node of its own,
    // so the whole safe call stands for it.
    let safe_calls: FxHashMap<ExprId<'_>, ExprId<'_>> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::SafeCall { call, .. } => Some((*call, id)),
            _ => None,
        })
        .collect();
    // `a[i] += e` and `x += e` read their target to resolve an operator on
    // it, which kotlinc reports nothing for.
    let compound_targets: FxHashSet<ExprId<'_>> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, expr)| match expr {
            Expr::CompoundAssign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    for (call, (owner, member_index)) in calls {
        if !compound_targets.contains(&call)
            && let Some(callee) = implicit_return_callee(ctx, owner, member_index)
        {
            let site = safe_calls.get(&call).copied().unwrap_or(call);
            ctx.implicit_return_calls.insert(site, read_of(callee));
        }
    }
    let references = record_references(ctx);
    record_property_reads(ctx, &safe_calls, &compound_targets);
    record_local_values(ctx, &safe_calls, &compound_targets, references);
}

/// Record references that read the inferred type of a source property.
fn record_property_reads<'db>(
    ctx: &mut InferenceContext<'db>,
    safe_calls: &FxHashMap<ExprId<'db>, ExprId<'db>>,
    compound_targets: &FxHashSet<ExprId<'db>>,
) {
    let reads = ctx
        .in_progress
        .path_resolutions
        .iter()
        .filter_map(|(expr, resolved)| match resolved {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => Some((expr, (*owner, *member_index))),
            _ => None,
        })
        .chain(
            ctx.in_progress
                .field_resolutions
                .iter()
                .filter_map(|(expr, resolved)| Some((expr, (*resolved)?))),
        );
    let reads: Vec<_> = reads
        .filter(|(expr, _)| !ctx.is_assignment_target(*expr) && !compound_targets.contains(expr))
        .filter_map(|(expr, (owner, index))| {
            let (file, loc, index, property) =
                vlie_inference_overload_applicability::source_extension_property::source_property(
                    ctx, owner, index,
                )?;
            if vlie_inference_member_attribution::property_cycles::read_type_ref(
                ctx,
                Some(owner),
                file.file_id(ctx.db),
                property,
            )
            .is_some()
            {
                return None;
            }
            let function =
                vlie_inference_type_attribution::property_typing_body::declared_typing_body(
                    ctx, file, &loc, index, property,
                )?;
            let site = safe_calls.get(&expr).copied().unwrap_or(expr);
            let smart_cast = ctx.smart_cast_reads.contains(&expr);
            Some((
                site,
                ImplicitReturnRead {
                    function,
                    smart_cast,
                },
            ))
        })
        .collect();
    ctx.implicit_return_calls.extend(reads);
}

/// The record of an expression that `function` types itself.
fn read_of(function: FunctionLoc<'_>) -> ImplicitReturnRead<'_> {
    ImplicitReturnRead {
        function,
        smart_cast: false,
    }
}

/// Record each callable reference to a function with an omitted return type:
/// the reference's function type names that type, so it is an edge of the
/// implicit-return graph even where nothing calls the reference. Returns the
/// recorded references.
fn record_references<'db>(ctx: &mut InferenceContext<'db>) -> FxHashSet<ExprId<'db>> {
    let resolved: Vec<(ExprId<'db>, (TypeId<'db>, u32))> = ctx
        .in_progress
        .method_ref_resolutions
        .iter()
        .filter_map(|(reference, resolved)| Some((reference, (*resolved)?)))
        .collect();
    let mut references = FxHashSet::default();
    for (reference, (owner, member_index)) in resolved {
        if let Some(callee) = implicit_return_callee(ctx, owner, member_index) {
            ctx.record_implicit_return(callee);
            ctx.implicit_return_calls.insert(reference, read_of(callee));
            references.insert(reference);
        }
    }
    references
}

/// What a local with no declared type takes its type from.
#[derive(Copy, Clone)]
enum LocalValue<'db> {
    /// The value of this expression, its initializer.
    Of(ExprId<'db>),
    /// A function whose result is this expression: a local `fun` or a `fun`
    /// expression with an expression body and no return type, or a lambda.
    FunctionReturning(ExprId<'db>),
}

/// How an expression uses a local or a function value.
#[derive(Copy, Clone)]
enum Use<'db> {
    /// It reads the local, as a value, an assignment's target or a callable
    /// reference to a local `fun`.
    Read(BindingId<'db>),
    /// It calls the local, `f()`.
    Call(BindingId<'db>),
    /// It calls a function value through its `invoke`, `f.invoke()`.
    Invoke(ExprId<'db>),
}

/// Record each read of a local whose value is a recorded expression, and
/// each call of a function value whose result is one, with that expression's
/// callee. A local is no declaration of the implicit-return graph, so its
/// type depends on a cycle exactly when the expression that gives it does.
/// `functions` holds the recorded expressions whose value is a function.
fn record_local_values<'db>(
    ctx: &mut InferenceContext<'db>,
    safe_calls: &FxHashMap<ExprId<'db>, ExprId<'db>>,
    compound_targets: &FxHashSet<ExprId<'db>>,
    mut functions: FxHashSet<ExprId<'db>>,
) {
    let locals = local_values(ctx, safe_calls);
    if locals.is_empty() && functions.is_empty() {
        return;
    }
    let uses = local_uses(ctx, &locals, compound_targets);
    // A local can give another its type, so repeat until none is new.
    let mut changed = true;
    while changed {
        ctx.db.unwind_if_revision_cancelled();
        changed = false;
        for &(site, used) in &uses {
            if ctx.implicit_return_calls.contains_key(&site) {
                continue;
            }
            // The expression whose type the use has, and whether the used
            // value is a function.
            let (source, function) = match used {
                Use::Read(local) | Use::Call(local) => match locals[&local] {
                    LocalValue::Of(value) => (value, functions.contains(&value)),
                    LocalValue::FunctionReturning(result) => (result, true),
                },
                Use::Invoke(value) => (value, functions.contains(&value)),
            };
            let reads = matches!(used, Use::Read(_));
            // A poisoned value that is no function has no `invoke` to call.
            if !reads && !function {
                continue;
            }
            let Some(&read) = ctx.implicit_return_calls.get(&source) else {
                continue;
            };
            // A local that holds a smart cast's value has its type.
            let smart_cast = reads && (read.smart_cast || ctx.smart_cast_reads.contains(&site));
            ctx.implicit_return_calls
                .insert(site, ImplicitReturnRead { smart_cast, ..read });
            if reads && function {
                functions.insert(site);
            }
            changed = true;
        }
    }
}

/// Each local of the body whose type its initializer gives it, with what it
/// takes that type from.
fn local_values<'db>(
    ctx: &InferenceContext<'db>,
    safe_calls: &FxHashMap<ExprId<'db>, ExprId<'db>>,
) -> FxHashMap<BindingId<'db>, LocalValue<'db>> {
    let body = &ctx.bwsm.body;
    body.stmts
        .iter()
        .filter_map(|(_, stmt)| {
            let Stmt::Let {
                pat,
                type_ref: None,
                initializer: Some(initializer),
                delegate: None,
                ..
            } = stmt
            else {
                return None;
            };
            let Pat::Bind { binding, .. } = &body.pats[*pat] else {
                return None;
            };
            let Expr::Lambda {
                body: function_body,
                ..
            } = &body.exprs[*initializer]
            else {
                return Some((*binding, LocalValue::Of(*initializer)));
            };
            let mut result = if ctx.bwsm.source_map.has_implicit_return(initializer) {
                *function_body
            } else if ctx.bwsm.is_function_expression(*initializer) {
                // Its return type is declared, or `Unit`.
                return None;
            } else {
                block_value(body, *function_body)?
            };
            while let Some(next) = block_value(body, result) {
                result = next;
            }
            let result = safe_calls.get(&result).copied().unwrap_or(result);
            Some((*binding, LocalValue::FunctionReturning(result)))
        })
        .collect()
}

/// Each expression of the body that uses one of `locals`, or calls the
/// `invoke` of a value.
fn local_uses<'db>(
    ctx: &InferenceContext<'db>,
    locals: &FxHashMap<BindingId<'db>, LocalValue<'db>>,
    compound_targets: &FxHashSet<ExprId<'db>>,
) -> Vec<(ExprId<'db>, Use<'db>)> {
    let body = &ctx.bwsm.body;
    let local_names: FxHashSet<&str> = locals
        .keys()
        .map(|&binding| body.bindings[binding].name.as_str())
        .collect();
    let local = |names: &[ResolvedName<'db>]| match names.first() {
        Some(ResolvedName::Local(binding)) if locals.contains_key(binding) => Some(*binding),
        _ => None,
    };
    body.exprs
        .iter()
        .filter_map(|(id, expr)| {
            let used = match expr {
                Expr::Path(_) if !compound_targets.contains(&id) => {
                    let binding = ctx.resolve_local(id)?;
                    locals
                        .contains_key(&binding)
                        .then_some(Use::Read(binding))?
                }
                Expr::LocalRef(binding) if locals.contains_key(binding) => Use::Read(*binding),
                Expr::MethodRef {
                    receiver: None,
                    type_ref: None,
                    method_name,
                    ..
                } => {
                    if !local_names.contains(method_name.as_str()) {
                        return None;
                    }
                    Use::Read(local(
                        &vlie_inference_expression_disambiguation::callable_ref_mod::referenced_names(
                            ctx,
                            id,
                            method_name,
                        ),
                    )?)
                }
                Expr::Call {
                    receiver: None,
                    method_name,
                    ..
                } => {
                    if !local_names.contains(method_name.as_str()) {
                        return None;
                    }
                    let scope = ctx.bwsm.scopes.expr_scopes.get(&id).copied()?;
                    let found = vlie_name_resolution::resolve_name_in_body(
                        ctx.db,
                        ctx.fim(),
                        ctx.func,
                        &ctx.bwsm,
                        scope,
                        method_name,
                        Namespace::Value,
                        &ctx.resolution_facts(),
                    );
                    Use::Call(local(&found)?)
                }
                Expr::Call {
                    receiver: Some(value),
                    method_name,
                    ..
                } if method_name == ConventionName::Invoke.as_str() => Use::Invoke(*value),
                _ => return None,
            };
            Some((id, used))
        })
        .collect()
}

/// The expression whose value the block `block` has: its tail, or its last
/// statement when that is an expression. `None` for an expression that is
/// no block, or a block with no value.
pub fn block_value<'db>(body: &Body<'db>, block: ExprId<'db>) -> Option<ExprId<'db>> {
    let Expr::Block { stmts, tail, .. } = &body.exprs[block] else {
        return None;
    };
    tail.or_else(|| match stmts.last().map(|stmt| &body.stmts[*stmt]) {
        Some(Stmt::Expr(expr)) => Some(*expr),
        _ => None,
    })
}

/// The Kotlin function the member at `member_index` of `owner` is, when it is
/// declared in source with an expression body and no return type.
fn implicit_return_callee<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<FunctionLoc<'db>> {
    // A function of an object expression or local class, a body of this
    // file's.
    if vlie_hir_queries::is_local_or_anonymous(ctx.db, owner) {
        let m = vlie_hir_queries::local_or_anon_member_method(ctx.db, owner, member_index)?;
        return (m.return_type.is_none() && m.has_expression_body)
            .then(|| vlie_hir_queries::inner_member_function(ctx.db, owner, member_index))
            .flatten();
    }
    let DeclOrigin::Source(file_id) = owner.origin(ctx.db) else {
        return None;
    };
    let sf = ctx.db.lookup_file(file_id)?;
    if sf.language(ctx.db) == Language::Java {
        return None;
    }
    let tree = ctx.declarations(sf);
    if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
        return match tree.items.get(member_index as usize)? {
            Item::Function(f) if f.return_type.is_none() && f.has_expression_body => {
                Some(FunctionLoc::of_member(
                    ctx.db,
                    file_id,
                    vlie_declaration_types::ItemLoc::top_level(member_index),
                    0,
                ))
            }
            _ => None,
        };
    }
    let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(ctx.db).class_path)?;
    let cls = vlie_declaration_index::navigate_class_item(tree, &loc)?;
    match cls.members.get(member_index as usize)? {
        MemberItem::Method(m) if m.return_type.is_none() && m.has_expression_body => {
            Some(ctx.declared_member_function(sf, &loc, member_index))
        }
        _ => None,
    }
}
