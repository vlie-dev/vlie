// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolves constructors and selects invocation candidates through receiver types.

use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The classes the declared bounds of the type variable `owner`'s `index`-th
/// name (`declared_bounds::type_param_bound_classes`).
use vlie_inference_context::utils::owner_is_java;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_constraints::receiver_call_constraints::record_retyped_poly_arg;
use vlie_inference_receiver_lookup::call_site::CreationConstructors;
use vlie_inference_receiver_lookup::call_site::displayable_type_or_erased;
use vlie_inference_receiver_lookup::call_site::from_package;

/// A call through a receiver whose class is `tid` with the arguments
/// `receiver_args`, as each language's selection through a receiver reads
/// it (`vlie_inference_expressions::java_member_attribution::type_receiver_selection`,
/// `vlie_inference_call_completion::kotlin_receiver_completion::type_receiver_call`).
pub struct SelectionLookup<'a, 'db> {
    pub call: &'a ReceiverCall<'a, 'db>,
    pub tid: TypeId<'db>,
    pub receiver_args: Box<[TypeArg<'db>]>,
    /// The receiver's enclosing type, whose arguments the members of an inner
    /// class read for the enclosing classes' type variables.
    pub outer: Option<Type<'db>>,
    /// The class type the call selects through, which its diagnosis names.
    pub site: Type<'db>,
    /// The receiver's type as written; see `lookup_method_in_type`.
    pub written: Option<Type<'db>>,
    /// The receiver's supertypes, the receiver captured first
    /// (`capture_receiver`) so a `?` argument carries the receiver's own
    /// declared bound into the ancestor that declares the member, its
    /// arguments propagated so an inherited member of a generic ancestor is
    /// substituted. The receiver's own class sees the raw arguments, since it
    /// capture-converts against the right owner already.
    pub supers: Vec<Type<'db>>,
    /// Whether the call selects in a class through its name, which reaches no
    /// instance member (`class_qualifier`).
    pub through_class_name: bool,
}

impl<'a, 'db> SelectionLookup<'a, 'db> {
    /// The lookup of `call` through the class `tid` with the arguments
    /// `receiver_args`, `site` the receiver's type as written.
    pub fn new(
        ctx: &InferenceContext<'db>,
        call: &'a ReceiverCall<'a, 'db>,
        tid: TypeId<'db>,
        receiver_args: &[TypeArg<'db>],
        site: Option<Type<'db>>,
    ) -> Self {
        let outer = match site.map(|site| site.kind(ctx.db)) {
            Some(TypeKind::Applied { base, outer, .. }) if *base == tid => *outer,
            _ => None,
        };
        let receiver_ty = Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: receiver_args.into(),
                outer,
            },
            Nullability::NotNull,
        );
        let supers = vlie_type_hierarchy::supertypes::parameterized_supertypes(
            ctx.db,
            ctx.view,
            vlie_inference_member_attribution::member_access_and_type_resolution::capture_receiver(
                ctx,
                receiver_ty,
            ),
        )
        .to_vec();
        Self {
            call,
            tid,
            receiver_args: receiver_args.into(),
            outer,
            site: site.unwrap_or(receiver_ty),
            written: site,
            supers,
            through_class_name: false,
        }
    }

    /// The lookup of `call` through the class type `site`; `None` when
    /// `site` is no class type.
    pub fn at_site(
        ctx: &InferenceContext<'db>,
        call: &'a ReceiverCall<'a, 'db>,
        site: Type<'db>,
    ) -> Option<Self> {
        let TypeKind::Applied { base, args, .. } = site.kind(ctx.db) else {
            return None;
        };
        Some(Self::new(ctx, call, *base, args, Some(site)))
    }

    /// The lookup of `call` in the class of `class` through its name, which
    /// reaches no instance member.
    pub fn at_class_name(
        ctx: &InferenceContext<'db>,
        call: &'a ReceiverCall<'a, 'db>,
        class: Type<'db>,
    ) -> Option<Self> {
        Self::at_site(ctx, call, class).map(|lookup| Self {
            through_class_name: true,
            ..lookup
        })
    }

    /// The receiver's class type with its arguments, enclosing type left out.
    pub fn receiver_type(&self, ctx: &InferenceContext<'db>) -> Type<'db> {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base: self.tid,
                args: self.receiver_args.clone(),
                outer: None,
            },
            Nullability::NotNull,
        )
    }
}

/// Whether every declared constructor of `class` was hidden by Kotlin API
/// availability (so a constructor reference `::Class` has no available target).
pub fn class_has_only_api_unavailable_constructors<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
) -> bool {
    creation_constructors(ctx, class, true).is_some_and(|c| {
        c.candidates.is_empty() && c.hidden.is_empty() && !c.default_only && c.had_unavailable_api
    })
}

/// Collect the accessible constructors and retain the first declaration's
/// visibility for access diagnostics. Only an accessible
/// constructor is potentially applicable (JLS 15.9.3, 15.12.2.1), and a
/// `simple_creation`, a `new C(...)` with no class body, reaches a
/// protected one only from C's own package, subclasses included (JLS
/// 6.6.2.2): `new ExecutionException(null)` outside
/// `java.util.concurrent` sees only the public
/// `ExecutionException(Throwable)`.
pub fn creation_constructors<'db>(
    ctx: &InferenceContext<'db>,
    base: TypeId<'db>,
    simple_creation: bool,
) -> Option<CreationConstructors<'db>> {
    let local = matches!(base.origin_ref(ctx.db), DeclOrigin::Local { .. });
    let outside_package =
        simple_creation && !local && base.fqn(ctx.db).package.as_str() != from_package(ctx);
    let mut candidates = Vec::new();
    let mut hidden = Vec::new();
    let mut first_visibility = None;
    let mut any_declared = false;
    let mut had_unavailable_api = false;
    let mut consider = |member_index, visibility| {
        first_visibility.get_or_insert(visibility);
        let constructor = ResolvedName::Member {
            owner: base,
            member_index,
        };
        let kotlin_protected_denied = simple_creation
            && !vlie_inference_context::utils::is_java(ctx)
            && !owner_is_java(ctx, base)
            && visibility == vlie_item_tree::Visibility::Protected
            && vlie_inference_member_attribution::member_access_and_type_resolution::member_access_denied(
                ctx, base, visibility,
            );
        if outside_package && visibility == vlie_item_tree::Visibility::Protected
            || kotlin_protected_denied
            || vlie_inference_member_attribution::member_access_and_type_resolution::constructor_access_denied(
                ctx, base, visibility,
            )
        {
            hidden.push((constructor, visibility));
        } else {
            candidates.push(constructor);
        }
    };
    let source_class = if local {
        // Keep the declaring body's member indices, including synthesized
        // constructors, so declared_signature reads the same declaration.
        let item = vlie_hir_queries::local_class_item(ctx.db, base)?;
        for (index, member) in item.members.iter().enumerate() {
            if let vlie_item_tree::MemberItem::Constructor(ctor) = member {
                any_declared = true;
                if !vlie_name_resolution::is_kotlin_member_available(
                    ctx.db,
                    base,
                    index as u32,
                    ctx.file,
                    vlie_declaration_index::KotlinApiUseSite::Read,
                ) {
                    had_unavailable_api = true;
                    continue;
                }
                consider(index as u32, ctor.visibility);
            }
        }
        item.kind == vlie_item_tree::ClassKind::Class
    } else {
        let decl = ctx.type_decl(base);
        let kotlin_metadata =
            !vlie_inference_context::utils::is_java(ctx) && decl.is_kotlin_class(ctx.db);
        for member in decl.members(ctx.db).iter() {
            // Kotlin metadata names the declared constructors. JVM overloads
            // generated for defaults or @JvmOverloads are Java entry points.
            if matches!(
                member.kind,
                vlie_declaration_types::MemberDeclKind::Constructor { .. }
            ) && (!kotlin_metadata
                || decl
                    .member_kotlin_value_params(ctx.db, member.member_index)
                    .is_some())
            {
                any_declared = true;
                if !vlie_name_resolution::is_kotlin_member_available(
                    ctx.db,
                    base,
                    member.member_index,
                    ctx.file,
                    vlie_declaration_index::KotlinApiUseSite::Read,
                ) {
                    had_unavailable_api = true;
                    continue;
                }
                consider(member.member_index, member.visibility);
            }
        }
        matches!(base.origin_ref(ctx.db), DeclOrigin::Source(_))
            && (decl.kind(ctx.db) == vlie_declaration_types::DeclKind::Class
                || decl.kind(ctx.db) == vlie_declaration_types::DeclKind::AnnotationDecl
                    && !vlie_inference_context::utils::is_java(ctx)
                    && vlie_declaration_index::declaring_language(ctx.db, ctx.view, base)
                        .is_some_and(|language| language.is_kotlin()))
    };
    Some(CreationConstructors {
        candidates,
        hidden,
        first_visibility,
        default_only: source_class && !any_declared,
        had_unavailable_api,
    })
}

/// A Kotlin constructor delegation uses the current instance's class
/// arguments for `this`, or the declared supertype arguments for `super`.
pub fn delegated_class_type<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<Type<'db>> {
    let written = ctx.bwsm.body.delegated_class(expr)?;
    let class = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
        ctx,
        written,
        ctx.expr_position(expr),
    );
    let own =
        vlie_inference_type_lookup::body_scope_type_lookup::enclosing_class_type_with_identity_args(
            ctx,
        );
    if let TypeKind::Applied { base, .. } = class.kind(ctx.db)
        && let TypeKind::Applied { base: owner, .. } = own.kind(ctx.db)
        && base == owner
    {
        Some(own)
    } else {
        Some(class)
    }
}

/// J08015 for the `close()` a `try`-with-resources desugars to, on a
/// `resource` whose type is no `AutoCloseable` (JLS 14.20.3), even though it
/// has a `close()` of its own: a class, a type variable none of whose bounds
/// is one, or a primitive type. Returns whether it reported.
pub fn report_resource_not_auto_closeable<'db>(
    ctx: &mut InferenceContext<'db>,
    close: ExprId<'db>,
    resource: Type<'db>,
) -> bool {
    if !vlie_inference_context::utils::is_java(ctx)
        || ctx.bwsm.source_map.resource_close(&close).is_none()
    {
        return false;
    }
    let Some(checked) = displayable_type_or_erased(ctx, resource) else {
        return false;
    };
    if !vlie_inference_type_lookup::body_scope_type_lookup::bounds_fully_resolved(ctx, checked) {
        return false;
    }
    let auto_closeable = vlie_declaration_index::resolve_type_id_from(
        ctx.db,
        ctx.file,
        "java.lang",
        "AutoCloseable",
    );
    let Some(auto_closeable) = auto_closeable else {
        return false;
    };
    if vlie_inference_functional::reference_targets::proper_may_be_subclass_of(
        ctx,
        checked,
        auto_closeable,
    ) {
        return false;
    }
    let found = ctx.type_printer().display_type(checked);
    let range = ctx.expr_diagnostic_range(close);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::ResourceNotAutoCloseable,
            range,
            [smol_str::SmolStr::new(&found)],
        ));
    true
}

/// Re-type a *poly* argument expression against the chosen invocation's
/// parameter type during the check phase, recording the settled argument type
/// (REQ-5831) with invocation-local Java captures projected out, and recording
/// updated arm types for reference conditionals (`Expr::If`).
///
/// A generic method invocation has no standalone type — its own type
/// parameters are inferred from the target type — and a diamond creation is
/// inferred the same way (§15.9.3): `new ArrayList<>()` passed to a
/// `List<String>` parameter is an `ArrayList<String>`. A reference conditional
/// is a poly expression whose type is its target when each arm, a poly arm
/// re-typed against the target, is compatible with it (JLS 15.25.3); an arm
/// that isn't gives its own type. Diagnostics produced during re-typing are
/// discarded; returns the re-typed result with captures intact for the rest of
/// the invocation's checking, or `None` for a non-poly argument (see
/// [`is_poly_argument`](vlie_inference_type_attribution::invocation_types::is_poly_argument)) or one
/// whose re-typing did not resolve.
pub fn retype_and_record_poly_argument<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    arg_id: ExprId<'db>,
    target: Type<'db>,
) -> Option<Type<'db>> {
    let diagnostics_before = ctx.in_progress.diagnostics.len();
    let ty = Walk::retype_poly_argument_in_place(ctx, arg_id, target);
    ctx.in_progress.diagnostics.truncate(diagnostics_before);
    let t = ty?;
    if !matches!(ctx.bwsm.body.exprs[arg_id], Expr::If { .. }) {
        record_retyped_poly_arg(ctx, arg_id, t);
    }
    Some(t)
}

/// The attributed argument must implement the function type of the SAM
/// constructor, using the same target as callback attribution.
pub fn sam_constructor_applicable<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: TypeId<'db>,
) -> bool {
    let [argument] = call.arg_tys else {
        return false;
    };
    let written = crate::invocation_checks::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    let Some(target) =
        vlie_inference_type_attribution::functional_targets::sam_constructor_parameter(
            ctx, class, &written,
        )
    else {
        return false;
    };
    vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view)
        .with_sam_rule(ctx.sam_rule())
        .is_assignable(
            vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, argument),
            target,
        )
}
