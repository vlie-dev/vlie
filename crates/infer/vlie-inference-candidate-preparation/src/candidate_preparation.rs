// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Prepares constructor, member and extension candidates and their type constraints.

use crate::candidate_diagnostics::ReceiverSelectionOps as _;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_overload_applicability::callable_reference_signatures::ReferenceSiteOps as _;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_name_resolution::{ConventionName, Namespace, ResolvedName, resolve_name_in_body};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_flow_facts::NarrowTarget;
use vlie_type_hierarchy::type_resolve::{
    resolve_classfile_type_ref, resolve_type_ref_with_type_params_for_reader,
};

use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_type_attribution::application_diagnostics::maybe_emit_platform_coercion;

/// The classes the declared bounds of the type variable `owner`'s `index`-th
/// name (`declared_bounds::type_param_bound_classes`).
use vlie_inference_context::state::DiamondSelection;
use vlie_inference_context::utils::owner_is_java;
use vlie_inference_context::utils::substitute_type_params;
use vlie_inference_context::utils::type_contains_any_postponed;
use vlie_inference_invocation_checks::receiver_and_constructor_selection::creation_constructors;
use vlie_inference_invocation_checks::receiver_and_constructor_selection::delegated_class_type;
use vlie_inference_overload_applicability::receiver_applicability::takes_receiver;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_constraints::receiver_call_constraints::capture_extension_receiver;
use vlie_inference_receiver_lookup::call_site::KotlinConstructorCandidates;
use vlie_inference_receiver_lookup::call_site::displayable_type_or_erased;
use vlie_inference_receiver_lookup::call_site::extension_receiver_matches;
use vlie_inference_receiver_lookup::call_site::instantiated_parameters;
use vlie_inference_receiver_lookup::call_site::report_unsettled_inference;
use vlie_inference_receiver_lookup::call_site::type_closure_declares_convention;
use vlie_inference_type_attribution::invocation_types::diamond_arg_types;
use vlie_inference_type_attribution::invocation_types::is_extension_function;
use vlie_inference_type_attribution::invocation_types::is_poly_argument;
use vlie_inference_type_attribution::invocation_types::is_unchecked_invocation;
use vlie_inference_type_attribution::invocation_types::members_are_known;
use vlie_inference_type_attribution::invocation_types::mentions_raw_class_type;
use vlie_inference_type_attribution::invocation_types::mentions_type_variable;

/// The value a call through a receiver calls.
pub struct CalledValue<'db> {
    pub ty: InferTy<'db>,
    /// Whether the value takes the receiver written before the dot, as
    /// `1.f(x)` does for `f: Int.(X) -> R`, so that it is no argument.
    pub takes_receiver: bool,
}

/// A wrong-receiver call may retain a uniquely selected error candidate.
pub enum ReceiverRecovery<'db> {
    Extension(Reached<'db>),
    FunctionValue(Type<'db>),
}

/// Whether applicability inference of a generic method, `pairs` its
/// `(parameter, argument)` pairs in `tp_owner`'s type variables, chooses a
/// type argument that meets its declared bound only by an unchecked
/// conversion (JLS 5.1.9), which makes the invocation unchecked: javac's
/// incorporation checks each instantiation against its bound with
/// `Types.isSubtypeUnchecked` and the invocation's `Warner`
/// (`Infer.IncorporationBinaryOpKind.IS_SUBTYPE`), so `Enum.valueOf(c, s)`
/// with `c` a `Class<U>`, `U extends Enum` raw, meets `T extends Enum<T>`
/// only unchecked. Only a parameterized bound can need the conversion, and
/// only an argument naming a raw type or a type variable can bring one, so
/// any other call costs no solve.
pub fn bound_met_only_unchecked<'db>(
    ctx: &InferenceContext<'db>,
    tp_owner: TypeId<'db>,
    pairs: Vec<(Type<'db>, Type<'db>)>,
    declared_bounds: &[Vec<Type<'db>>],
) -> bool {
    let db = ctx.db;
    let may_need = declared_bounds
        .iter()
        .flatten()
        .any(|b| matches!(b.kind(db), TypeKind::Applied { args, .. } if !args.is_empty()))
        && pairs.iter().any(|&(_, a)| {
            mentions_raw_class_type(db, ctx.view, a) || mentions_type_variable(db, a)
        });
    if !may_need {
        return false;
    }
    let sol = vlie_inference_overload_applicability::call_constraints::solve(
        ctx,
        &vlie_inference_overload_applicability::call_constraints::Problem {
            call: None,
            owner: tp_owner,
            declared_bounds: declared_bounds.to_vec(),
            pairs,
            return_target: None,
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: vlie_inference_constraints::CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    if sol.inconsistent {
        return false;
    }
    let solved = sol.types_or_error(db);
    sol.types.iter().zip(declared_bounds).any(|(ty, bounds)| {
        ty.is_some_and(|ty| {
            bounds.iter().any(|b| {
                let bound = substitute_type_params(ctx, tp_owner, *b, &solved);
                !bound.has_error(db)
                    && vlie_inference_type_attribution::application_diagnostics::unchecked_conversion(ctx, ty, bound)
            })
        })
    })
}

/// Whether a lambda input exposes a builder type parameter. K2 can
/// attribute a nominal parameter such as `Sink<T>` while `T` is still
/// open, just as it can attribute an extension receiver of that type.
/// A bare value parameter has no such known shape.
pub fn builder_input_occurs<'db>(
    ctx: &InferenceContext<'db>,
    target: Type<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> bool {
    let kotlin = !vlie_inference_context::utils::is_java(ctx);
    let exposes = |receiver: Option<Type<'db>>, params: &[Type<'db>]| {
        receiver.is_some_and(|ty| ty.mentions_type_param(ctx.db, owner, index))
            || (kotlin
                && params.iter().any(|ty| {
                    !matches!(ty.kind(ctx.db), TypeKind::TypeParam { .. })
                        && ty.mentions_type_param(ctx.db, owner, index)
                }))
    };
    match target.kind(ctx.db) {
        TypeKind::Function {
            receiver, params, ..
        } => exposes(*receiver, params),
        _ if kotlin => {
            vlie_inference_overload_applicability::functional_descriptors::function_type(
                target, ctx,
            )
            .is_some_and(|sam| exposes(sam.receiver, &sam.params))
        }
        _ => false,
    }
}

/// The call's own arguments that are lambda literals with a builder-shaped
/// input mentioning `type_param_index`, in argument order. This is a
/// purely structural read of the call's syntax — no body-driven solving
/// involved — used by
/// `resolve_generic_method` to decide whether a type parameter is a PCLA
/// postponed variable at all.
pub fn builder_lambda_args_for<'db>(
    ctx: &InferenceContext<'db>,
    type_param_index: u16,
    tp_owner: TypeId<'db>,
    param_types: &[Type<'db>],
    args: &[ExprId<'db>],
) -> Vec<ExprId<'db>> {
    param_types
        .iter()
        .zip(args.iter())
        .filter_map(|(pt, &a)| {
            let is_lambda_literal = matches!(ctx.bwsm.body.exprs[a], Expr::Lambda { .. });
            (is_lambda_literal && builder_input_occurs(ctx, *pt, tp_owner, type_param_index))
                .then_some(a)
        })
        .collect()
}

/// Checks each method reference argument of the completed invocation `call`
/// against the parameter the selected method, instantiated by the inferred
/// type arguments, gives it, as javac's check phase checks a deferred
/// reference against the instantiated formal (`DeferredAttr`'s `CHECK`
/// mode, JLS 15.12.2.6, 15.13.1): a reference typed against a provisional
/// target whose method takes none of the final function type's parameters
/// has no compile-time declaration. `each(R::over, 1)` for `<T> void
/// each(Consumer<T>, T)` and `over(String)`, `over(Thread)` is javac's
/// argument mismatch (J11003), `plain(R::over)` for a `Consumer<Integer>`
/// its invalid method reference (J08010). A position some diagnostic
/// already covers reports nothing more.
pub fn check_completed_call_method_refs<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) {
    let Expr::Call { receiver, args, .. } = &ctx.bwsm.body.exprs[call] else {
        return;
    };
    let (receiver, args) = (*receiver, args.clone());
    let refs: Vec<(usize, ExprId<'db>)> = args
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, a)| matches!(ctx.bwsm.body.exprs[*a], Expr::MethodRef { .. }))
        .collect();
    if refs.is_empty() {
        return;
    }
    let Some(selected) = ctx
        .in_progress
        .call_resolutions
        .get(call)
        .copied()
        .flatten()
    else {
        return;
    };
    let selected_member = ResolvedName::Member {
        owner: selected.0,
        member_index: selected.1,
    };
    let generic =
        vlie_inference_receiver_lookup::overload_inputs::method_type_params(ctx, &selected_member)
            .is_some_and(|(_, count)| count > 0);
    let instantiation = ctx.in_progress.method_type_args.get(&call).cloned();
    if generic && instantiation.is_none() {
        return;
    }
    let (is_implicit_self, site) = match receiver.map(|r| ctx.expr_ty(r)) {
        None => (true, None),
        Some(InferTy::Resolved(site)) => (false, Some(site)),
        Some(_) => return,
    };
    let Some(target_of) = selected_parameter_targets(
        ctx,
        selected,
        is_implicit_self,
        site,
        instantiation.as_ref(),
    ) else {
        return;
    };
    let method_name = match &ctx.bwsm.body.exprs[call] {
        Expr::Call { method_name, .. } => method_name.clone(),
        _ => return,
    };
    for (index, arg) in refs {
        let Some(target) = target_of(ctx, index, true) else {
            continue;
        };
        let Some((sam_params, _)) =
            vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(target, ctx)
        else {
            continue;
        };
        if target.has_error(ctx.db)
            || target.has_infer_var(ctx.db)
            || sam_params
                .iter()
                .any(|p| p.has_error(ctx.db) || type_contains_any_postponed(ctx, *p))
        {
            continue;
        }
        let Some(site) =
            vlie_inference_overload_applicability::callable_reference_signatures::reference_site(
                ctx, arg,
            )
        else {
            continue;
        };
        if site.name == "new" {
            continue;
        }
        let variable_arity = site.candidates.iter().any(|c| match c {
            ResolvedName::Member {
                owner,
                member_index,
            } => ctx
                .type_decl(*owner)
                .member(ctx.db, *member_index)
                .is_some_and(|m| m.modifiers.contains(vlie_item_tree::Modifiers::VARARG)),
            _ => false,
        });
        if site.candidates.is_empty() || variable_arity {
            continue;
        }
        let declaration = site.declaration(ctx, &sam_params);
        let (tid, name) = (site.tid, site.name.clone());
        drop(site);
        // An ambiguous reference is the functional check's to report, which
        // reads every reference the check phase typed against its formal.
        if !matches!(
            declaration,
            vlie_inference_context::state::Declaration::Missing
        ) {
            continue;
        }
        // javac reports an inferred invocation's argument mismatch at the
        // invocation's argument list and its compact form at the argument,
        // which the invocation range holds both of; an invalid reference at
        // the reference.
        let range = if generic {
            ctx.invocation_range(call)
        } else {
            ctx.expr_diagnostic_range(arg)
        };
        let printer = ctx.type_printer();
        let diagnostic = if generic {
            let got = format!("a reference to '{name}', which takes none of its parameter types");
            vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch,
                range,
                [
                    smol_str::SmolStr::new((index + 1).to_string()),
                    method_name.clone(),
                    smol_str::SmolStr::new(printer.display_type(target)),
                    smol_str::SmolStr::new(got),
                ],
            )
        } else {
            let erased = vlie_type_hierarchy::supertypes::erased_class_type(
                ctx.db,
                ctx.view,
                tid,
                Nullability::NotNull,
            );
            if erased.has_error(ctx.db) || erased.has_infer_var(ctx.db) {
                continue;
            }
            let owner = printer.display_type(erased);
            vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::MethodReferenceNotApplicable,
                range,
                [name, smol_str::SmolStr::new(owner)],
            )
        };
        if !ctx
            .in_progress
            .diagnostics
            .iter()
            .any(|d| range.contains_range(d.range) || d.range.contains_range(range))
        {
            ctx.in_progress.diagnostics.push(diagnostic);
        }
    }
}

/// The indices of the methods named `method_name` that `tid` itself
/// declares and doesn't hide, whatever declares `tid`: a source file, a
/// class file, a Kotlin file through its JVM projection, or a body for a
/// local or anonymous class.
pub fn declared_methods_named<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    method_name: &str,
) -> Vec<u32> {
    if vlie_hir_queries::is_local_or_anonymous(ctx.db, tid) {
        return vlie_hir_queries::local_or_anon_methods(ctx.db, tid)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, m)| m.name.as_str() == method_name)
            .map(|(index, _)| index)
            .collect();
    }
    if !matches!(
        tid.origin(ctx.db),
        DeclOrigin::Source(_) | DeclOrigin::Bytecode
    ) && !vlie_declaration_index::is_kotlin_builtin(tid.fqn_ref(ctx.db))
    {
        return Vec::new();
    }
    ctx.type_decl(tid)
        .members_named_in(
            ctx.db,
            ctx.file_import_map.language,
            &vlie_item_tree::Name::new(method_name),
        )
        .iter()
        .filter(|m| {
            matches!(
                m.kind,
                vlie_declaration_types::MemberDeclKind::Method { .. }
            )
        })
        .filter(|m| !ctx.is_hidden(tid, m.member_index))
        .map(|m| m.member_index)
        .collect()
}

/// The declared type of a callable value, before call-site smart casts. A
/// property inherited from a generic class, or read from an extension's
/// receiver, has the type arguments of the implicit receiver the call reads it
/// from.
pub fn declared_value_callee_type<'db>(
    ctx: &InferenceContext<'db>,
    best: &ResolvedName<'db>,
) -> Option<InferTy<'db>> {
    match *best {
        ResolvedName::Local(binding) => ctx.binding_types.get(&binding).cloned(),
        ResolvedName::Captured { owner, binding } => {
            vlie_inference_type_attribution::class_facts::captured_declared_type(ctx, owner, binding)
                .map(InferTy::Resolved)
        }
        ResolvedName::Member {
            owner,
            member_index,
        } if vlie_inference_type_attribution::member_type_projection::member_is_value(ctx, owner, member_index) => {
            Some(crate::value_member_lookup::member_type_from_index_via_receiver(
                ctx,
                owner,
                member_index,
                crate::place_receivers::dispatch_receiver(ctx, owner).unwrap_or_else(|| {
                    vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_owner(ctx, owner)
                }),
            ))
        }
        ResolvedName::Extension {
            receiver: owner,
            member_index,
        } if vlie_inference_type_attribution::member_type_projection::member_is_value(ctx, owner, member_index) => {
            Some(crate::value_member_lookup::member_type_on_extension_receiver(
                ctx,
                owner,
                member_index,
                vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_owner(ctx, owner),
            ))
        }
        _ => None,
    }
}

/// The argument targets of a delegated constructor read the class
/// substitution used by final delegation selection.
pub fn delegated_constructor_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<Vec<vlie_inference_context::state::Candidate<'db>>> {
    let class = delegated_class_type(ctx, expr)?;
    let TypeKind::Applied { base, .. } = class.kind(ctx.db) else {
        return Some(Vec::new());
    };
    let Some(constructors) = creation_constructors(ctx, *base, false) else {
        return Some(Vec::new());
    };
    let site = vlie_inference_context::state::Site::Receiver(
        vlie_inference_context::state::Receiver::written(class),
    );
    Some(
        constructors
            .candidates
            .iter()
            .filter_map(|name| vlie_inference_context::state::Candidate::of(ctx, name, site))
            .collect(),
    )
}

/// Whether a diamond creation `new Foo<>(args)` of the generic class `tid`
/// fails applicability inference (JLS 15.9.3, 18.5.1): every arity-matching
/// constructor gives a contradictory bound set when solved read-only against
/// `args` with `return_target: None`. `new Box<>("")` of a `Box<T extends
/// Number>` bounds `T` by `String` from below and `Number` from above;
/// `new Pair<>(ints, strings)` of a `Pair(List<T>, List<T>)` makes `T` equal
/// two types. javac reports it as `cant.apply.diamond.1`, J10001.
///
/// An argument that is a poly expression, whose type depends on the
/// constructor chosen, or whose type isn't known, could be what the
/// contradiction is really about, so a creation with one fails nothing.
pub fn diamond_applicability_fails<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
) -> bool {
    let mut arg_tys = Vec::with_capacity(args.len());
    for &a in args {
        if is_poly_argument(ctx, a)
            || matches!(
                ctx.bwsm.body.exprs[a],
                Expr::Lambda { .. } | Expr::MethodRef { .. } | Expr::If { .. } | Expr::Match { .. }
            )
        {
            return false;
        }
        let ty = ctx.expr_ty(a);
        let ty = ctx.table.resolve_completely(ty, None, ctx.db);
        if ty.has_error(ctx.db) {
            return false;
        }
        arg_tys.push(ty);
    }
    let candidates: Vec<vlie_inference_context::state::Candidate<'db>> = if let Some(made) =
        ctx.diamond_selections.get(&expr_id)
        && made.tid == tid
    {
        made.selection.candidates().to_vec()
    } else {
        let Some((_, lists)) = diamond_constructor_candidates(ctx, tid, args.is_empty(), None)
        else {
            return false;
        };
        let simple_creation = matches!(ctx.bwsm.body.exprs[expr_id], Expr::New { .. });
        let Some(constructors) = creation_constructors(ctx, tid, simple_creation) else {
            return false;
        };
        let accessible = constructors.candidates;
        let invocable: Vec<_> = lists
            .iter()
            .filter(|c| matches!(c.name, ResolvedName::Type(_)) || accessible.contains(&c.name))
            .cloned()
            .collect();
        if invocable.is_empty() {
            lists
        } else {
            invocable
        }
    };
    let mut tested_any = false;
    for candidate in &candidates {
        let arity_matches = if candidate.varargs {
            args.len() + 1 >= candidate.params.len()
        } else {
            args.len() == candidate.params.len()
        };
        if !arity_matches {
            continue;
        }
        tested_any = true;
        let Some(own) = candidate.type_params.as_ref() else {
            return false;
        };
        let pairs = vlie_inference_overload_applicability::call_constraints::argument_pairs(
            ctx,
            &candidate.params,
            &arg_tys,
            candidate.varargs,
        );
        let sol = vlie_inference_overload_applicability::call_constraints::solve(
            ctx,
            &vlie_inference_overload_applicability::call_constraints::Problem {
                call: None,
                owner: own.owner,
                declared_bounds: own.bounds.clone(),
                pairs,
                return_target: None,
                recorded: Vec::new(),
                exact: Vec::new(),
                mode: vlie_inference_constraints::CompletionMode::Full,
                exceptions: Default::default(),
            },
        );
        if !sol.inconsistent {
            return false;
        }
    }
    tested_any
}

/// Build the JLS 15.9.3 synthetic generic constructor candidates for a diamond
/// instantiation of `tid`.
///
/// Each constructor receives its own distinct synthetic `TypeId` owner keyed by
/// `(class, member_index)` (and `"default"` for an implicit default constructor)
/// so JLS 18.5.4 `more_specific` keeps candidate `a`'s type parameters rigid
/// while opening candidate `b`'s as independent inference variables (BUG-1015).
/// Returns `(class_type_param_count, candidates)`.
pub fn diamond_constructor_candidates<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    allow_default: bool,
    outer: Option<Type<'db>>,
) -> Option<(usize, Vec<vlie_inference_context::state::Candidate<'db>>)> {
    use vlie_declaration_types::MemberDeclKind;

    // A constructor's parameter types: a class file's from its signature, a
    // source class's from its own declaration, read in its own file's scope.
    // A source constructor is variable-arity when its last parameter is, a
    // class-file one when its member is (`ACC_VARARGS`).
    type CtorTypeParams = Vec<(smol_str::SmolStr, Vec<vlie_item_tree::TypeRef>)>;
    type SourceCtors<'db> = (
        std::sync::Arc<vlie_name_resolution::FileImportMap<'db>>,
        Vec<(u32, CtorTypeParams, Vec<vlie_item_tree::TypeRef>, bool)>,
    );
    let db = ctx.db;
    let source_ctors_of =
        |file: vlie_salsa::FileId, cls: &vlie_item_tree::ClassItem| -> Option<SourceCtors<'db>> {
            let ctors = cls
                .members
                .iter()
                .enumerate()
                .filter_map(|(i, m)| match m {
                    vlie_item_tree::MemberItem::Constructor(c) => Some((
                        i as u32,
                        c.type_params
                            .iter()
                            .map(|tp| (tp.name.as_str().into(), tp.bounds.to_vec()))
                            .collect(),
                        c.params.iter().map(|p| p.type_ref.clone()).collect(),
                        c.params.last().is_some_and(|p| {
                            p.modifiers.contains(vlie_item_tree::Modifiers::VARARG)
                        }),
                    )),
                    _ => None,
                })
                .collect();
            Some((
                vlie_name_resolution::file_import_map(db, db.lookup_file(file)?),
                ctors,
            ))
        };
    // A local class's declaration is its record in the declaring body,
    // re-extracted whole, and is read in its declaring file's scope.
    let source_ctors: Option<SourceCtors<'db>> = match tid.origin(ctx.db) {
        DeclOrigin::Bytecode => None,
        DeclOrigin::Source(file) => {
            let tree = ctx.declarations(ctx.db.lookup_file(file)?);
            let cls = vlie_declaration_index::class_item_for_fqn(tree, &tid.fqn(ctx.db))?;
            Some(source_ctors_of(file, cls)?)
        }
        DeclOrigin::Local { file, .. } => Some(source_ctors_of(
            file,
            &vlie_hir_queries::local_class_item(ctx.db, tid)?,
        )?),
        _ => return None,
    };
    let decl = ctx.type_decl(tid);
    let owner_fim = source_ctors.as_ref().map(|(fim, _)| fim.clone());
    let class_params = vlie_hir_queries::class_type_params(ctx.db, ctx.view, tid);
    let Ok(cls_count_u16) = u16::try_from(class_params.len()) else {
        return None;
    };
    let cls_param_names_owned: Vec<(String, u16)> = class_params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| Some((tp.name.to_string(), u16::try_from(i).ok()?)))
        .collect();
    if cls_param_names_owned.is_empty() {
        return None;
    }
    let cls_param_names: Vec<(&str, u16)> = cls_param_names_owned
        .iter()
        .map(|(s, i)| (s.as_str(), *i))
        .collect();
    let fqn = tid.fqn(ctx.db);
    let origin_tag = format!("{:?}", tid.origin_ref(ctx.db));

    // `(member_index, ctor_type_params, parameters, variable arity)` of each
    // constructor (JLS 15.9.3: a diamond's synthetic generic method declares
    // both the class's type parameters and the constructor's own).
    let signatures: Vec<(u32, CtorTypeParams, Vec<vlie_item_tree::TypeRef>, bool)> =
        match &source_ctors {
            Some((_, ctors)) => ctors
                .iter()
                .map(|(i, tps, refs, vararg)| (*i, tps.clone(), refs.clone(), *vararg))
                .collect(),
            None => decl
                .members(ctx.db)
                .iter()
                .filter(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
                .map(|m| {
                    let ctor_tps = decl
                        .member_generic_signature(db, m.member_index)
                        .map(|tps| {
                            tps.iter()
                                .map(|tp| (tp.name.as_str().into(), tp.bounds.to_vec()))
                                .collect()
                        })
                        .unwrap_or_default();
                    let params = (!vlie_inference_context::utils::is_java(ctx))
                        .then(|| decl.kotlin_value_parameters(m.member_index))
                        .flatten()
                        .unwrap_or_else(|| {
                            decl.member_param_type_refs(db, m.member_index).to_vec()
                        });
                    (
                        m.member_index,
                        ctor_tps,
                        params,
                        m.modifiers.contains(vlie_item_tree::Modifiers::VARARG),
                    )
                })
                .collect(),
        };
    // A class file lists its default constructor; a source class that
    // declares no constructor has one with no parameters (§8.8.9), and so
    // does an interface an anonymous class implements, of either origin,
    // for the diamond's inference (§15.9.3).
    let interface = matches!(
        decl.kind(ctx.db),
        vlie_declaration_types::DeclKind::Interface
            | vlie_declaration_types::DeclKind::FunInterface
    );
    let default_constructor = allow_default
        && (interface || matches!(&source_ctors, Some((_, ctors)) if ctors.is_empty()));
    let fim = owner_fim.unwrap_or_else(|| ctx.file_import_map.clone());

    // A source constructor's types are written inside its class, so a member
    // type of the class or of a class around it is in scope there (JLS 6.3):
    // `A(W<K, V> delegate)` in `Outer` names `Outer.W`. A class file names
    // every class by its binary name.
    let no_names: &[(&str, u16)] = &[];
    let in_class = Some((no_names, tid));
    let cls_count = cls_param_names_owned.len();
    let resolve = |r: &vlie_item_tree::TypeRef, names: &[(&str, u16)], owner| {
        let ty = if vlie_hir_queries::is_local_or_anonymous(ctx.db, tid) {
            vlie_type_hierarchy::supertypes::resolve_body_class_member_type_with_params(
                ctx.db,
                ctx.view,
                &fim,
                tid,
                r,
                Some((names, owner)),
            )
        } else if matches!(tid.origin(ctx.db), DeclOrigin::Bytecode) {
            resolve_classfile_type_ref(ctx.db, ctx.view, r, names, owner, in_class)
        } else {
            resolve_type_ref_with_type_params_for_reader(
                ctx.db, &fim, r, names, owner, in_class, ctx.file,
            )
        };
        vlie_inference_context::context::canonicalize_type_in_view(ctx.db, ctx.view, ty)
    };

    let build_owner = |tag: &str| {
        let mut segments: Vec<smol_str::SmolStr> = Vec::with_capacity(fqn.class_path.len() + 2);
        segments.extend(fqn.class_path.iter().cloned());
        segments.push(smol_str::SmolStr::new(&origin_tag));
        segments.push(smol_str::SmolStr::new(tag));
        let pkg = if fqn.package.is_empty() {
            smol_str::SmolStr::new_static("<ctor-subst>")
        } else {
            smol_str::format_smolstr!("<ctor-subst>.{}", fqn.package)
        };
        TypeId::new(
            ctx.db,
            DeclOrigin::Error,
            FqName::new(pkg, segments.into_boxed_slice()),
        )
    };
    let build_class_bounds = |owner: TypeId<'db>| -> Vec<Vec<Type<'db>>> {
        class_params
            .iter()
            .map(|tp| {
                tp.bounds
                    .iter()
                    .map(|b| {
                        if vlie_hir_queries::is_local_or_anonymous(ctx.db, tid) {
                            let ty = vlie_type_hierarchy::supertypes::resolve_body_class_type_with_params(
                                ctx.db, ctx.view, &fim, tid, b, Some((&cls_param_names, owner)),
                                vlie_type_hierarchy::supertypes::SignatureScope::Header,
                            );
                            vlie_inference_context::context::canonicalize_type_in_view(ctx.db, ctx.view, ty)
                        } else {
                            resolve(b, &cls_param_names, owner)
                        }
                    })
                    .collect()
            })
            .collect()
    };
    let build_result = |owner: TypeId<'db>| -> Type<'db> {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: (0..cls_count_u16)
                    .map(|index| {
                        TypeArg::Invariant(Type::new(
                            ctx.db,
                            TypeKind::TypeParam { owner, index },
                            Nullability::NotNull,
                        ))
                    })
                    .collect(),
                outer,
            },
            Nullability::NotNull,
        )
    };
    let cls_names: Box<[smol_str::SmolStr]> = cls_param_names_owned
        .iter()
        .map(|(name, _)| smol_str::SmolStr::new(name))
        .collect();
    let throws = vlie_inference_type_attribution::candidate_throws_types::class_file_thrown_params(
        ctx,
        tid,
        &class_params,
    );
    let constructor = |name: ResolvedName<'db>,
                       own_params: vlie_inference_context::state::OwnTypeParams<'db>,
                       result: Type<'db>,
                       params: Vec<Type<'db>>,
                       varargs: bool,
                       accessible: bool| {
        vlie_inference_context::state::Candidate {
            name,
            method_name: smol_str::SmolStr::new(vlie_item_tree::CONSTRUCTOR_NAME),
            type_params: Some(own_params),
            params,
            kotlin_mapping: None,
            result: vlie_inference_context::state::CandidateResult::declared(result),
            varargs,
            polymorphic_signature: false,
            throws: throws.clone(),
            thrown: Vec::new(),
            accessible,
            is_abstract: false,
            cls_subst: None,
            type_arg_fit: vlie_inference_context::state::TypeArgFit::Fits,
            called_on: None,
            dispatch: None,
            extended: None,
        }
    };
    let cls_rigid: Vec<Type<'db>> = (0..cls_count_u16)
        .map(|index| {
            Type::new(
                ctx.db,
                TypeKind::TypeParam { owner: tid, index },
                Nullability::NotNull,
            )
        })
        .collect();
    let mut lists: Vec<vlie_inference_context::state::Candidate<'db>> = signatures
        .into_iter()
        .filter_map(|(member_index, ctor_tps, refs, varargs)| {
            let tag = member_index.to_string();
            let ctor_owner = build_owner(&tag);
            let declared_bounds = build_class_bounds(ctor_owner);
            let own_type = build_result(ctor_owner);
            let name = ResolvedName::Member {
                owner: tid,
                member_index,
            };
            let accessible = vlie_inference_context::state::Candidate::of(
                ctx,
                &name,
                vlie_inference_context::state::Site::Declared,
            )
            .is_none_or(|c| c.accessible);
            if ctor_tps.is_empty() {
                let params = refs
                    .iter()
                    .map(|p| resolve(p, &cls_param_names, ctor_owner))
                    .collect();
                Some(constructor(
                    name,
                    vlie_inference_context::state::OwnTypeParams {
                        owner: ctor_owner,
                        names: cls_names.clone(),
                        bounds: declared_bounds,
                        rigid_params: Some(cls_rigid.clone().into_boxed_slice()),
                    },
                    own_type,
                    params,
                    varargs,
                    accessible,
                ))
            } else {
                // JLS 15.9.3: the synthetic generic method declares the class's
                // type parameters `0..cls_count` followed by the constructor's
                // `cls_count..`, with constructor type parameters shadowing
                // class type parameters of the same name (JLS 6.4.1).
                let ctor_count_u16 = u16::try_from(ctor_tps.len()).ok()?;
                cls_count_u16.checked_add(ctor_count_u16)?;
                let ctor_names_owned: Vec<(String, u16)> = ctor_tps
                    .iter()
                    .enumerate()
                    .filter_map(|(j, (name, _))| {
                        let idx = cls_count_u16.checked_add(u16::try_from(j).ok()?)?;
                        Some((name.to_string(), idx))
                    })
                    .collect();
                let lookup: Vec<(&str, u16)> = ctor_names_owned
                    .iter()
                    .map(|(s, i)| (s.as_str(), *i))
                    .chain(cls_param_names.iter().copied())
                    .collect();
                let mut combined_bounds = declared_bounds;
                for (_, tp_bounds) in &ctor_tps {
                    combined_bounds.push(
                        tp_bounds
                            .iter()
                            .map(|b| resolve(b, &lookup, ctor_owner))
                            .collect(),
                    );
                }
                let combined_names: Box<[smol_str::SmolStr]> = cls_param_names_owned
                    .iter()
                    .chain(ctor_names_owned.iter())
                    .map(|(name, _)| smol_str::SmolStr::new(name))
                    .collect();
                let real_ctor_owner =
                    vlie_hir_queries::method_type_param_owner(ctx.db, ctx.file, tid, member_index)?;
                let rigid_params: Box<[Type<'db>]> = cls_rigid
                    .iter()
                    .copied()
                    .chain((0..ctor_count_u16).map(|index| {
                        Type::new(
                            ctx.db,
                            TypeKind::TypeParam {
                                owner: real_ctor_owner,
                                index,
                            },
                            Nullability::NotNull,
                        )
                    }))
                    .collect();
                let params = refs
                    .iter()
                    .map(|p| resolve(p, &lookup, ctor_owner))
                    .collect();
                Some(constructor(
                    name,
                    vlie_inference_context::state::OwnTypeParams {
                        owner: ctor_owner,
                        names: combined_names,
                        bounds: combined_bounds,
                        rigid_params: Some(rigid_params),
                    },
                    own_type,
                    params,
                    varargs,
                    accessible,
                ))
            }
        })
        .collect();
    if default_constructor {
        let default_owner = build_owner("default");
        lists.push(constructor(
            ResolvedName::Type(tid),
            vlie_inference_context::state::OwnTypeParams {
                owner: default_owner,
                names: cls_names,
                bounds: build_class_bounds(default_owner),
                rigid_params: Some(cls_rigid.into_boxed_slice()),
            },
            build_result(default_owner),
            Vec::new(),
            false,
            true,
        ));
    }
    Some((cls_count, lists))
}

/// The return type of the method `member_index` of `owner` when `site`
/// reaches it through a raw type, the erasure of its declared return type
/// (JLS 4.8), or `None` when the member keeps its declared type.
pub fn erased_by_raw_site<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    site: Option<Type<'db>>,
) -> Option<Type<'db>> {
    let candidate = ResolvedName::Member {
        owner,
        member_index,
    };
    if !vlie_inference_invocation_checks::invocation_checks::is_erased_by_raw_type(
        ctx, &candidate, false, site,
    ) {
        return None;
    }
    crate::candidate_diagnostics::erased_member_return(ctx, owner, member_index)
}

/// The type of a Java method invocation that JLS 4.8 and 15.12.2.6 erase,
/// `inferred` being the type its type arguments give it: the erasure of the
/// method's declared return type when the method is an instance member of a
/// raw type, reached from a raw receiver or a receiver that reaches the
/// method's class through a supertype named raw, and the erasure of
/// `inferred` when the invocation applies only by an unchecked conversion,
/// as javac takes it, so `<T> T pick(T t, List<String> l)` given a `String`
/// and a raw `List` stays a `String`. `None` for any other invocation.
pub fn erased_invocation_type<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    best: &ResolvedName<'db>,
    receiver: Option<Type<'db>>,
    inferred: &InferTy<'db>,
) -> Option<Type<'db>> {
    if !vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let ResolvedName::Member {
        owner,
        member_index,
    } = best
    else {
        return None;
    };
    let (owner, member_index) = (*owner, *member_index);
    let is_static = ctx
        .type_decl(owner)
        .member(ctx.db, member_index)
        .is_some_and(|m| m.modifiers.contains(vlie_item_tree::Modifiers::STATIC));
    let of_raw_type = !is_static
        && {
            let site = match &ctx.bwsm.body.exprs[expr_id] {
            vlie_hir_queries::Expr::Call { receiver: None, .. } => Some(
                vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_owner(ctx, owner),
            ),
            _ => receiver,
        };
            site.is_some_and(|site| {
                vlie_inference_receiver_lookup::overload_inputs::member_of_raw_type(
                    ctx, owner, site,
                )
            })
        };
    // An unknown argument says nothing about the class an erasure keeps.
    let known_erasure = |t: Type<'db>| {
        let erased = vlie_inference_type_attribution::application_diagnostics::erasure(ctx, t);
        (!erased.has_error(ctx.db)).then_some(erased)
    };
    let erased_inferred = || match inferred {
        InferTy::Resolved(t) => known_erasure(*t),
        _ => None,
    };
    if of_raw_type {
        // JLS 4.8, 6.4.1: a generic method's own type parameters shadow the
        // class's, so erase the declared return through `erased_member_return`,
        // which resolves method type parameters under their own owner.
        return crate::candidate_diagnostics::erased_member_return(ctx, owner, member_index)
            .filter(|erased| !erased.has_error(ctx.db))
            .or_else(erased_inferred);
    }
    if is_unchecked_invocation(ctx, expr_id, best) {
        return erased_inferred();
    }
    None
}

/// Whether the extension function `candidate` has a type parameter of its
/// own for its receiver type, as `T.rangeTo` does.
pub fn extends_its_type_parameter<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    is_extension_function(ctx, candidate)
        && vlie_inference_context::state::Candidate::of(
            ctx,
            candidate,
            vlie_inference_context::state::Site::Declared,
        )
        .and_then(|function| function.extended)
        .is_some_and(|receiver| matches!(receiver.kind(ctx.db), TypeKind::TypeParam { .. }))
}

/// The receiver type the extension `candidate` declares, in its own type
/// parameters, with the type of the receiver the call `expr_id` gives it:
/// a constraint of the early lambda signature and of the final invocation
/// alike.
pub fn extension_constraint<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
    expr_id: ExprId<'db>,
) -> Option<(Type<'db>, Type<'db>)> {
    candidate.type_params.as_ref()?;
    let (formal, actual) = extension_receiver_types(ctx, candidate, expr_id)?;
    Some((
        formal,
        capture_extension_receiver(ctx, expr_id, formal, actual),
    ))
}

/// The receiver type the extension `candidate` declares, with the type of
/// the receiver the call `expr_id` gives it.
pub fn extension_receiver_types<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
    expr_id: ExprId<'db>,
) -> Option<(Type<'db>, Type<'db>)> {
    // An operator or a value's `invoke` is a call the source writes as no
    // call on a receiver.
    let id = match ctx.bwsm.body.exprs[expr_id] {
        Expr::Call { receiver, .. } => receiver,
        _ if candidate.called_on.is_some() => None,
        _ => return None,
    };
    let formal = candidate.extended?;
    let actual = match (candidate.called_on, id) {
        (Some(actual), _) => actual,
        (None, Some(id)) => match ctx.access_receiver_ty(expr_id, id) {
            InferTy::Var(_) => return None,
            actual => vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &actual),
        },
        (None, None) => crate::bare_call_receiver_selection::implicit_receiver_of(
            ctx,
            expr_id,
            &candidate.name,
        )?,
    };
    Some((formal, actual))
}

/// Handles `Solution::unsettled` for a generic invocation: reports
/// `J90001`/`K90001` once at `expr_id` and returns the return type substituted
/// with unresolved (`Error`) type arguments without recording `method_type_args`.
pub fn finish_unsettled_generic_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tp_owner: vlie_salsa::TypeId<'db>,
    ret_ty: Type<'db>,
    sol: &vlie_inference_overload_applicability::call_constraints::Solution<'db>,
) -> Option<InferTy<'db>> {
    if !sol.unsettled {
        return None;
    }
    report_unsettled_inference(ctx, expr_id);
    let solved = sol.types_or_error(ctx.db);
    let result = substitute_type_params(ctx, tp_owner, ret_ty, &solved);
    let result = if !vlie_inference_context::utils::is_java(ctx) && !sol.completed_partially {
        vlie_inference_constraints_kotlin::approximate_exit_captures(ctx.db, ctx.view, result)
    } else {
        result
    };
    Some(InferTy::Resolved(result))
}

/// The extensions named `name` a Kotlin call through a receiver of type
/// `receiver` would invoke at `expr` but for their visibility from here, as
/// another file's private extension: the call still resolves to them, and
/// reports the access, as kotlinc's `INVISIBLE_REFERENCE` does. None for a
/// receiver whose members aren't all known, which may have a member of the
/// name that the call reaches.
pub fn hidden_extensions_in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    if !members_are_known(ctx, receiver) {
        return smallvec::SmallVec::new();
    }
    let scopes = &ctx.bwsm.scopes;
    vlie_name_resolution::resolve_extension_in_body_any(
        ctx.db,
        &vlie_name_resolution::UseSite {
            imports: ctx.fim(),
            func: ctx.func,
            body: &ctx.bwsm,
            scope: scopes
                .expr_scopes
                .get(&expr)
                .copied()
                .unwrap_or(scopes.root),
        },
        name,
        &ctx.resolution_facts(),
        &|candidate| {
            is_extension_function(ctx, candidate)
                && Reached::find(ctx, expr, candidate, &|candidate| {
                    takes_receiver(ctx, candidate, Some(receiver))
                })
                .is_some()
        },
    )
}

/// Read the declared constructors with their class parameters open for
/// inference, with the supplied enclosing type substituted into their
/// signatures. Only selection filters inaccessible or non-instantiable
/// declarations; argument attribution can use the rejected signatures.
pub fn kotlin_constructor_candidates<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    outer: Option<Type<'db>>,
) -> KotlinConstructorCandidates<'db> {
    use vlie_inference_context::state::{Candidate, CandidateResult, Site, TypeArgFit};
    let decl = ctx.type_decl(class);
    let local = vlie_hir_queries::local_class_item(ctx.db, class);
    let kind = local
        .as_ref()
        .map_or_else(|| decl.kind(ctx.db), |class| class.kind.into());
    let modifiers = local
        .as_ref()
        .map_or_else(|| decl.modifiers(ctx.db), |class| class.modifiers);
    let mut result = KotlinConstructorCandidates {
        available: Vec::new(),
        rejected: Vec::new(),
        reference_hidden: Vec::new(),
    };
    let constructible = matches!(
        kind,
        vlie_declaration_types::DeclKind::Class
            | vlie_declaration_types::DeclKind::ValueClass
            | vlie_declaration_types::DeclKind::Record
            | vlie_declaration_types::DeclKind::AnnotationDecl
    );
    if !constructible && kind != vlie_declaration_types::DeclKind::Enum {
        return result;
    }
    let Some(constructors) = creation_constructors(ctx, class, true) else {
        return result;
    };
    let candidates = if let Some((_, mut candidates)) =
        diamond_constructor_candidates(ctx, class, true, outer)
    {
        candidates.retain(|candidate| {
            matches!(candidate.name, ResolvedName::Type(_))
                || constructors.candidates.contains(&candidate.name)
                || constructors
                    .hidden
                    .iter()
                    .any(|(name, _)| *name == candidate.name)
        });
        candidates
    } else if constructors.default_only {
        vec![Candidate {
            name: ResolvedName::Type(class),
            method_name: smol_str::SmolStr::new_static(vlie_item_tree::CONSTRUCTOR_NAME),
            type_params: None,
            params: Vec::new(),
            kotlin_mapping: None,
            result: CandidateResult::declared(
                vlie_inference_type_attribution::member_type_projection::identity_class_type(
                    ctx, class,
                ),
            ),
            varargs: false,
            polymorphic_signature: false,
            throws: Vec::new(),
            thrown: Vec::new(),
            accessible: true,
            is_abstract: false,
            cls_subst: None,
            type_arg_fit: TypeArgFit::Fits,
            called_on: None,
            dispatch: None,
            extended: None,
        }]
    } else {
        constructors
            .candidates
            .iter()
            .chain(constructors.hidden.iter().map(|(name, _)| name))
            .filter_map(|name| Candidate::of(ctx, name, Site::ImplicitSelf))
            .collect()
    };
    let direct = constructible && !modifiers.is_sealed();
    let kotlin_source =
        !matches!(class.origin(ctx.db), DeclOrigin::Bytecode) && !owner_is_java(ctx, class);
    for mut candidate in candidates {
        let visibility = match candidate.name {
            ResolvedName::Member { member_index, .. } => match &local {
                Some(item) => match item.members.get(member_index as usize) {
                    Some(vlie_item_tree::MemberItem::Constructor(ctor)) => Some(ctor.visibility),
                    _ => None,
                },
                None => decl
                    .member(ctx.db, member_index)
                    .map(|member| member.visibility),
            },
            ResolvedName::Type(_) => Some(vlie_item_tree::Visibility::Public),
            _ => None,
        };
        // A Kotlin sealed class's default constructor is protected. A
        // reference can also reach a protected constructor from a subclass,
        // where an ordinary creation call could only be a super-call.
        let reference_hidden = if kotlin_source
            && (visibility == Some(vlie_item_tree::Visibility::Protected)
                || visibility == Some(vlie_item_tree::Visibility::Public) && modifiers.is_sealed())
        {
            vlie_inference_member_attribution::member_access_and_type_resolution::member_access_denied(
                ctx,
                class,
                vlie_item_tree::Visibility::Protected,
            )
            .then_some(vlie_item_tree::Visibility::Protected)
        } else {
            constructors
                .hidden
                .iter()
                .find_map(|(name, visibility)| (*name == candidate.name).then_some(*visibility))
        };
        if let Some(visibility) = reference_hidden {
            result
                .reference_hidden
                .push((candidate.name.clone(), visibility));
        }
        // Constructor parameters and their bounds can name the enclosing
        // class's type parameters, independently of the inner class's own.
        for param in &mut candidate.params {
            *param = vlie_inference_context::context::substitute_enclosing(ctx.db, outer, *param);
        }
        if let Some(own) = &mut candidate.type_params {
            for bounds in &mut own.bounds {
                for bound in bounds {
                    *bound = vlie_inference_context::context::substitute_enclosing(
                        ctx.db, outer, *bound,
                    );
                }
            }
        }
        if direct
            && (matches!(candidate.name, ResolvedName::Type(_))
                || constructors.candidates.contains(&candidate.name))
        {
            result.available.push(candidate);
        } else {
            result.rejected.push(candidate);
        }
    }
    result
}

/// The accessible Kotlin constructors that can compete with functions and
/// companion invocations for the classifier's name.
pub fn kotlin_constructors<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    outer: Option<Type<'db>>,
) -> Vec<vlie_inference_context::state::Candidate<'db>> {
    kotlin_constructor_candidates(ctx, class, outer).available
}

/// The selection the typing of the diamond creation `expr_id` of `tid` made
/// last, taken out of the context for the caller to put back, which the
/// creation's diagnosis reads as it stands, so the creation is diagnosed
/// against the selection it was typed through. A new one only when the
/// typing made none.
pub fn made_diamond_selection<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
) -> Option<DiamondSelection<'db>> {
    match ctx.diamond_selections.remove(&expr_id) {
        Some(made) if made.tid == tid => Some(made),
        _ => {
            let arg_types = diamond_arg_types(ctx, args);
            select_diamond(ctx, expr_id, tid, args, arg_types)
        }
    }
}

/// An extension's receiver is an ordinary value parameter. Only a
/// non-null receiver type after the call's substitution requires a
/// platform coercion. Member dispatch always requires a non-null value.
pub fn maybe_emit_selected_receiver_coercion<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: &InferTy<'db>,
    selected: &ResolvedName<'db>,
    candidate: Option<&vlie_inference_context::state::Candidate<'db>>,
) {
    let InferTy::Resolved(actual) = *receiver else {
        return;
    };
    if vlie_inference_context::utils::is_java(ctx)
        || actual.nullability(ctx.db) != Nullability::Unknown
        || actual.warning_enhancement(ctx.db).is_some()
        || !ctx.check_enabled(vlie_diagnostics::DiagnosticKind::KPlatformTypeCoercion)
    {
        return;
    }
    if let Some(mut extension) = vlie_inference_context::state::Candidate::extension_function(
        ctx,
        selected,
        Reached::on_value(ctx, expr_id, selected, actual).site(ctx),
    ) && let Some(&formal) = extension.params.first()
    {
        let formal = match candidate.and_then(|candidate| candidate.cls_subst.as_ref()) {
            Some((owner, solved)) => substitute_type_params(ctx, *owner, formal, solved),
            None => formal,
        };
        extension.params[0] = formal;
        let formal = match ctx.in_progress.method_type_args.get(&expr_id) {
            Some((owner, solved)) => substitute_type_params(ctx, *owner, formal, solved),
            None => {
                // A nested call can still await its enclosing target.
                // Its selected extension already has receiver constraints.
                extension
                    .type_params
                    .as_ref()
                    .and_then(|own| {
                        let solved = vlie_inference_overload_applicability::delegate_receiver_solving::receiver_solution(
                            ctx, &extension, actual,
                        )?;
                        Some(substitute_type_params(ctx, own.owner, formal, &solved))
                    })
                    .unwrap_or(formal)
            }
        };
        if formal.nullability(ctx.db) != Nullability::NotNull
            || vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, formal)
        {
            return;
        }
    }
    maybe_emit_platform_coercion(ctx, expr_id, receiver);
}

/// The property `name` of the call receiver `receiver`, whose type is `ty`, the
/// value it gives: the companion object for a class's name.
pub fn property_of_receiver<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Option<ExprId<'db>>,
    ty: &Option<InferTy<'db>>,
    name: &str,
) -> Option<vlie_inference_type_attribution::member_type_projection::SelectedField<'db>> {
    let (Some(receiver), Some(InferTy::Resolved(ty))) = (receiver, ty) else {
        return None;
    };
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let field_scope =
        if vlie_inference_receiver_lookup::receiver_scope::class_qualifier(ctx, receiver)
            .is_some_and(
                |class| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == class),
            )
        {
            vlie_declaration_types::FieldScope::StaticOnly
        } else {
            vlie_declaration_types::FieldScope::InstanceOnly
        };
    crate::value_member_lookup::select_field_on_receiver(ctx, *ty, name, field_scope)
}

/// Record unchecked inferred args.
pub fn record_unchecked_inferred_args<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
    arg_concrete: &[Type<'db>],
    args: &[ExprId<'db>],
) {
    let Some(own) = &candidate.type_params else {
        return;
    };
    let tp_owner = own.owner;
    let db = ctx.db;
    if !ctx.in_progress.invocations.contains_key(&expr_id) {
        return;
    }
    let pairs = vlie_inference_overload_applicability::call_constraints::argument_pairs(
        ctx,
        &candidate.params,
        arg_concrete,
        candidate.varargs,
    );
    let open: Vec<usize> = pairs
        .iter()
        .enumerate()
        .filter(|&(i, &(param, arg))| {
            i < args.len()
                && param.mentions_type_param_of(db, tp_owner)
                && mentions_raw_class_type(db, ctx.view, arg)
        })
        .map(|(i, _)| i)
        .collect();
    if open.is_empty() {
        return;
    }
    let sol = vlie_inference_overload_applicability::call_constraints::solve(
        ctx,
        &vlie_inference_overload_applicability::call_constraints::Problem {
            call: None,
            owner: tp_owner,
            declared_bounds: own.bounds.clone(),
            pairs: pairs.clone(),
            return_target: None,
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: vlie_inference_constraints::CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    if sol.inconsistent {
        return;
    }
    let solved = sol.types_or_error(db);
    let found: Vec<(ExprId<'db>, Type<'db>)> = open
        .into_iter()
        .filter_map(|i| {
            let (param, arg) = pairs[i];
            let formal = substitute_type_params(ctx, tp_owner, param, &solved);
            (!formal.has_error(db)
                && vlie_inference_type_attribution::application_diagnostics::unchecked_conversion(
                    ctx, arg, formal,
                ))
            .then_some((args[i], param))
        })
        .collect();
    if let Some(invocation) = ctx.in_progress.invocations.get_mut(&expr_id) {
        for (arg, param) in found {
            if !invocation.unchecked_args.iter().any(|&(a, _)| a == arg) {
                invocation.unchecked_args.push((arg, param));
            }
        }
    }
}

/// Whether a callable with convention name `convention` (a member or extension
/// `operator fun T.<name>`) is visible in the scope at `expr_id` that could
/// apply to a value of type `target_t`.
///
/// A *classpath* top-level extension is only a candidate when the value
/// actually conforms to its declared receiver. Counting it on the name alone
/// let any stdlib extension in an implicitly-imported package (`kotlin.*`,
/// `kotlin.collections.*`, …) vouch for every value in every Kotlin file. A
/// source extension likewise counts only on a receiver it takes. Every other
/// candidate shape still counts on sight, since under-reporting is the safe
/// direction here.
pub fn scope_has_convention_candidate<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target_t: Option<Type<'db>>,
    convention: ConventionName,
) -> bool {
    let scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&expr_id)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root);
    resolve_name_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        convention.as_str(),
        Namespace::Value,
        &ctx.resolution_facts(),
    )
    .iter()
    .any(|cand| match cand {
        ResolvedName::Member {
            owner,
            member_index,
        } if ctx.type_decl(*owner).is_kotlin_file_facade(ctx.db) => {
            let Some(target_t) = target_t else {
                return true;
            };
            let decl = ctx.type_decl(*owner);
            match decl.member_param_type_refs(ctx.db, *member_index).first() {
                // The first parameter of a compiled top-level extension is its
                // receiver.
                Some(tr) => {
                    let recv = vlie_inference_context::context::resolve_type_ref_impl(
                        ctx.db,
                        ctx.fim(),
                        tr,
                    );
                    extension_receiver_matches(ctx, target_t, recv)
                }
                None => true,
            }
        }
        // A source extension is no candidate on a receiver it doesn't take.
        name if is_extension_function(ctx, name) => target_t.is_none_or(|target| {
            Reached::find(ctx, expr_id, name, &|name| {
                takes_receiver(ctx, name, Some(target))
            })
            .is_some()
        }),
        _ => true,
    })
}

/// The selection of the diamond creation `expr_id` of `tid` for arguments of
/// the types `arg_types`.
///
/// The candidates are the constructors an invocation of `tid` takes
/// ([`creation_constructors`]), the accessible ones, and when the class
/// declares none, its default one; when none is accessible the creation's
/// diagnosis reports the access, and every constructor stays a candidate
/// so the creation is still typed.
pub fn select_diamond<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
    arg_types: Vec<Type<'db>>,
) -> Option<DiamondSelection<'db>> {
    let (cls_count, lists) = diamond_constructor_candidates(ctx, tid, args.is_empty(), None)?;
    let simple_creation = matches!(ctx.bwsm.body.exprs[expr_id], Expr::New { .. });
    let accessible = creation_constructors(ctx, tid, simple_creation)?.candidates;
    let invocable: Vec<_> = lists
        .iter()
        .filter(|c| matches!(c.name, ResolvedName::Type(_)) || accessible.contains(&c.name))
        .cloned()
        .collect();
    let lists = if invocable.is_empty() {
        lists
    } else {
        invocable
    };
    let selection =
        vlie_inference_context::state::CallSelection::among(ctx, lists, &arg_types, args);
    Some(DiamondSelection {
        tid,
        arg_types,
        cls_count,
        selection,
    })
}

/// The selection of the Java call `expr_id` through the class type `site`
/// among `candidates`, from `receiver_call_candidates`.
pub fn select_through_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    site: Type<'db>,
    candidates: &[ResolvedName<'db>],
) -> vlie_inference_context::state::ReceiverSelection<'db> {
    let type_args = vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at(
        ctx,
        call.expr_id,
    );
    let selection = vlie_inference_context::state::CallSelection::of_call(
        ctx,
        candidates,
        call.arg_tys,
        call.args,
        false,
        Some(site),
        &type_args,
    );
    vlie_inference_context::state::ReceiverSelection::diagnosed(
        ctx, call, site, candidates, selection,
    )
}

/// The proper target type the selected member gives each argument position,
/// as a closure over `(ctx, index, element)`: the formal parameter at
/// `index`, or the varargs element type at or past the last parameter when
/// `element` says the argument is one element of the varargs array. `None`
/// for the whole member when it is reached through a raw site, whose
/// erased parameters are no target, and for a position whose parameter
/// still names the member's own type parameters, or its class's when the
/// site didn't substitute them, so that only inference could give it.
/// `instantiation`, the member's own type parameters as the invocation's
/// inference solved them, substitutes them first.
pub fn selected_parameter_targets<'db>(
    ctx: &mut InferenceContext<'db>,
    selected: (TypeId<'db>, u32),
    is_implicit_self: bool,
    site: Option<Type<'db>>,
    instantiation: Option<&(TypeId<'db>, Vec<Type<'db>>)>,
) -> Option<impl Fn(&InferenceContext<'db>, usize, bool) -> Option<Type<'db>> + use<'db>> {
    let selected_owner = selected.0;
    let selected = ResolvedName::Member {
        owner: selected.0,
        member_index: selected.1,
    };
    if vlie_inference_invocation_checks::invocation_checks::is_erased_by_raw_type(
        ctx,
        &selected,
        is_implicit_self,
        site,
    ) {
        return None;
    }
    let candidate =
        vlie_inference_overload_applicability::overload_selection::candidate_param_lists(
            ctx,
            std::slice::from_ref(&selected),
            is_implicit_self,
            site,
        )
        .into_iter()
        .next()?;
    let method_owner = candidate.own_type_params().map(|(owner, _)| owner);
    let cls_unsubstituted = !is_implicit_self && candidate.cls_subst.is_none();
    let is_vararg = candidate.varargs;
    let params = instantiated_parameters(ctx, method_owner, candidate.params, instantiation);
    Some(
        move |ctx: &InferenceContext<'db>, index: usize, element: bool| {
            let last = params.len().checked_sub(1);
            let target = match params.get(index) {
                Some(p) if !(is_vararg && element && Some(index) == last) => *p,
                _ if is_vararg && element => {
                    last.and_then(|l| params.get(l))
                        .and_then(|p| match p.kind(ctx.db) {
                            TypeKind::Array(element) => Some(*element),
                            _ => None,
                        })?
                }
                _ => return None,
            };
            let open = method_owner.is_some_and(|m| target.mentions_type_param_of(ctx.db, m))
                || (cls_unsubstituted && target.mentions_type_param_of(ctx.db, selected_owner));
            (!open).then_some(target)
        },
    )
}

/// Substitutes `tp_owner`'s type parameters in `ret_ty` from `solved`,
/// preserving every post-solve adjustment to `solved` (widening, blind
/// `Error`, and `K10003` fallback). Only where `solved[i]` is concrete and
/// `sol.inputs[i]` retains a transient capture does this substitute the
/// capture first, then approximates any exit captures on the resulting return
/// type so `MutableList<CAP(*)>` becomes `MutableList<out Any?>` rather than
/// leaking transient captures past the fixup boundary. The type with its
/// captures is kept for `expr_id` in [`InferenceContext::captured_results`].
pub fn substitute_kotlin_result_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tp_owner: vlie_salsa::TypeId<'db>,
    ret_ty: Type<'db>,
    solved: &[Type<'db>],
    sol: &vlie_inference_overload_applicability::call_constraints::Solution<'db>,
) -> Type<'db> {
    if vlie_inference_context::utils::is_java(ctx) || sol.completed_partially {
        return substitute_type_params(ctx, tp_owner, ret_ty, solved);
    }
    let mut has_capture = false;
    let args: Vec<Type<'db>> = solved
        .iter()
        .enumerate()
        .map(|(i, &ty)| {
            if !matches!(ty.kind(ctx.db), TypeKind::Error)
                && let Some(captured) = sol.inputs.get(i).copied().flatten()
                && captured.has_transient_capture(ctx.db)
            {
                has_capture = true;
                captured
            } else {
                ty
            }
        })
        .collect();
    let raw = substitute_type_params(ctx, tp_owner, ret_ty, &args);
    if has_capture || raw.has_transient_capture(ctx.db) {
        ctx.captured_results.insert(expr_id, raw);
        vlie_inference_constraints_kotlin::approximate_exit_captures(ctx.db, ctx.view, raw)
    } else {
        ctx.captured_results.remove(&expr_id);
        raw
    }
}

/// The selection the typing of the diamond creation `expr_id` of `tid`
/// solves through, taken out of the context for the caller to put back:
/// the one it made, while its arguments keep the types it was made for, and
/// a new one when they don't. A body the walk attributes again, a lambda's
/// against another function type, can type an argument anew, which is a new
/// selection (JLS 15.12.2). `None` when `tid` has no class type parameters
/// or isn't a source or class-file class.
pub fn typing_diamond_selection<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
) -> Option<DiamondSelection<'db>> {
    let arg_types = diamond_arg_types(ctx, args);
    if let Some(made) = ctx.diamond_selections.remove(&expr_id)
        && made.tid == tid
        && made.arg_types == arg_types
    {
        return Some(made);
    }
    select_diamond(ctx, expr_id, tid, args, arg_types)
}

/// What a bare use of `name` at `expr_id` reports when it is an extension
/// function no implicit receiver there fits, a call and a read alike.
/// `None` for any other declaration.
pub fn unfit_extension<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> Option<vlie_diagnostics::DiagnosticKind> {
    if !is_extension_function(ctx, name)
        || crate::bare_call_receiver_selection::implicit_receiver_of(ctx, expr_id, name).is_some()
    {
        return None;
    }
    Some(
        if vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr_id)
            .is_empty()
        {
            vlie_diagnostics::DiagnosticKind::KUnresolvedReference
        } else {
            vlie_diagnostics::DiagnosticKind::KUnresolvedReferenceWrongReceiver
        },
    )
}

/// The type of a call's resolved callee when the callee is a **value** — a
/// local/parameter or a property/field member — whose invocation would be an
/// `invoke` on that value. `None` for a callee that is itself a function/method,
/// a type, a package, or an unresolved/typeless binding (those are ordinary
/// calls or handled elsewhere).
pub fn value_callee_type<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    best: &ResolvedName<'db>,
) -> Option<InferTy<'db>> {
    let declared = declared_value_callee_type(ctx, best)?;
    let target = match *best {
        ResolvedName::Local(binding) => NarrowTarget::Local(binding),
        ResolvedName::Captured { owner, binding } => NarrowTarget::Captured { owner, binding },
        _ => return Some(declared),
    };
    Some(match declared {
        InferTy::Resolved(ty) => InferTy::Resolved(ctx.callee_type(call, &target, ty)),
        other => other,
    })
}

/// Whether invoking a value of type `callee_t` is provably a `FunctionExpected`
/// error: the type is a fully-known nominal type that is not a function type and
/// that neither it, its supertypes, nor an in-scope extension provides an `invoke`
/// operator. Returns `false` — no diagnostic — whenever invokability cannot be
/// ruled out (a function type, an `invoke` in scope, or an incompletely-resolved
/// supertype chain that could hide one).
pub fn value_not_invokable<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    callee_ty: &InferTy<'db>,
) -> bool {
    let callee_t = match callee_ty {
        InferTy::Resolved(t) => *t,
        // A numeric literal's type (`Int`, `Double`, …) has no member `invoke`;
        // only an in-scope extension could make it invokable.
        InferTy::IntLiteral
        | InferTy::LongLiteral
        | InferTy::FloatLiteral
        | InferTy::DoubleLiteral => {
            return !scope_has_convention_candidate(ctx, expr_id, None, ConventionName::Invoke);
        }
        // An unsolved inference variable is not soundly decidable — under-report.
        InferTy::Var(_) => return false,
    };
    match callee_t.kind(ctx.db) {
        // A structural function type is directly invokable.
        TypeKind::Function { .. } => false,
        // A nominal value is invokable iff its class/supertype closure or an
        // in-scope extension declares `invoke`. Certain the value is *not*
        // invokable only when the whole closure is known (source or fully-loaded
        // builtins); an opaque bytecode ancestor could hide an `invoke`.
        // A number, a character, a Boolean and `Unit` have no `invoke` of
        // their own, whether or not their class is on the classpath.
        TypeKind::Applied { .. } => {
            let Some(check_ty) = displayable_type_or_erased(ctx, callee_t) else {
                return false;
            };
            let value = vlie_type_views::kotlin_view::primitive_of(ctx.db, check_ty).is_some()
                || vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, check_ty);
            (value || !type_closure_declares_convention(ctx, check_ty, ConventionName::Invoke))
                && !scope_has_convention_candidate(
                    ctx,
                    expr_id,
                    Some(callee_t),
                    ConventionName::Invoke,
                )
                && (value || vlie_inference_receiver_lookup::visible_type_closure::member_closure_complete(ctx, check_ty))
        }
        // Type parameters, intersections, arrays, `Never`, and error types are not
        // soundly decidable here — under-report.
        _ => false,
    }
}
