// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a processor plugin's facts change in Java inference (ADR-0687).
//!
//! A plugin standing in for an annotation processor states facts about one
//! class, which `vlie_extension_declarations::extensions::java_declarations` keeps beside the
//! class's declarations with their types as written. This module resolves
//! them in the scope of the code under inference and answers the three
//! questions Java inference asks: whether a local's written type asks for
//! its initializer's type (REQ-1471), what a body may throw besides its
//! `throws` clause (REQ-1472), and which static methods serve as instance
//! methods of a receiver (REQ-1473). Kotlin never runs a Java processor, so
//! only Java inference calls it.

use vlie_declaration_types::ItemLoc;
use vlie_extension_declarations::extensions::{ClassFact, LocalKind, java_declarations};
use vlie_item_tree::TypeRef;
use vlie_salsa::TypeId;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::{InferenceContext, resolve_type_ref_impl};

/// The class enclosing the one at `loc`, or `None` for a top-level class.
fn parent(loc: &ItemLoc) -> Option<ItemLoc> {
    let (_, outer) = loc.nesting.split_last()?;
    Some(ItemLoc {
        top_level: loc.top_level,
        nesting: outer.into(),
    })
}

/// The base class of `ty`, or `None` for a type that names none.
fn base<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

/// The class a dotted qualified name names, from the code under inference.
fn class_named<'db>(ctx: &InferenceContext<'db>, qualified: &str) -> Option<TypeId<'db>> {
    let mut segments: Vec<vlie_item_tree::Name> = qualified
        .split('.')
        .map(vlie_item_tree::Name::new)
        .collect();
    let name = segments.pop()?;
    let tr = TypeRef::named(segments, name);
    base(ctx.db, resolve_type_ref_impl(ctx.db, ctx.fim(), &tr))
}

/// How a local declared with `written` takes its type from its initializer
/// because an enabled plugin names the type `written` resolves to, such as
/// Lombok's `val`, or `None` when it doesn't (REQ-1471). `at` is where the
/// declaration stands, which decides the local classes in scope (JLS 6.3).
pub fn inferred_local(
    ctx: &InferenceContext<'_>,
    written: &TypeRef,
    at: Option<rowan::TextSize>,
) -> Option<LocalKind> {
    let TypeRef::Named { type_args, .. } = written.unannotated() else {
        return None;
    };
    if !type_args.is_empty() {
        return None;
    }
    let file = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    let locals = vlie_extension_declarations::extensions::extension_local_types(ctx.db, file);
    if locals.is_empty() {
        return None;
    }
    let resolved = base(
        ctx.db,
        vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, written, at),
    )?;
    locals
        .iter()
        .find(|(name, _)| class_named(ctx, name) == Some(resolved))
        .map(|(_, kind)| *kind)
}

/// The facts plugins stated about the class whose member is under
/// inference.
fn own_class_facts<'a>(
    ctx: &'a InferenceContext<'_>,
) -> Option<(
    &'a vlie_extension_declarations::extensions::JavaDeclarations,
    ItemLoc,
)> {
    let file = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    Some((
        java_declarations(ctx.db, file),
        ctx.func.item_loc(ctx.db)?.clone(),
    ))
}

/// What the body under inference may throw beyond its `throws` clause,
/// because a plugin exempts it, `@SneakyThrows` style: `Some(types)` with
/// `Throwable` standing for "every checked exception" (REQ-1472), `None`
/// when no plugin exempts it. A named class's member is exempt by its
/// plugin's `sneaky_throws` fact, and a member of an anonymous or local
/// class, which no plugin reads, by an annotation a plugin registers.
pub fn sneaky_throws<'db>(ctx: &InferenceContext<'db>) -> Option<Vec<TypeId<'db>>> {
    if ctx.func.inner_step(ctx.db).is_some() {
        return local_or_anon_sneaky_throws(ctx);
    }
    let (decls, loc) = own_class_facts(ctx)?;
    let slot = ctx.func.member(ctx.db)?;
    let types = decls.facts_of(&loc).find_map(|fact| match fact {
        ClassFact::SneakyThrows { slot: s, types } if *s == slot => Some(types),
        _ => None,
    })?;
    if types.is_empty() {
        return Some(
            class_named(ctx, "java.lang.Throwable")
                .into_iter()
                .collect(),
        );
    }
    Some(
        types
            .iter()
            .filter_map(|t| base(ctx.db, resolve_in_declaring_file(ctx, t)))
            .collect(),
    )
}

/// What a method of an anonymous or local class may throw beyond its
/// `throws` clause because it carries an annotation an enabled plugin
/// registers in `sneaky_throws_annotations`, Lombok's `@SneakyThrows`: no
/// plugin reads such a class, so no `sneaky_throws` fact reaches it. The
/// annotation's name means what it means to a plugin (`WrittenNames`).
fn local_or_anon_sneaky_throws<'db>(ctx: &InferenceContext<'db>) -> Option<Vec<TypeId<'db>>> {
    let file = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    let registered =
        vlie_extension_declarations::extensions::extension_sneaky_throws_annotations(ctx.db, file);
    if registered.is_empty() {
        return None;
    }
    let method = vlie_hir_queries::anonymous_method_item(ctx.db, ctx.func)?;
    if method.annotations.is_empty() {
        return None;
    }
    let names = vlie_extension_declarations::extensions::WrittenNames::new(ctx.db, file);
    let sneaky = method.annotations.iter().find(|ann| {
        // The item tree keeps a qualified name's qualifier apart from its
        // last name, `lombok` and `SneakyThrows` of `@lombok.SneakyThrows`.
        let written: Vec<&str> = ann
            .qualifier
            .iter()
            .flatten()
            .chain(std::iter::once(&ann.name))
            .map(|n| n.as_str())
            .collect();
        names
            .meaning(&written)
            .is_some_and(|q| registered.contains(&q))
    })?;
    // `@SneakyThrows(X.class)` and `@SneakyThrows({X.class, Y.class})` alike:
    // the item tree records a single class literal on the argument and an
    // array initializer's on each of its elements. Check whether any class
    // literal was written before resolving so `@SneakyThrows(UnknownEx.class)`
    // does not widen to `Throwable`.
    let mut written_literals = false;
    let mut out = Vec::new();
    for arg in &sneaky.arguments {
        for elem in arg.elements.as_deref().unwrap_or(std::slice::from_ref(arg)) {
            let Some((last, qual)) = elem.class_literal.as_deref().and_then(|p| p.split_last())
            else {
                continue;
            };
            written_literals = true;
            let tr = vlie_item_tree::TypeRef::named(qual, last.clone());
            if let Some(tid) = base(ctx.db, resolve_in_declaring_file(ctx, &tr)) {
                out.push(tid);
            }
        }
    }
    if !written_literals {
        out.extend(class_named(ctx, "java.lang.Throwable"));
    }
    Some(out)
}

/// `written`, a type a plugin wrote for the class under inference, resolved
/// in that class's file and enclosing/body scope.
fn resolve_in_declaring_file<'db>(ctx: &InferenceContext<'db>, written: &TypeRef) -> Type<'db> {
    vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, written, None)
}

/// When an extension class's method is tried for a call: before the
/// receiver's own methods, for a plugin that suppresses them, or after they
/// admit nothing (REQ-1499).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExtensionPass {
    BeforeBase,
    AfterBase,
}

/// The type of `receiver.method_name(args)` as a call of a public static
/// method of an extension class with the receiver as its first argument, or
/// `None` when no extension class of `pass` has one that applies cleanly
/// (REQ-1473, REQ-1499). The classes are tried innermost enclosing class
/// first, each in the order the plugin lists them; a class whose method
/// doesn't apply, or isn't public and static, leaves no report behind.
pub fn extension_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: vlie_hir_queries::ExprId<'db>,
    receiver: vlie_hir_queries::ExprId<'db>,
    method_name: &str,
    args: &[vlie_hir_queries::ExprId<'db>],
    type_args: &[TypeRef],
    pass: ExtensionPass,
) -> Option<vlie_type_model::InferTy<'db>> {
    let classes: Vec<TypeId<'db>> = extension_classes(ctx)
        .into_iter()
        .filter(|(_, suppress)| *suppress == (pass == ExtensionPass::BeforeBase))
        .map(|(class, _)| class)
        .filter(|class| has_public_static(ctx, *class, method_name))
        .collect();
    if classes.is_empty() {
        return None;
    }
    let ext_args: Vec<_> = std::iter::once(receiver)
        .chain(args.iter().copied())
        .collect();
    let ext_arg_tys: Vec<_> = ext_args.iter().map(|a| ctx.expr_ty(*a)).collect();
    classes.into_iter().find_map(|class| {
        let before = ctx.in_progress.diagnostics.len();
        let before_deferred = ctx.deferred_lambdas.len();
        let prev_functional: Vec<_> = ext_args
            .iter()
            .map(|&arg| (arg, ctx.functional_targets.get(&arg).copied()))
            .collect();
        let result = crate::invocation_attribution::lookup_method_in_type::<Walk>(
            ctx,
            &vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall {
                expr_id,
                method_name,
                args: &ext_args,
                arg_tys: &ext_arg_tys,
                type_args,
                pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
            },
            class,
            &[],
            None,
        );
        let chosen = ctx
            .in_progress
            .call_resolutions
            .get(expr_id)
            .copied()
            .flatten();
        let clean = ctx.in_progress.diagnostics.len() == before
            && chosen.is_some_and(|(owner, index)| is_public_static(ctx, owner, index));
        if result.is_some() && clean {
            return result;
        }
        ctx.in_progress.diagnostics.truncate(before);
        ctx.in_progress.call_resolutions.insert(expr_id, None);
        ctx.in_progress.invocations.remove(&expr_id);
        ctx.in_progress.method_type_args.remove(&expr_id);
        ctx.in_progress.call_candidates.remove(&expr_id);
        ctx.in_progress.refused_call_candidates.remove(&expr_id);
        for (arg, prev) in prev_functional {
            match prev {
                Some(ty) => {
                    ctx.functional_targets.insert(arg, ty);
                }
                None => {
                    ctx.functional_targets.remove(&arg);
                }
            }
        }
        ctx.deferred_lambdas.truncate(before_deferred);
        None
    })
}

/// Whether the member at `index` of `owner` is a public static method.
fn is_public_static(ctx: &InferenceContext<'_>, owner: TypeId<'_>, index: u32) -> bool {
    vlie_declaration_index::type_decl(ctx.db, owner)
        .member(ctx.db, index)
        .is_some_and(|m| {
            matches!(
                m.kind,
                vlie_declaration_types::MemberDeclKind::Method { .. }
            ) && m.visibility == vlie_item_tree::Visibility::Public
                && m.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
        })
}

/// Whether `class` declares a public static method named `name`, the only
/// kind an extension class lends (REQ-1499); the call's receiver argument
/// leaves one without parameters inapplicable.
fn has_public_static(ctx: &InferenceContext<'_>, class: TypeId<'_>, name: &str) -> bool {
    vlie_declaration_index::type_decl(ctx.db, class)
        .members(ctx.db)
        .iter()
        .any(|m| {
            m.name.as_str() == name
                && matches!(
                    &m.kind,
                    vlie_declaration_types::MemberDeclKind::Method { .. }
                )
                && m.visibility == vlie_item_tree::Visibility::Public
                && m.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
        })
}

/// The type of `method_name(args)` called on an instance of `owner`, whose
/// own methods have none of the name, as a call of a method `owner` gains
/// from a delegate field, Lombok's `@Delegate`, or `None` when no delegate
/// gives one of the name (REQ-1474, REQ-1495). The call is looked up on the
/// delegate's type with the methods the class doesn't gain left out, the
/// excluded types' among them, so an excluded overload leaves the others to
/// apply or not as javac's lookup in the class finds them.
pub fn delegated_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: vlie_hir_queries::ExprId<'db>,
    owner: TypeId<'db>,
    method_name: &str,
    args: &[vlie_hir_queries::ExprId<'db>],
    type_args: &[TypeRef],
) -> Option<vlie_type_model::InferTy<'db>> {
    let from = ctx.func.file(ctx.db);
    let delegates: Vec<_> = vlie_type_overrides::delegates::delegates(ctx.db, from, owner)
        .into_iter()
        .filter(|d| d.methods.iter().any(|m| m.name.as_str() == method_name))
        .collect();
    if delegates.is_empty() {
        return None;
    }
    let arg_tys: Vec<_> = args.iter().map(|a| ctx.expr_ty(*a)).collect();
    delegates.into_iter().find_map(|delegate| {
        let TypeKind::Applied {
            base, args: targs, ..
        } = delegate.ty.kind(ctx.db)
        else {
            return None;
        };
        let (base, targs) = (*base, targs.clone());
        let previous_hidden = std::mem::replace(
            &mut ctx.hidden_members,
            delegate.hidden(ctx.db, from, method_name),
        );
        let result = crate::invocation_attribution::lookup_method_in_type::<Walk>(
            ctx,
            &vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall {
                expr_id,
                method_name,
                args,
                arg_tys: &arg_tys,
                type_args,
                pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
            },
            base,
            &targs,
            Some(delegate.ty),
        )
        .map(|result| {
            // Selection is diagnosed as for a call on the delegate's type,
            // the methods the class doesn't gain still left out.
            let call =
                vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall {
                    expr_id,
                    method_name,
                    args,
                    arg_tys: &arg_tys,
                    type_args,
                    pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
                };
            crate::invocation_attribution::finish_receiver_call::<Walk>(
                ctx,
                &call,
                delegate.ty,
                result,
            )
        });
        ctx.hidden_members = previous_hidden;
        result
    })
}

/// The type of the unqualified call `method_name(args)` as a call of a
/// method of a helper class, or `None` when none is in reach: a local class
/// carrying an annotation an enabled plugin registers as a helper, Lombok's
/// `@Helper`, declared before the call in a block that holds it, at any
/// depth and through lambdas and anonymous or local class bodies, whose
/// methods have one of the name (REQ-1494). The latest such class before the
/// call wins, and a helper's method is called whatever the enclosing classes
/// declare, as Lombok rewrites the call.
pub fn helper_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: vlie_hir_queries::ExprId<'db>,
    method_name: &str,
    args: &[vlie_hir_queries::ExprId<'db>],
    type_args: &[TypeRef],
) -> Option<vlie_type_model::InferTy<'db>> {
    let file = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    let helpers = vlie_extension_declarations::extensions::extension_helpers(ctx.db, file);
    if helpers.is_empty() {
        return None;
    }
    let call = ctx.expr_range(expr_id);
    if call.is_empty() {
        return None;
    }
    // Read only once a local class with a method of the name is in reach.
    let names = std::cell::OnceCell::new();
    let names = || {
        names.get_or_init(|| {
            vlie_extension_declarations::extensions::WrittenNames::new(ctx.db, file)
        })
    };
    let mut best: Option<(u32, TypeId<'db>)> = None;
    let mut func = Some(ctx.func);
    while let Some(f) = func {
        let call = call + vlie_hir_queries::body_offset_in_ancestor(ctx.db, ctx.func, f)?;
        let (body, sites) = if f == ctx.func {
            (ctx.bwsm.clone(), std::sync::Arc::clone(ctx.sites()))
        } else {
            (
                vlie_hir_queries::function_body(ctx.db, f),
                vlie_hir_queries::body_sites(ctx.db, f),
            )
        };
        for (index, class) in body.body.local_classes.iter().enumerate() {
            if class.parent_local_index.is_some()
                || class.parent_anonymous_index.is_some()
                || !class.methods.iter().any(|m| m.name.as_str() == method_name)
            {
                continue;
            }
            let Some(site) = sites.java().local_class(index) else {
                continue;
            };
            let declared = site.declared_in_body();
            let in_block = site
                .block_in_body()
                .is_some_and(|block| block.contains_range(call));
            if declared.end() > call.start() || !in_block {
                continue;
            }
            let is_helper = site.annotations.iter().any(|written| {
                let written: Vec<&str> = written.iter().map(smol_str::SmolStr::as_str).collect();
                names()
                    .meaning(&written)
                    .is_some_and(|q| helpers.contains(&q))
            });
            let start = u32::from(declared.start());
            if !is_helper || best.is_some_and(|(at, _)| at > start) {
                continue;
            }
            if let Some(tid) =
                vlie_hir_queries::local_class_type_id(ctx.db, &body.body, f, index as u32)
            {
                best = Some((start, tid));
            }
        }
        if best.is_some() {
            break;
        }
        func = f
            .inner_step(ctx.db)
            .is_some()
            .then(|| vlie_hir_queries::declaring_function(ctx.db, f));
    }
    let (_, helper) = best?;
    let arg_tys: Vec<_> = args.iter().map(|a| ctx.expr_ty(*a)).collect();
    crate::invocation_attribution::lookup_method_in_type::<Walk>(
        ctx,
        &vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall {
            expr_id,
            method_name,
            args,
            arg_tys: &arg_tys,
            type_args,
            pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
        },
        helper,
        &[],
        None,
    )
}

/// The class whose methods an unqualified call in the body under inference
/// reaches through `this` when no enclosing class declares one of the name
/// but its own class gains one from a delegate field (REQ-1495): the
/// innermost enclosing named class with such a delegate.
pub fn delegating_enclosing_class<'db>(
    ctx: &InferenceContext<'db>,
    method_name: &str,
) -> Option<TypeId<'db>> {
    let from = ctx.func.file(ctx.db);
    let file = ctx.db.lookup_file(from)?;
    let tree = ctx.declarations(file);
    let mut at = ctx.func.item_loc(ctx.db).cloned();
    while let Some(loc) = at {
        let fqn = vlie_declaration_index::compute_fqn(from, tree, &loc);
        if !fqn.class_path.is_empty() {
            let class = TypeId::new(ctx.db, vlie_salsa::DeclOrigin::Source(from), fqn);
            if vlie_type_overrides::delegates::delegated_methods(ctx.db, from, class)
                .iter()
                .any(|m| m.name.as_str() == method_name)
            {
                return Some(class);
            }
        }
        at = parent(&loc);
    }
    None
}

/// The classes whose public static methods serve as instance methods in the
/// body under inference, innermost enclosing class first, each with whether
/// it comes before the receiver's own methods (REQ-1473, REQ-1499).
fn extension_classes<'db>(ctx: &InferenceContext<'db>) -> Vec<(TypeId<'db>, bool)> {
    let Some((decls, loc)) = own_class_facts(ctx) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut at = Some(loc);
    while let Some(loc) = at {
        for fact in decls.facts_of(&loc) {
            if let ClassFact::ExtensionMethods {
                types,
                suppress_base_methods,
            } = fact
            {
                out.extend(
                    types
                        .iter()
                        .filter_map(|t| base(ctx.db, resolve_in_declaring_file(ctx, t)))
                        .map(|class| (class, *suppress_base_methods)),
                );
            }
        }
        at = parent(&loc);
    }
    out
}
