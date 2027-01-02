// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolves member and class types and checks their accessibility at a use site.

use smol_str::SmolStr;
use vlie_hir_queries::{Expr, ExprId, ScopeIdx};
use vlie_name_resolution::{Namespace, ResolvedName, UseSite, resolve_matching_value_in_body};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{CaptureBounds, CaptureSite, InferTy, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_hierarchy::supertypes::nested_type_in;

use vlie_inference_context::utils::object_type;

/// Bound recursive type traversals and body alias expansions against
/// pathologically nested or cyclic types.
use vlie_declaration_types::FieldScope;
use vlie_inference_context::utils::CaptureMode;
use vlie_inference_context::utils::capture_java_type;
use vlie_inference_context::utils::star_capture_bound_in_mode;
use vlie_inference_type_attribution::member_type_projection::KtQualifier;
use vlie_inference_type_attribution::member_type_projection::MAX_DEPTH;
use vlie_inference_type_attribution::member_type_projection::Narrower;
use vlie_inference_type_attribution::member_type_projection::QualifierOutcome;
use vlie_inference_type_attribution::member_type_projection::WildcardProjector;
use vlie_inference_type_attribution::member_type_projection::body_class_signature_type_name;
use vlie_inference_type_attribution::member_type_projection::body_value_member;
use vlie_inference_type_attribution::member_type_projection::check_top_level_visible_at;
use vlie_inference_type_attribution::member_type_projection::context_classifier;
use vlie_inference_type_attribution::member_type_projection::declared_value_member;
use vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id;
use vlie_inference_type_attribution::member_type_projection::enum_constant_member;
use vlie_inference_type_attribution::member_type_projection::file_declares_type_named;
use vlie_inference_type_attribution::member_type_projection::first_superclass;
use vlie_inference_type_attribution::member_type_projection::identity_class_type;
use vlie_inference_type_attribution::member_type_projection::jvm_only_object_member;
use vlie_inference_type_attribution::member_type_projection::kotlin_classifier_in_value_position;
use vlie_inference_type_attribution::member_type_projection::member_visibility_and_name;
use vlie_inference_type_attribution::member_type_projection::package_property;
use vlie_inference_type_attribution::member_type_projection::path_scope;
use vlie_inference_type_attribution::member_type_projection::qualified_nested_class;
use vlie_inference_type_attribution::member_type_projection::report_inaccessible_member_at;
use vlie_inference_type_attribution::member_type_projection::resolve_body_class_signature_type;
use vlie_inference_type_attribution::member_type_projection::sealed_object_leaves;
use vlie_inference_type_attribution::member_type_projection::substitute_class_type_params;
use vlie_inference_type_attribution::member_type_projection::supertypes_fully_resolved;
use vlie_inference_type_attribution::member_type_projection::type_ref_mentions_name;
use vlie_inference_type_attribution::member_type_projection::visibility_word;
use vlie_inference_type_lookup::body_scope_type_lookup::bare_class_type_in_body;
use vlie_inference_type_lookup::body_scope_type_lookup::body_scope_type_name;
use vlie_inference_type_lookup::body_scope_type_lookup::check_top_level_visible;
use vlie_inference_type_lookup::body_scope_type_lookup::class_name_type;
use vlie_inference_type_lookup::body_scope_type_lookup::denotes_several_classifiers;
use vlie_inference_type_lookup::body_scope_type_lookup::enclosing_class_type;
use vlie_inference_type_lookup::body_scope_type_lookup::enclosing_class_type_with_identity_args;
use vlie_inference_type_lookup::body_scope_type_lookup::enclosing_named_superclass_type;
use vlie_inference_type_lookup::body_scope_type_lookup::implicit_receiver_candidates;
use vlie_inference_type_lookup::body_scope_type_lookup::in_package_of;
use vlie_inference_type_lookup::body_scope_type_lookup::innermost_class;
use vlie_inference_type_lookup::body_scope_type_lookup::is_local_read;
use vlie_inference_type_lookup::body_scope_type_lookup::is_read_candidate;
use vlie_inference_type_lookup::body_scope_type_lookup::java_private_denied;
use vlie_inference_type_lookup::body_scope_type_lookup::kotlin_classifier_value;
use vlie_inference_type_lookup::body_scope_type_lookup::lexical_enclosing_classes;
use vlie_inference_type_lookup::body_scope_type_lookup::local_class_type_id;
use vlie_inference_type_lookup::body_scope_type_lookup::member_alias_in_body;
use vlie_inference_type_lookup::body_scope_type_lookup::mentions_local_class;
use vlie_inference_type_lookup::body_scope_type_lookup::narrower_bound;
use vlie_inference_type_lookup::body_scope_type_lookup::report_inaccessible_enclosing_type;
use vlie_inference_type_lookup::body_scope_type_lookup::resolve_in_method_scope;
use vlie_inference_type_lookup::body_scope_type_lookup::resolve_member_type_ref;
use vlie_inference_type_lookup::body_scope_type_lookup::resolve_name_as_type_id;
use vlie_inference_type_lookup::body_scope_type_lookup::resolve_qualifier_as_type_id;
use vlie_inference_type_lookup::body_scope_type_lookup::resolve_via_method_type_param_scope;

/// Access denied.
pub fn access_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    visibility: vlie_item_tree::Visibility,
    constructor: bool,
) -> bool {
    if !vlie_inference_context::utils::is_java(ctx)
        && !matches!(owner.origin(ctx.db), DeclOrigin::Bytecode)
        && (visibility == vlie_item_tree::Visibility::Private
            || visibility == vlie_item_tree::Visibility::Protected && !constructor)
    {
        // Java's `protected` includes the package (JLS 6.6.2), and Kotlin
        // reads it so.
        if visibility == vlie_item_tree::Visibility::Protected
            && vlie_inference_context::utils::owner_is_java(ctx, owner)
            && in_package_of(ctx, owner)
        {
            return false;
        }
        return kotlin_class_access_denied(ctx, owner, visibility);
    }
    let from_file = ctx.func.file(ctx.db);
    let from_package = vlie_inference_receiver_lookup::call_site::from_package(ctx);
    // Java private access is decided by the top-level class alone (JLS
    // 6.6.1), never by file: a project with two source trees declaring the
    // same class resolves a name to either copy.
    if matches!(ctx.fim().language, vlie_core::Language::Java)
        && visibility == vlie_item_tree::Visibility::Private
    {
        return java_private_denied(ctx, owner, visibility);
    }
    // A protected member of another package is accessible only in a class
    // that is a subclass of its owner (JLS 6.6.2), which the visibility of
    // its origin can't tell, so AssertJ's protected `extracting(Function,
    // AssertFactory)` is no candidate in a junit test.
    if matches!(ctx.fim().language, vlie_core::Language::Java)
        && !constructor
        && visibility == vlie_item_tree::Visibility::Protected
        && owner.fqn(ctx.db).package.as_str() != from_package.as_str()
    {
        let owner_raw = Type::new(
            ctx.db,
            TypeKind::Applied {
                base: owner,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        );
        let mut checker = vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view);
        return !implicit_receiver_candidates(ctx).into_iter().any(|class| {
            matches!(class.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner)
                || vlie_type_hierarchy::supertypes::parameterized_supertypes(
                    ctx.db, ctx.view, class,
                )
                .iter()
                .any(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner))
                || checker.is_subtype(class, owner_raw)
        });
    }
    !vlie_name_resolution::visible_by_origin(ctx.db, owner, visibility, from_file, &from_package)
}

/// JLS §4.10.2 capture conversion at the receiver of a member access, followed
/// immediately by upward projection (`SPC-0580`, "Capture conversion").
///
/// Each top-level `?` argument of `receiver` becomes the corresponding type
/// parameter's declared bound. This has to happen *before* the supertype walk:
/// the wildcard belongs to the receiver's own class, so the bound that applies
/// is the receiver's (`EnumSet<E extends Enum<E>>`), not that of whichever
/// ancestor declares the member (`AbstractCollection<E>`, unbounded). Capturing
/// after the walk made `EnumSet<?>.iterator()` an `Iterator<Object>`.
///
/// An unbounded parameter captures to `Object`, which is exactly what the
/// substitution after the walk produced, so only bounded parameters change.
/// `? extends X` and `? super X` are left as written; that substitution already
/// takes their `X`.
pub fn capture_receiver<'db>(ctx: &InferenceContext<'db>, receiver: Type<'db>) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = receiver.kind(ctx.db) else {
        return receiver;
    };
    if !args.iter().any(|a| matches!(a, TypeArg::Star)) {
        return receiver;
    }
    let solved = type_args_as_solved(ctx, *base, args);
    let captured: Box<[TypeArg<'db>]> = args
        .iter()
        .zip(solved)
        .map(|(a, ty)| match a {
            TypeArg::Star => TypeArg::Invariant(ty),
            other => other.clone(),
        })
        .collect();
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: captured,
            outer: *outer,
        },
        receiver.nullability(ctx.db),
    )
}

/// K04002 at `range` for a Kotlin operator that calls `function`, a member
/// or a top-level function its visibility hides from the code under
/// inference.
pub fn check_function_visible<'db>(
    ctx: &mut InferenceContext<'db>,
    function: &ResolvedName<'db>,
    range: rowan::TextRange,
) {
    if let Some((owner, member_index)) = vlie_inference_context::utils::called_member(ctx, function)
    {
        check_member_visible_at(ctx, owner, member_index, range);
    }
}

/// Check member visible.
pub fn check_member_visible<'db>(
    ctx: &mut InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    expr_id: ExprId<'db>,
) {
    let range = ctx.access_range(expr_id);
    check_member_visible_at(ctx, owner, member_index, range);
}

/// [`check_member_visible`] for a use reported at `range`.
pub fn check_member_visible_at<'db>(
    ctx: &mut InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    range: rowan::TextRange,
) {
    // A member of a Kotlin file's facade is a top-level declaration.
    if let DeclOrigin::Source(decl_file_id) = owner.origin(ctx.db)
        && ctx.type_decl(owner).is_kotlin_file_facade(ctx.db)
    {
        check_top_level_visible_at(ctx, decl_file_id, member_index, range);
        return;
    }
    let Some((visibility, member_name)) = member_visibility_and_name(ctx, owner, member_index)
    else {
        return;
    };
    let constructor = member_name == vlie_item_tree::CONSTRUCTOR_NAME;
    if !access_denied(ctx, owner, visibility, constructor) {
        return;
    }
    report_inaccessible_member_at(ctx, range, owner, visibility, member_name);
}

/// Classify an unresolved base name that may head a dotted qualifier
/// (`com.nosuch.Pkg.field`). Walks the enclosing `FIELD_ACCESS_EXPR` chain from
/// the base's CST node, reconstructing the qualifier segments, then resolves them
/// left-to-right: a prefix that names a **type** ends the qualifier (the rest are
/// members); a segment that names a real **package** (`vlie_declaration_index::package_exists`)
/// extends the prefix; the first segment that is neither is the unresolved
/// qualifier segment (J06001). Sound against valid fully-qualified references
/// (`com.sun.Foo.bar`) — those find a type before any segment fails.
pub fn classify_qualifier<'db>(
    ctx: &mut InferenceContext<'db>,
    base_expr: ExprId<'db>,
) -> QualifierOutcome {
    // The base must be the receiver of a field access to be a qualifier.
    // Segment 0 is the base name; each enclosing field access adds its
    // member name. The outermost member is the accessed value, not a qualifier.
    let sites = std::sync::Arc::clone(ctx.sites());
    let Some(segments) = sites.java().dotted_names_in_body(&base_expr) else {
        return QualifierOutcome::NotQualifier;
    };
    // Walk the qualifier (all but the final member segment).
    if segments.len() < 2 {
        return QualifierOutcome::NotQualifier;
    }
    let type_params = vlie_inference_context::utils::in_scope_type_param_names(ctx);
    let mut pkg = String::new();
    let mut previous_end = None;
    for (seg, range) in &segments[..segments.len() - 1] {
        // The selection of `seg`, from the `.` after the previous segment
        // through `seg`; the diagnostic layer trims the trivia before the `.`.
        let selection = previous_end
            .filter(|&end| end <= range.end())
            .map_or(*range, |end| rowan::TextRange::new(end, range.end()));
        previous_end = Some(range.end());
        if pkg.is_empty() {
            // The leading segment is resolved through the file's imports (so a
            // `java.lang` type like `System`/`Math` used as a static receiver, or
            // an imported/same-package type, counts), and an in-scope type
            // parameter used as a receiver (`T.value`) is likewise not an unknown
            // qualifier. It is exactly the single-segment name `infer_path` is
            // classifying, so visibility is left to that caller's own
            // `resolve_name_as_type_id`/`report_inaccessible_type` fallback rather
            // than reported here too — reporting it here as well would double the
            // diagnostic for the same root cause.
            if type_params.contains(seg.as_str())
                || name_resolves_as_type(ctx, seg, Some(range.start()))
            {
                return QualifierOutcome::Resolved;
            }
            // Two on-demand imports making two types visible under the name
            // leave it ambiguous, not missing (JLS 7.5.2): `List.of()` with
            // `java.util.*` and `java.awt.*`.
            if vlie_name_resolution::on_demand_types(ctx.db, ctx.fim(), seg.as_str()).len() > 1 {
                return QualifierOutcome::Ambiguous(*range);
            }
        } else if let Some(tid) =
            vlie_declaration_index::resolve_type_id_from(ctx.db, ctx.fim().file, &pkg, seg.as_str())
        {
            // J04006: unlike the leading segment above, a *non-leading* qualifier
            // segment is never independently classified by `infer_path` — this is
            // the only place it is ever resolved, so an inaccessible type here
            // needs its own resolve-then-flag check or it resolves silently with
            // no diagnostic at all. javac reports it at the selecting `.`.
            report_inaccessible_type(ctx, tid, selection);
            return QualifierOutcome::Resolved; // a type — the rest are members
        }
        let joined = if pkg.is_empty() {
            seg.to_string()
        } else {
            format!("{pkg}.{seg}")
        };
        if vlie_declaration_index::package_exists(ctx.db, ctx.fim().language, &joined) {
            pkg = joined;
            continue;
        }
        // javac reads every qualifier segment but the last as a package and
        // reports at the `.` selecting the last, so the range runs from the
        // unresolved segment through it (ADR-0531).
        let last = segments[segments.len() - 2].1;
        let range = range.cover(last);
        if segments.len() == 2 {
            // In `x.m()`, javac looks for a variable once `x` fails type
            // lookup (JLS 15.12.1). Reuse the simple-name checks, including
            // visibility and the enclosing hierarchy's completeness.
            if ctx.call_receivers.contains(&base_expr) {
                return QualifierOutcome::NotQualifier;
            }
            return QualifierOutcome::UnresolvedValueQualifier(seg.clone(), range);
        }
        return QualifierOutcome::UnresolvedSegment(seg.clone(), range);
    }
    QualifierOutcome::Resolved
}

/// Whether code in the function under inference may not call a constructor
/// of `owner` declared with `visibility`. A protected constructor of another
/// package is reached through `super(..)` or an anonymous class (JLS
/// 6.6.2.2), which the caller decides from the creation's form, so the
/// subclass rule of a protected member doesn't apply.
pub fn constructor_access_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    visibility: vlie_item_tree::Visibility,
) -> bool {
    access_denied(ctx, owner, visibility, true)
}

/// Return the declared superclass type for `super` expressions.
///
/// Reads `ClassItem.superclass` TypeRef from the item tree and resolves it.
/// Falls back to `Object` when the superclass is absent or cannot be resolved.
pub fn enclosing_superclass_type<'db>(
    ctx: &InferenceContext<'db>,
    qualifier: Option<&str>,
) -> Type<'db> {
    // `I.super` names the direct superinterface `I` of the enclosing class,
    // and `Outer.super` the superclass of the enclosing class `Outer`
    // (JLS 15.11.2, 15.12.1).
    if let Some(name) = qualifier.map(|q| q.rsplit('.').next().unwrap_or(q)) {
        let this_ty = enclosing_class_type_with_identity_args(ctx);
        let named = |t: &Type<'db>| match t.kind(ctx.db) {
            TypeKind::Applied { base, .. } => base
                .fqn(ctx.db)
                .class_path
                .last()
                .is_some_and(|s| s.as_str() == name),
            _ => false,
        };
        if let Some(interface) =
            vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, this_ty)
                .iter()
                .find(|s| named(s))
        {
            return *interface;
        }
        let outer = lexical_enclosing_classes(ctx)
            .into_iter()
            .map(|(class, _)| identity_class_type(ctx, class))
            .find(named);
        if let Some(outer) = outer {
            return first_superclass(ctx, outer);
        }
    }
    // A method of an anonymous or local class: `super` is that class's own
    // superclass, `Object` for an anonymous class of an interface.
    if ctx.func.inner_class(ctx.db).is_some() {
        return first_superclass(ctx, enclosing_class_type(ctx));
    }
    enclosing_named_superclass_type(ctx)
}

/// The type of `owner`'s field `member_idx`, declared `ty`, read through the
/// receiver type `site`, which sees `owner` as `owner_ty`: `owner`'s own
/// parameters take `owner_ty`'s arguments, and an enclosing class's take the
/// arguments of `owner_ty`'s enclosing type, so `Outer<String>.Inner`'s
/// `T val` is a `String`. An instance field of a raw type has its erased
/// type (JLS 4.8): a raw `Settings`'s `Class<T> type` is a raw `Class`, not
/// `Class<Object>`, and so does one `site` reaches through a raw supertype. A
/// static field is no member of any parameterization, so it keeps its
/// declared type.
pub fn field_type_through_receiver<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_idx: u32,
    ty: Type<'db>,
    site: Type<'db>,
    owner_ty: Type<'db>,
) -> Type<'db> {
    let (receiver_args, outer): (&[TypeArg<'db>], _) = match owner_ty.kind(ctx.db) {
        TypeKind::Applied { args, outer, .. } => (args, *outer),
        _ => (&[], None),
    };
    let decl = ctx.type_decl(owner);
    // An interface's fields are implicitly static (JLS 9.3).
    let is_static = matches!(
        decl.kind(ctx.db),
        vlie_declaration_types::DeclKind::Interface
            | vlie_declaration_types::DeclKind::FunInterface
            | vlie_declaration_types::DeclKind::AnnotationDecl
    ) || decl
        .member(ctx.db, member_idx)
        .is_some_and(|m| m.modifiers.contains(vlie_item_tree::Modifiers::STATIC));
    if !is_static
        && vlie_inference_context::utils::is_java(ctx)
        && vlie_inference_receiver_lookup::overload_inputs::member_of_raw_type(ctx, owner, site)
    {
        return vlie_inference_type_attribution::application_diagnostics::erasure(ctx, ty);
    }
    let ty = vlie_inference_context::context::substitute_enclosing(ctx.db, outer, ty);
    substitute_receiver_args(ctx, owner, ty, receiver_args)
}

/// The type an unqualified access to a member of `owner` is made on (JLS
/// 15.12.1, 15.11): the receiver of the extension around the access or the
/// innermost enclosing class, applied to its own type parameters, that is
/// `owner` or has it among its supertypes, or the class enclosing `ctx.func`
/// when none is.
pub fn implicit_receiver_for_owner<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> Type<'db> {
    vlie_inference_receiver_lookup::receiver_scope::body_receivers(ctx)
        .into_iter()
        .find(|self_ty| {
            let TypeKind::Applied { base, .. } = self_ty.kind(ctx.db) else {
                return false;
            };
            *base == owner
                || vlie_type_hierarchy::supertypes::parameterized_supertypes(
                    ctx.db, ctx.view, *self_ty,
                )
                .iter()
                .any(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner))
        })
        .unwrap_or_else(|| enclosing_class_type_with_identity_args(ctx))
}

/// The receiver supplying a lexically selected property. Private Kotlin
/// properties are visible only through their declaring class, never through
/// an inheriting receiver, even inside that declaration's lexical scope.
pub fn implicit_receiver_for_property<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Type<'db> {
    if !vlie_inference_context::utils::is_java(ctx)
        && member_visibility_and_name(ctx, owner, member_index)
            .is_some_and(|(visibility, _)| visibility == vlie_item_tree::Visibility::Private)
    {
        return identity_class_type(ctx, owner);
    }
    implicit_receiver_for_owner(ctx, owner)
}

/// JLS §15.12.1: an unqualified method invocation is invoked on `this`, so a
/// member `owner` declares reaches the enclosing type's own class type
/// parameters only after being reparameterized along the path from the
/// enclosing type down to `owner` — never as `owner`'s bare, declared
/// placeholders. `owner`'s own type arguments *as seen from* the enclosing
/// type (found by walking
/// [`vlie_type_hierarchy::supertypes::parameterized_supertypes`] from
/// the enclosing type's identity instantiation), or `None` when
/// `owner` declares no type parameters of its own (nothing to
/// substitute) or the enclosing type's own identity args aren't
/// available (a static context, or no enclosing type at all).
///
/// This is vavr's `HashMap<K, V>` calling its own inherited
/// `Value<T>.toJavaMap(...)`: `owner` is `Value`, and `T` is `Value`'s own
/// placeholder — but reached from `HashMap<K, V>`, `T` is actually
/// `Tuple2<K, V>`, several interfaces up the chain
/// (`HashMap<K,V> -> ... -> Traversable<Tuple2<K,V>> -> Value<T>`). Every
/// caller that resolves an implicit-self member call's own parameter or
/// return types needs this same substitution, or `owner`'s class type
/// parameters stay unbound placeholders through overload applicability,
/// disambiguation, and invocation typing alike.
pub fn implicit_self_type_args_for_owner<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> Option<Vec<Type<'db>>> {
    if vlie_hir_queries::class_type_params(ctx.db, ctx.view, owner).is_empty() {
        return None;
    }
    // The innermost enclosing class of which the method is a member is the
    // one searched (JLS 15.12.1), so an anonymous or inner class calling a
    // method its enclosing class inherits reads that class's arguments.
    vlie_inference_receiver_lookup::receiver_scope::body_receivers(ctx)
        .into_iter()
        .find_map(|self_ty| owner_args_seen_from(ctx, self_ty, owner))
}

/// The access the type `type_id` declares when it forbids the body being
/// typed to use the type, `None` when the body may use it. Both languages
/// use the declaration's visibility in the current compilation view.
pub fn inaccessible_type_visibility<'db>(
    ctx: &InferenceContext<'db>,
    type_id: TypeId<'db>,
) -> Option<vlie_item_tree::Visibility> {
    match type_id.origin(ctx.db) {
        DeclOrigin::Source(_) | DeclOrigin::Bytecode => {}
        _ => return None,
    }
    let visibility = ctx.type_decl(type_id).visibility(ctx.db);
    if !vlie_inference_context::utils::is_java(ctx)
        && matches!(
            visibility,
            vlie_item_tree::Visibility::Private | vlie_item_tree::Visibility::Protected
        )
        && type_id.fqn_ref(ctx.db).class_path.len() > 1
        && let Some(enclosing) =
            vlie_declaration_index::enclosing_class_type_id_in(ctx.db, ctx.view, type_id)
        && !(visibility == vlie_item_tree::Visibility::Protected
            && vlie_inference_context::utils::owner_is_java(ctx, enclosing)
            && in_package_of(ctx, enclosing))
        && kotlin_class_access_denied(ctx, enclosing, visibility)
    {
        return Some(visibility);
    }
    let from_file = ctx.func.file(ctx.db);
    let from_package = vlie_inference_receiver_lookup::call_site::from_package(ctx);
    let visible = !java_private_denied(ctx, type_id, visibility)
        && vlie_name_resolution::visible_by_origin(
            ctx.db,
            type_id,
            visibility,
            from_file,
            &from_package,
        );
    (!visible).then_some(visibility)
}

/// Whether a subtype in `access_pkg` inherits field `member_idx` of `owner`
/// (JLS 8.2) and the function under inference may access it.
pub fn inherited_field_accessible<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_idx: u32,
    access_pkg: &SmolStr,
) -> bool {
    let Some((vis, _)) = member_visibility_and_name(ctx, owner, member_idx) else {
        return true;
    };
    let not_inherited = vis == vlie_item_tree::Visibility::Private
        || (vis == vlie_item_tree::Visibility::PackagePrivate
            && owner.fqn(ctx.db).package != *access_pkg);
    !not_inherited && !member_access_denied(ctx, owner, vis)
}

/// A simple type name in the signature of `ctx.func`, a member of a local
/// or anonymous class, as the scopes around the class give it
/// (`supertypes::body_class_signature_name`). jetty's `new Rule() { Handler
/// matchAndApply(Handler input) }` names `Rule.Handler`, which the class
/// inherits, over an imported `Handler`. Another local class of a declaring
/// body is the one in scope where the class is declared, so of spring's
/// `ExtendedBeanInfoTests`, which declares a `class C` in each of several
/// blocks, each block's classes name its own `C`.
pub fn inner_signature_type_name<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> Option<vlie_inference_context::context::BodyTypeName<'db>> {
    innermost_class(ctx).and_then(|class| body_class_signature_type_name(ctx, class, name))
}

/// `owner`'s type arguments as a Java call through `receiver` sees them in its
/// candidates' parameter types: the receiver capture-converted (JLS 5.1.10),
/// then walked to `owner`. `None` when the receiver doesn't reach `owner` as a
/// parameterized type, a raw receiver among them, so the parameters stay as
/// declared.
///
/// The capture happens before the walk because a wildcard belongs to the
/// receiver's own class, whose declared bound is the one met with it.
pub fn java_captured_type_args<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    receiver: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    if vlie_hir_queries::class_type_params(ctx.db, ctx.view, owner).is_empty() {
        return None;
    }
    let captured = capture_java_type(ctx, receiver, CaptureSite::Receiver);
    let args = match captured.kind(ctx.db) {
        TypeKind::Applied { base, args, .. } if *base == owner => args.clone(),
        TypeKind::Applied { .. } | TypeKind::Intersection(_) => {
            vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, captured)
                .iter()
                .find_map(|s| match s.kind(ctx.db) {
                    TypeKind::Applied { base, args, .. } if *base == owner => Some(args.clone()),
                    _ => None,
                })?
        }
        _ => return None,
    };
    if args.is_empty() {
        return None;
    }
    Some(type_args_as_solved(ctx, owner, &args))
}

/// Whether the Kotlin body under inference can't access member
/// `member_index` of `owner`, a class file javac compiled, whose access flags
/// are those Kotlin reads. A Kotlin class file's are not: they leave out what
/// only its metadata says.
pub fn java_class_file_member_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    use vlie_item_tree::Visibility;
    if !matches!(owner.origin(ctx.db), DeclOrigin::Bytecode)
        || !vlie_inference_context::utils::owner_is_java(ctx, owner)
    {
        return false;
    }
    let Some(member) = ctx.type_decl(owner).member(ctx.db, member_index) else {
        return false;
    };
    match member.visibility {
        Visibility::Private => true,
        Visibility::PackagePrivate => !in_package_of(ctx, owner),
        Visibility::Protected => {
            !in_package_of(ctx, owner)
                && kotlin_class_access_denied(ctx, owner, Visibility::Protected)
        }
        Visibility::Internal | Visibility::Public => false,
    }
}

/// Whether the top receiver type comes from an attributed callback input.
/// Unlike a recovery expression typed as the top class, these three lexical
/// receiver forms retain the parameter or receiver type given to the body.
pub fn known_callback_top<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    let top = |ty: Type<'db>| {
        ctx.pcla
            .receiver_lookup_type(ctx.db, ty)
            .is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
    };
    // A read of a local initialized from the callback input retains the
    // same open variable and its attributed lookup view.
    if let InferTy::Resolved(raw) = ctx.expr_ty(expr)
        && ctx.pcla.receiver_lookup_type(ctx.db, raw) != raw
        && top(raw)
    {
        return true;
    }
    if let Some(it) = vlie_inference_type_lookup::implicit_parameter_context::implicit_it(ctx, expr)
    {
        return it.ty.is_some_and(top);
    }
    if let Expr::This { qualifier } = &ctx.bwsm.body.exprs[expr] {
        return vlie_inference_receiver_lookup::receiver_scope::kotlin_this(
            ctx,
            expr,
            qualifier.as_deref(),
        )
        .is_some_and(|(receiver, ty)| {
            matches!(receiver, vlie_hir_queries::PropertyReceiver::Lambda { .. }) && top(ty)
        });
    }
    let binding = match &ctx.bwsm.body.exprs[expr] {
        Expr::LocalRef(binding) => *binding,
        _ => match ctx.in_progress.path_resolutions.get(expr) {
            Some(ResolvedName::Local(binding)) => *binding,
            _ => return false,
        },
    };
    if !matches!(ctx.binding_types.get(&binding), Some(InferTy::Resolved(ty)) if top(*ty)) {
        return false;
    }
    let supplies = |lambda| {
        matches!(&ctx.bwsm.body.exprs[lambda], Expr::Lambda { params, .. }
            if params.iter().any(|&pat| matches!(ctx.bwsm.body.pats[pat],
                vlie_hir_queries::Pat::Bind { binding: parameter, .. } if parameter == binding)))
    };
    ctx.lambda_frames
        .iter()
        .any(|(lambda, _)| supplies(*lambda))
        || ctx.lambda_targets.keys().copied().any(supplies)
}

/// Whether a member of the Kotlin class `owner` that is `private` or
/// `protected` is hidden from the function under inference: a private one is
/// visible inside the class that declares it, its nested classes included,
/// and a protected one also inside a subclass. A companion object's members
/// are visible where its class's own are.
pub fn kotlin_class_access_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    visibility: vlie_item_tree::Visibility,
) -> bool {
    let is_companion =
        ctx.type_decl(owner).kind(ctx.db) == vlie_declaration_types::DeclKind::CompanionObject;
    let declares = |class: TypeId<'db>| {
        class == owner
            || is_companion
                && vlie_declaration_index::companion_type_id_in(ctx.db, ctx.view, class)
                    == Some(owner)
    };
    let is_declaring = |ty: &Type<'db>| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if declares(*base));
    let enclosing = implicit_receiver_candidates(ctx);
    if enclosing.iter().any(is_declaring) {
        return false;
    }
    if visibility == vlie_item_tree::Visibility::Private {
        return true;
    }
    // A supertype that doesn't resolve may be the declaring class.
    !enclosing.iter().any(|class| {
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, *class)
            .iter()
            .any(is_declaring)
            || matches!(class.kind(ctx.db), TypeKind::Applied { .. })
                && !supertypes_fully_resolved(ctx, *class)
    })
}

/// Classify a bare Kotlin name that resolved to nothing and heads a dotted access
/// (`com.example.Foo`, `nonexistent.member`). Reconstructs the dotted-qualifier
/// segments from the CST and resolves the prefix left-to-right: a leading segment
/// that names an in-scope type, or a prefix that names a real package or type,
/// makes the whole qualifier resolved; the first segment that is neither a package
/// nor a type is a genuinely unresolved reference. A leading type parameter is no
/// qualifier and is reported as one (K09016), so it leaves nothing to report here.
/// A name that is not a dotted-access receiver is `NotQualifier`.
pub fn kotlin_classify_qualifier<'db>(
    ctx: &mut InferenceContext<'db>,
    base_expr: ExprId<'db>,
) -> KtQualifier {
    // The base must be the receiver of a dot access to be a qualifier.
    let Some(segments) = ctx
        .kotlin_sites()
        .dotted_names_in_body(&base_expr)
        .map(<[_]>::to_vec)
    else {
        return KtQualifier::NotQualifier;
    };
    if segments.len() < 2 {
        return KtQualifier::NotQualifier;
    }
    let type_params = vlie_inference_context::utils::in_scope_type_param_names(ctx);
    let mut pkg = String::new();
    for (seg, range) in &segments[..segments.len() - 1] {
        if pkg.is_empty() {
            // The leading segment is exactly the single-segment name `infer_path`
            // is classifying, so visibility is left to that caller's own
            // `resolve_name_as_type_id`/`report_inaccessible_type` fallback rather
            // than reported here too — reporting it here as well would double the
            // diagnostic for the same root cause.
            if name_resolves_as_type(ctx, seg, Some(range.start())) {
                return KtQualifier::Resolved;
            }
            if denotes_several_classifiers(ctx, seg, Some(range.start())) {
                return KtQualifier::NotQualifier;
            }
        } else if let Some(tid) =
            vlie_name_resolution::package_class(ctx.db, ctx.fim().file, &pkg, seg.as_str())
        {
            // K04004: unlike the leading segment above, a *non-leading* qualifier
            // segment is never independently classified by `infer_path` — this is
            // the only place it is ever resolved, so an inaccessible type here
            // needs its own resolve-then-flag check or it resolves silently with
            // no diagnostic at all.
            report_inaccessible_type(ctx, tid, *range);
            return KtQualifier::Resolved;
        } else if package_property(
            ctx,
            &pkg,
            seg,
            vlie_declaration_index::KotlinApiUseSite::Read,
        )
        .is_some()
        {
            // The rest of the chain selects members of its value.
            return KtQualifier::Resolved;
        }
        let joined = if pkg.is_empty() {
            seg.to_string()
        } else {
            format!("{pkg}.{seg}")
        };
        if vlie_declaration_index::package_exists(ctx.db, ctx.fim().language, &joined) {
            pkg = joined;
            continue;
        }
        if pkg.is_empty() && type_params.contains(seg.as_str()) {
            return KtQualifier::Resolved;
        }
        return KtQualifier::UnresolvedSegment(seg.clone(), *range);
    }
    KtQualifier::Resolved
}

/// Whether the Kotlin body under inference can't access the source member
/// `member_index` of `owner`. A private one is accessible in the class that
/// declares it and in the classes nested there, and a companion object's in
/// the class around it too, wherever in the file the access is.
pub fn kotlin_member_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    let Some((visibility, _)) = member_visibility_and_name(ctx, owner, member_index) else {
        return java_class_file_member_denied(ctx, owner, member_index);
    };
    if visibility != vlie_item_tree::Visibility::Private
        || ctx.type_decl(owner).is_kotlin_file_facade(ctx.db)
    {
        return access_denied(ctx, owner, visibility, false);
    }
    !lexical_enclosing_classes(ctx)
        .into_iter()
        .any(|(class, _)| {
            class == owner
                || vlie_declaration_index::companion_type_id_in(ctx.db, ctx.view, class)
                    == Some(owner)
        })
}

/// Whether the Kotlin body under inference can't reach the source member
/// `member_index` of `owner` through a receiver of the class `site`, so that
/// an extension of the name comes before it. A subclass has no private member
/// of its superclass, even where the body can access that.
pub fn kotlin_member_hidden<'db>(
    ctx: &InferenceContext<'db>,
    site: TypeId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    if site != owner && jvm_only_object_member(ctx, owner, member_index) {
        return true;
    }
    kotlin_member_denied(ctx, owner, member_index)
        || site != owner
            && member_visibility_and_name(ctx, owner, member_index)
                .is_some_and(|(visibility, _)| visibility == vlie_item_tree::Visibility::Private)
}

/// The visibility of a lexical Kotlin name in the body that reads it.
pub fn kotlin_path_visible<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    match *candidate {
        ResolvedName::Member {
            owner,
            member_index,
        } => !kotlin_member_denied(ctx, owner, member_index),
        ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => {
            if kotlin_member_denied(ctx, owner, member_index) {
                return false;
            }
            // A private member of a superclass is not inherited even inside
            // the class that declares it.
            vlie_inference_receiver_lookup::receiver_scope::extension_type(ctx, None)
                .and_then(|ty| {
                    vlie_inference_receiver_lookup::receiver_scope::class_with_members_of(
                        ctx, ty, owner,
                    )
                })
                .is_none_or(|ty| match *ty.kind(ctx.db) {
                    TypeKind::Applied { base, .. } => {
                        !kotlin_member_hidden(ctx, base, owner, member_index)
                    }
                    _ => true,
                })
        }
        _ => true,
    }
}

/// Whether every field or property `name` that a receiver of type `receiver`
/// declares or inherits is hidden from the Kotlin body under inference
/// ([`kotlin_member_hidden`]). Returns `false` when no matching member exists
/// or when any matching member in the hierarchy is accessible. A declared
/// Java instance field hides inherited Java fields of the same name while
/// inherited Kotlin properties survive (matching kotlinc's
/// `JavaClassUseSiteMemberScope.collectProperties`). The property's type isn't
/// read, as it can depend on the body.
pub fn kotlin_property_hidden<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    scope: FieldScope,
) -> bool {
    kotlin_property_hidden_for_use(
        ctx,
        receiver,
        name,
        scope,
        vlie_declaration_index::KotlinApiUseSite::Read,
    )
}

/// Kotlin property hidden for use.
pub fn kotlin_property_hidden_for_use<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    scope: FieldScope,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> bool {
    let declared = |ty: Type<'db>, site_scope: FieldScope| {
        let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
            return None;
        };
        if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, *base) {
            return body_value_member(&members, name, site_scope).map(|(index, member)| {
                (
                    *base,
                    index,
                    matches!(member, vlie_item_tree::MemberItem::Property(_)),
                )
            });
        }
        let decl = ctx.type_decl(*base);
        let member = declared_value_member(ctx, &decl, name, site_scope)?;
        if matches!(
            member.kind,
            vlie_declaration_types::MemberDeclKind::EnumConstant
        ) {
            return None;
        }
        Some((
            *base,
            member.member_index,
            matches!(
                member.kind,
                vlie_declaration_types::MemberDeclKind::Property { .. }
            ),
        ))
    };
    let mut saw_hidden = false;
    for site in vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver) {
        let TypeKind::Applied { base, .. } = site.kind(ctx.db) else {
            continue;
        };
        let site_scope =
            vlie_inference_receiver_lookup::receiver_scope::narrow_field_scope(ctx, site, scope);
        let mut saw_field = false;
        if let Some((owner, index, is_property)) = declared(site, site_scope) {
            if !kotlin_member_hidden(ctx, *base, owner, index) {
                return false;
            }
            if vlie_name_resolution::is_kotlin_member_available(
                ctx.db, owner, index, ctx.file, use_site,
            ) {
                saw_hidden = true;
            }
            if !is_property {
                saw_field = true;
            }
        }
        for &super_ty in
            vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, site).iter()
        {
            let Some((owner, index, is_property)) = declared(super_ty, site_scope) else {
                continue;
            };
            if saw_field && !is_property {
                continue;
            }
            if !kotlin_member_hidden(ctx, *base, owner, index) {
                return false;
            }
            if vlie_name_resolution::is_kotlin_member_available(
                ctx.db, owner, index, ctx.file, use_site,
            ) {
                saw_hidden = true;
            }
            if !is_property {
                saw_field = true;
            }
        }
    }
    saw_hidden
}

/// The type of the non-method member at `member_index` of `owner`, a local or
/// anonymous class: a local class's field or property type. Method returns are
/// handled by `vlie_inference_overload_applicability::candidate_constraints::declared_method_return`.
pub fn local_or_anon_member_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> InferTy<'db> {
    match vlie_hir_queries::local_or_anon_member_field(ctx.db, owner, member_index) {
        Some(f) => InferTy::Resolved(resolve_body_class_signature_type(ctx, owner, &f.type_ref)),
        None => match vlie_hir_queries::local_or_anon_members(ctx.db, owner)
            .as_ref()
            .and_then(|members| members.get(member_index as usize))
        {
            Some(vlie_item_tree::MemberItem::Property(p)) => {
                crate::property_cycles::body_class_property_type(ctx, owner, p)
                    .map_or_else(|| ctx.error_ty(), InferTy::Resolved)
            }
            _ => ctx.error_ty(),
        },
    }
}

/// The declared bounds `declared` of the captures of `args`, with the bound
/// of each `? extends` / `out` projection met (JLS 5.1.10 / K2). Which of the
/// two bounds is the narrower is decided with the other captures in place of
/// their placeholders, bounded by both.
pub fn meet_wildcard_bounds<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
    site: CaptureSite,
    declared: Vec<CaptureBounds<'db>>,
    mode: CaptureMode,
) -> Vec<CaptureBounds<'db>> {
    let written = |b: &CaptureBounds<'db>| match &args[usize::from(b.index)] {
        TypeArg::Covariant(t) => Some(match mode {
            CaptureMode::Java => t.with_nullability_stripped(ctx.db),
            CaptureMode::Kotlin => *t,
        }),
        _ => None,
    };
    if !declared.iter().any(|b| written(b).is_some()) {
        return declared;
    }
    let both = |bound: Type<'db>, declared: Type<'db>| {
        let nullability = match mode {
            CaptureMode::Java => Nullability::Unknown,
            CaptureMode::Kotlin
                if vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, bound)
                    && vlie_type_hierarchy::kotlin_nullability::holds_null(
                        ctx.db, ctx.view, declared,
                    ) =>
            {
                Nullability::Nullable
            }
            CaptureMode::Kotlin => Nullability::NotNull,
        };
        Type::new(
            ctx.db,
            TypeKind::Intersection(Box::new([bound, declared])),
            nullability,
        )
    };
    let unmet: Vec<CaptureBounds<'db>> = declared
        .iter()
        .map(|b| CaptureBounds {
            upper: written(b).map_or(b.upper, |bound| both(bound, b.upper)),
            ..*b
        })
        .collect();
    let capture_null = match mode {
        CaptureMode::Java => Nullability::Unknown,
        CaptureMode::Kotlin => Nullability::NotNull,
    };
    let captures: Vec<Type<'db>> = Type::capture_group(ctx.db, owner, site, &unmet, capture_null);
    declared
        .iter()
        .map(|b| {
            let Some(bound) = written(b) else {
                return *b;
            };
            let others = |i: u16| {
                let at = unmet.iter().position(|b| b.index == i)?;
                (i != b.index).then(|| captures[at])
            };
            let known = b.upper.replace_capture_placeholders(ctx.db, owner, &others);
            let upper = match narrower_bound(ctx, owner, bound, known, mode) {
                Some(Narrower::Written) => bound,
                Some(Narrower::Declared) => b.upper,
                None => both(bound, b.upper),
            };
            CaptureBounds { upper, ..*b }
        })
        .collect()
}

/// The greatest lower bound of a wildcard's bound and the declared bound of
/// the parameter of `owner` it stands for (JLS 5.1.10): the narrower of the
/// two when one is a subtype of the other, and their intersection otherwise.
pub fn meet_with_declared_bound<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    bound: Type<'db>,
    declared: Type<'db>,
    mode: CaptureMode,
) -> Type<'db> {
    match narrower_bound(ctx, owner, bound, declared, mode) {
        Some(Narrower::Written) => bound,
        Some(Narrower::Declared) => declared,
        None => {
            let nullability = match mode {
                CaptureMode::Kotlin
                    if vlie_type_hierarchy::kotlin_nullability::holds_null(
                        ctx.db, ctx.view, bound,
                    ) && vlie_type_hierarchy::kotlin_nullability::holds_null(
                        ctx.db, ctx.view, declared,
                    ) =>
                {
                    Nullability::Nullable
                }
                _ => Nullability::NotNull,
            };
            Type::new(
                ctx.db,
                TypeKind::Intersection(Box::new([bound, declared])),
                nullability,
            )
        }
    }
}

/// Whether code in the function under inference may not use a member of
/// `owner` declared with `visibility`, a constructor excepted, which
/// [`constructor_access_denied`] decides.
pub fn member_access_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    visibility: vlie_item_tree::Visibility,
) -> bool {
    access_denied(ctx, owner, visibility, false)
}

/// Whether `name` resolves to a **type** (source or classpath). A bare type name
/// in value position is a static-access receiver (`System.out`, `Math.max`) or a
/// misused type (`UnexpectedType`, J08006) — never `UnresolvedName`, so J06004
/// must not fire on it. `at` is where the name is written; see
/// [`local_class_type_id`].
pub fn name_resolves_as_type<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> bool {
    resolve_read_name_as_type_id(ctx, name, at).is_some()
}

/// The type of `receiver.field_name` where the name is a type nested in
/// `owner`: a static type reference (`Outer.Inner`), not a field. Its own
/// accessibility is checked (J04004).
pub fn nested_type_access<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    receiver_t: Type<'db>,
    owner: TypeId<'db>,
    field_name: &str,
) -> Option<InferTy<'db>> {
    if let Some(nested_tid) =
        vlie_name_resolution::resolve_nested_type_in(ctx.db, ctx.view, owner, field_name)
            .type_id()
            .or_else(|| {
                ctx.in_progress
                    .is_type_name(receiver_expr)
                    .then(|| qualified_nested_class(ctx, owner, field_name))
                    .flatten()
            })
    {
        report_inaccessible_enclosing_type(ctx, nested_tid, expr_id);
        // K06006: a nested class reached through an *instance* receiver
        // (`o.Nested`) rather than the enclosing class name (`Outer.Nested`). The
        // receiver is a static qualifier exactly when it is itself a type
        // reference (a bare classifier name, or a nested-type access such as the
        // inner `Outer.Inner` in `Outer.Inner.Nested`); every other receiver — a
        // local, parameter, `this`, property, or call result — is an instance
        // value. So the access is instance-based iff the receiver is not a
        // recorded static type reference.
        if matches!(
            ctx.fim().language,
            vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
        ) && !ctx.in_progress.is_type_name(receiver_expr)
        {
            let owner_ty =
                if vlie_inference_context::utils::has_unprintable_type(ctx.db, receiver_t) {
                    vlie_type_hierarchy::supertypes::erased_class_type(
                        ctx.db,
                        ctx.view,
                        owner,
                        Nullability::NotNull,
                    )
                } else {
                    receiver_t
                };
            if !vlie_inference_context::utils::has_unprintable_type(ctx.db, owner_ty) {
                let owner_label = ctx.type_printer().display_type(owner_ty);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KNestedClassViaInstance,
                        ctx.expr_diagnostic_range(expr_id),
                        [
                            SmolStr::new(field_name),
                            smol_str::format_smolstr!("{owner_label}.{field_name}"),
                        ],
                    ));
            }
        }
        // K04004: a Java access through an inaccessible nested type is J04004,
        // which the member it selects reports.
        if !vlie_inference_context::utils::is_java(ctx)
            && ctx.in_progress.is_type_name(receiver_expr)
        {
            let range = ctx.selected_name_range(expr_id);
            report_inaccessible_type(ctx, nested_tid, range);
            if kotlin_classifier_in_value_position(ctx, expr_id)
                && let Some(value) =
                    kotlin_classifier_value(ctx, expr_id, nested_tid, &SmolStr::new(field_name))
            {
                return Some(value);
            }
        }
        // This access is itself a static type reference (`Outer.Inner`), so record
        // it for an outer `.Nested` in a longer chain.
        return Some(class_name_type(ctx, expr_id, nested_tid));
    }
    None
}

/// `owner`'s type arguments as `self_ty`, or one of its supertypes, gives
/// them.
pub fn owner_args_seen_from<'db>(
    ctx: &InferenceContext<'db>,
    self_ty: Type<'db>,
    owner: TypeId<'db>,
) -> Option<Vec<Type<'db>>> {
    let TypeKind::Applied {
        base: self_tid,
        args,
        ..
    } = self_ty.kind(ctx.db)
    else {
        return None;
    };
    if *self_tid == owner {
        return Some(type_args_as_solved(ctx, owner, args));
    }
    vlie_type_hierarchy::supertypes::parameterized_supertypes(
        ctx.db,
        ctx.view,
        capture_receiver(ctx, self_ty),
    )
    .iter()
    .find_map(|super_ty| match super_ty.kind(ctx.db) {
        TypeKind::Applied { base, args, .. } if *base == owner => {
            Some(type_args_as_solved(ctx, owner, args))
        }
        _ => None,
    })
}

/// What a name read with no call finds at `scope`. In Kotlin no function is
/// among them, except a Java method that is itself read as a property.
pub fn path_candidates<'db>(
    ctx: &InferenceContext<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    path_candidates_for_use(ctx, scope, name, false)
}

/// A member of the instance under construction is unavailable in delegation
/// arguments, unless another lexical receiver can supply that member.
pub fn unavailable_initializing_member<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    use vlie_inference_receiver_lookup::receiver_scope::{
        class_with_members_of, implicit_receivers, initializing_receiver,
    };
    use vlie_inference_type_attribution::member_type_projection::is_instance_member;
    let ResolvedName::Member {
        owner,
        member_index,
    } = *candidate
    else {
        return false;
    };
    ctx.fim().language.is_kotlin()
        && initializing_receiver(ctx, expr).is_some()
        && is_instance_member(ctx, owner, member_index)
        && class_with_members_of(
            ctx,
            vlie_inference_context::utils::enclosing_class_type_with_identity_args(ctx),
            owner,
        )
        .is_some()
        && !implicit_receivers(ctx, expr)
            .into_iter()
            .any(|receiver| class_with_members_of(ctx, receiver, owner).is_some())
}

/// Resolve the declarations a path can use at its expression, including a
/// write target whose declared type is needed before typing an assignment.
/// Preserve an unavailable instance declaration only as a recovery binding.
pub fn path_candidates_at<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    let scope = path_scope(ctx, expr);
    let write = ctx.fim().language.is_kotlin() && ctx.is_assignment_target(expr);
    let candidates = path_candidates_for_use(ctx, scope, name, write);
    if candidates
        .first()
        .is_some_and(|candidate| unavailable_initializing_member(ctx, expr, candidate))
    {
        let available = matching_kotlin_path_candidates(ctx, scope, name, write, &|candidate| {
            !unavailable_initializing_member(ctx, expr, candidate)
        });
        if !available.is_empty() {
            return available;
        }
    }
    candidates
}

fn path_candidates_for_use<'db>(
    ctx: &InferenceContext<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    write: bool,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    if !vlie_inference_context::utils::is_java(ctx) {
        let candidates = vlie_name_resolution::resolve_kotlin_variable_in_body_for_use(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            name,
            write,
            &ctx.resolution_facts(),
        );
        // A lexical local wins over every member, but a member found by
        // variable-only lookup may have skipped a nearer Java accessor.
        if candidates
            .iter()
            .all(|candidate| kotlin_path_visible(ctx, candidate))
            && candidates
                .first()
                .is_some_and(|candidate| is_local_read(ctx, candidate))
        {
            return candidates;
        }
        return matching_kotlin_path_candidates(ctx, scope, name, write, &|_| true);
    }
    vlie_type_hierarchy::qualified_anonymous::resolve_name_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        name,
        Namespace::Value,
        &ctx.resolution_facts(),
    )
}

/// Select a Kotlin path's declaration with an additional receiver-scope
/// predicate, retaining the ordinary read/write and visibility rules.
/// A read-only property is still a declaration a write can name: the
/// assignment check reports whether it is mutable. The resolver applies
/// getter or setter API availability according to `write`.
fn matching_kotlin_path_candidates<'db>(
    ctx: &InferenceContext<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    write: bool,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    vlie_name_resolution::resolve_matching_kotlin_variable_in_body(
        ctx.db,
        &UseSite {
            imports: ctx.fim(),
            func: ctx.func,
            body: &ctx.bwsm,
            scope,
        },
        name,
        write,
        &ctx.resolution_facts(),
        &|candidate| {
            accepts(candidate)
                && is_read_candidate(ctx, candidate)
                && kotlin_path_visible(ctx, candidate)
        },
    )
}

/// The upward projection (JLS 4.10.5) of `ty`, a member's type read through a
/// receiver whose `owner` arguments `receiver_args` include wildcards, in its
/// type-argument positions. Capture makes each such type parameter of
/// `owner` a fresh variable, and a type argument that is the variable
/// projects to a wildcard: `? super L` for a `? super L` receiver argument,
/// else `? extends U` with `U` its upper bound, `?` for `Object`. A type
/// argument that mentions the variable deeper projects to `? extends` its own
/// projection, and a `? super` of the variable with no lower bound to `?`.
/// So `BoundedLocalCache<?, ?>.removalListener()` is a
/// `RemovalListener<?, ?>` and `Class<?>.getSuperclass()` a `Class<?>`,
/// where substituting each variable's bound gave `RemovalListener<Object,
/// Object>` and `Class<? super Object>`, types the member's value never has.
/// A variable outside every type argument is left for the substitution that
/// follows, which gives it its upper bound, its projection there.
///
/// It is Kotlin's approximation of a star-projected receiver. A Java
/// receiver is captured before its members are read (ADR-0610), so its
/// arguments are all its captures and this leaves its member's type alone;
/// Java reaches the projection only where a diamond's selection reads a
/// constructor with its class's type parameters as wildcards (ADR-0541).
pub fn project_wildcard_args<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    receiver_args: &[TypeArg<'db>],
) -> Type<'db> {
    if receiver_args
        .iter()
        .all(|a| matches!(a, TypeArg::Invariant(_)))
    {
        return ty;
    }
    let solved = type_args_as_solved(ctx, owner, receiver_args);
    let mut projector = WildcardProjector {
        db: ctx.db,
        owner,
        receiver_args,
        solved: &solved,
        mentions_memo: rustc_hash::FxHashMap::default(),
        project_memo: rustc_hash::FxHashMap::default(),
    };
    projector.project_type(ty, 0)
}

/// Whether the Kotlin body under inference can call `candidate`, a member
/// function, through a receiver of the class `site`.
pub fn reaches_candidate<'db>(
    ctx: &InferenceContext<'db>,
    site: TypeId<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
) -> bool {
    candidate.accessible
        && !matches!(
            candidate.name,
            ResolvedName::Member { owner, member_index }
                if kotlin_member_hidden(ctx, site, owner, member_index)
        )
}

/// The component types of the record a record pattern names (JLS 14.30.1),
/// in declaration order, with the record's type arguments substituted from
/// the pattern's own type or, for a raw pattern, from the matched value's
/// type through the record's corresponding supertype. A class-file record
/// answers from its `Record` attribute. `None` for
/// a generic record no type argument reaches, so its component patterns stay
/// untyped. `record` is the record type resolved in the pattern's scope.
pub fn record_component_types<'db>(
    ctx: &InferenceContext<'db>,
    record: Type<'db>,
    matched: &InferTy<'db>,
) -> Option<Vec<Type<'db>>> {
    let TypeKind::Applied { base, args, .. } = record.kind(ctx.db) else {
        return None;
    };
    let declared: Vec<Type<'db>> = match base.origin(ctx.db) {
        DeclOrigin::Source(file) => {
            let sf = ctx.db.lookup_file(file)?;
            let tree = ctx.declarations(sf);
            let class = vlie_declaration_index::class_item_for_fqn(tree, &base.fqn(ctx.db))?;
            if class.kind != vlie_item_tree::ClassKind::Record {
                return None;
            }
            let owner_fim = vlie_name_resolution::file_import_map(ctx.db, sf);
            class
                .record_components
                .iter()
                .map(|c| resolve_member_type_ref(ctx, *base, &owner_fim, &c.type_ref))
                .collect()
        }
        _ => ctx
            .type_decl(*base)
            .record_component_type_refs(ctx.db)?
            .iter()
            .map(|t| {
                vlie_inference_context::context::resolve_type_ref_with_owner(
                    ctx.db,
                    ctx.fim(),
                    t,
                    Some(*base),
                )
            })
            .collect(),
    };
    if vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base).is_empty() {
        return Some(declared);
    }
    let instantiated = if args.is_empty() {
        let InferTy::Resolved(matched) = matched else {
            return None;
        };
        let TypeKind::Applied {
            base: matched_base,
            args: matched_args,
            ..
        } = matched.kind(ctx.db)
        else {
            return None;
        };
        // An empty argument list on a non-generic supertype still permits
        // inferring the record's wildcard arguments from its declared bounds.
        // A genuinely raw generic matched type supplies no such arguments.
        if matched_args.is_empty()
            && !vlie_hir_queries::class_type_params(ctx.db, ctx.view, *matched_base).is_empty()
        {
            return None;
        }
        if matched_base == base {
            *matched
        } else {
            // A record's arguments can also be fixed by its parameterized
            // supertype, e.g. Wrapper<T> implements G<T> matched by G<Shape>.
            if !vlie_inference_context::utils::is_java(ctx)
                || vlie_type_relations::castability::pattern_subtype_applicable(
                    ctx.db, ctx.view, *matched, *base,
                ) != Some(true)
            {
                return None;
            }
            vlie_type_relations::castability::as_sub(ctx.db, ctx.view, *matched, *base)?
        }
    } else {
        record
    };
    let TypeKind::Applied {
        args: type_args, ..
    } = instantiated.kind(ctx.db)
    else {
        return None;
    };
    let solved = type_args_as_solved(ctx, *base, type_args);
    Some(
        declared
            .into_iter()
            .map(|t| substitute_class_type_params(ctx, *base, t, &solved))
            .collect(),
    )
}

/// Records `expr_id` as the enum entry `entry` of `base`, or as the one
/// object of `leaves`, and returns its type.
pub fn record_context_name<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    base: TypeId<'db>,
    entry: Option<u32>,
    leaves: &[TypeId<'db>],
) -> InferTy<'db> {
    let (class, resolved) = match (entry, leaves) {
        (Some(member_index), _) => (
            base,
            ResolvedName::Member {
                owner: base,
                member_index,
            },
        ),
        (None, [leaf, ..]) => {
            let range = ctx.expr_diagnostic_range(expr_id);
            report_inaccessible_type(ctx, *leaf, range);
            (*leaf, ResolvedName::Type(*leaf))
        }
        (None, []) => return ctx.error_ty(),
    };
    ctx.in_progress.path_resolutions.insert(expr_id, resolved);
    InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::Applied {
            base: class,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

/// Resolve-then-flag bridge for `infer_path`'s bare-name fallback, for the
/// `Namespace::Value` case — a bare name resolving to a *type* is handled
/// separately at the `resolve_name_as_type_id` call site above, since that
/// path does not go through `resolve_name_in_body`/`Namespace::Value` at all.
///
/// `resolve_name_in_body` already returned no `Namespace::Value` candidate for
/// `name` at `scope` (the caller's precondition) — but that also happens when a
/// declaration exists and was filtered out for visibility, which
/// `resolve_name_in_body` cannot distinguish from a true miss (an invisible
/// candidate at one step falls through to later steps exactly like nothing was
/// found there).
/// [`vlie_type_hierarchy::qualified_anonymous::resolve_name_in_body_any`]
/// runs the same tower without the visibility filter. A hit there over
/// an empty filtered result means access is denied: flag the specific
/// access violation and tell the caller to skip its own "unresolved"
/// diagnostic, so each condition produces exactly one diagnostic.
pub fn report_bare_name_inaccessible<'db>(
    ctx: &mut InferenceContext<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    expr_id: ExprId<'db>,
) -> bool {
    let unfiltered = if vlie_inference_context::utils::is_java(ctx) {
        vlie_type_hierarchy::qualified_anonymous::resolve_name_in_body_any(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            name,
            Namespace::Value,
            &ctx.resolution_facts(),
        )
    } else {
        vlie_name_resolution::resolve_kotlin_variable_in_body_any(
            ctx.db,
            ctx.fim(),
            ctx.func,
            &ctx.bwsm,
            scope,
            name,
            &ctx.resolution_facts(),
        )
    };
    let Some(candidate) = unfiltered.first() else {
        return false;
    };
    match *candidate {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => check_member_visible(ctx, owner, member_index, expr_id),
        ResolvedName::TopLevelFn { file, item_index } => {
            check_top_level_visible(ctx, file, item_index, expr_id);
        }
        // `Namespace::Value` never yields `Type`/`Package` — see the doc comment.
        _ => {}
    }
    true
}

/// J04006 / K04004 — a bare or imported type reference resolves, but the
/// type's own access modifier (not a member's) forbids use from here.
/// Distinct from `InaccessibleEnclosingType` (J04004), which is about
/// reaching a *member* through an inaccessible nested owner — this is the
/// type itself, referenced directly, resolved but not accessible.
///
/// Called from `infer_path`'s bare-name-as-type fallback (`resolve_name_as_type_id`):
/// that resolver goes through `resolve_type_ref_to_id`, which — unlike
/// `resolve_name_in_body` — never filters by visibility (declaration positions
/// need it unfiltered), so nothing upstream already knows whether `type_id` is
/// actually accessible here. See the resolve-then-flag contract in the
/// name resolution specification (`project/specs/SPC-0600-name-resolution.md`).
pub fn report_inaccessible_type<'db>(
    ctx: &mut InferenceContext<'db>,
    type_id: TypeId<'db>,
    range: rowan::TextRange,
) {
    let Some(visibility) = inaccessible_type_visibility(ctx, type_id) else {
        return;
    };
    let fqn = type_id.fqn(ctx.db);
    let visibility_word = visibility_word(visibility);
    let type_name = fqn
        .class_path
        .last()
        .map(|s| s.as_str())
        .unwrap_or_default();
    let kind = if matches!(ctx.fim().language, vlie_core::Language::Java) {
        vlie_diagnostics::DiagnosticKind::InaccessibleType
    } else {
        vlie_diagnostics::DiagnosticKind::KInaccessibleType
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            range,
            [SmolStr::new(type_name), SmolStr::new(visibility_word)],
        ));
}

/// Reports the type `type_ref` names, written at `site` in the expression
/// `expr_id`, when nothing declares it.
fn report_unresolved_type_name<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    site: Option<vlie_hir_queries::JavacSite>,
) {
    use vlie_item_tree::TypeRef;
    let TypeRef::Named {
        qualifier, name, ..
    } = type_ref.unannotated()
    else {
        return;
    };
    let name_str = name.as_str();
    if name_str.is_empty() {
        return;
    }
    // A bare in-scope type parameter (`new T[]`, `(T) x`) is not an unknown type.
    if qualifier.is_empty()
        && vlie_inference_context::utils::in_scope_type_param_names(ctx).contains(name_str)
    {
        return;
    }
    // Resolves in workspace source or on the classpath → not unresolved.
    if vlie_name_resolution::resolve_type_ref_to_id(ctx.db, ctx.fim(), type_ref).is_some() {
        return;
    }
    // A simple name that matches a type declared **anywhere in this file**
    // (including a nested type) is not unknown — it is merely not resolvable by
    // the current resolver, which does not yet bind nested-type segments. Firing
    // there (`new Inner()`, `this.new S()`) would be a false positive.
    if qualifier.is_empty() && file_declares_type_named(ctx, name_str) {
        return;
    }
    // A bare reference to one of the enclosing class's own nested types —
    // declared directly, or *inherited* from a superclass in another file
    // entirely (`new ConnectionSetupException(...)` inside `HikariPool`,
    // where that nested class is declared in `PoolBase`) — is likewise not
    // unknown; `resolve_type_ref_to_id` carries no enclosing-class context
    // to find it (see `resolve_name_as_type_id`'s matching fallback, this
    // check's counterpart for a bare name in *value* position).
    let at = ctx.expr_position(expr_id);
    if qualifier.is_empty() && resolve_name_as_type_id(ctx, name_str, at).is_some() {
        return;
    }
    // A named local class declared earlier in this same method (`class Foo
    // { ... } new Foo();`) — see `local_class_type_id`.
    if qualifier.is_empty() && local_class_type_id(ctx, name_str, at).is_some() {
        return;
    }
    // A *qualified* name whose qualifier is itself only reachable through the
    // enclosing-class chain (`(Builder.StateImpl) x` inside `JsonMapper`,
    // where `Builder` is a member type of the enclosing class) or through a
    // local class (`Outer.Sub.class`, `Outer` declared in the method). The
    // body scope inference types the expression in resolves both; asking the
    // same question here keeps the diagnostic from contradicting the type the
    // expression was actually given.
    // A simple name the body scope resolves, a type variable of a local or
    // anonymous class around the body or of a generic method one of them
    // declares among them (`(This) this` in a field of a local `class
    // B<This extends B<This>>`), is no unknown type either.
    if !matches!(
        resolve_type_ref_in_body_scope(ctx, type_ref, at).kind(ctx.db),
        TypeKind::Error
    ) {
        return;
    }
    let range = site.map_or_else(|| ctx.expr_diagnostic_range(expr_id), |s| s.range_in_body());
    // A simple name nothing in the body's scope names gets the code a
    // signature's would (JLS 7.5.2, ADR-0570).
    if qualifier.is_empty() {
        let names = [name_str];
        let segments = [range];
        let written = vlie_source_index::WrittenTypeName {
            names: &names,
            segments: &segments,
            dots: &[],
        };
        let diagnostic = vlie_source_index::unresolved_type_name(ctx.db, ctx.fim(), written, false);
        let located = diagnostic.map(|diagnostic| reported_at_site(diagnostic, site));
        ctx.in_progress.diagnostics.extend(located);
        return;
    }
    let full_name = qualifier
        .iter()
        .map(|n| n.as_str())
        .chain(std::iter::once(name_str))
        .collect::<Vec<_>>()
        .join(".");
    // ADR-0570: javac reads the name's class from a source path file that
    // doesn't declare it.
    let diagnostic = match vlie_source_index::source_path::file_without_class(
        ctx.db,
        ctx.fim().file,
        &full_name,
    ) {
        Some(source) => vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::SourceFileWithoutClass,
            range,
            [SmolStr::new(&full_name), source],
        ),
        None => vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef,
            range,
            [SmolStr::new(full_name)],
        ),
    };
    ctx.in_progress
        .diagnostics
        .push(reported_at_site(diagnostic, site));
}

/// `diagnostic`, which covers `site`, at javac's position there.
fn reported_at_site(
    diagnostic: vlie_diagnostics::Diagnostic,
    site: Option<vlie_hir_queries::JavacSite>,
) -> vlie_diagnostics::Diagnostic {
    match site {
        Some(site) if site.offset_in_body() != diagnostic.range.start() => {
            diagnostic.with_reported_at(site.offset_in_body())
        }
        _ => diagnostic,
    }
}

/// J06007: report the class a type reference written in an expression names
/// (in a cast, `instanceof`, class literal, creation or constructor
/// reference) when it resolves to no source **or classpath** type and is not
/// an in-scope type parameter. An array names its elements' class. Sound now
/// that the JDK is on the classpath — stdlib types resolve, so a name that
/// still resolves nowhere is genuinely unknown rather than an unloaded
/// standard-library type. Java-only. Emitted at the class type as written,
/// where javac reports it, and at the expression for the qualifier of a
/// `Q.this`, which has no site of its own.
pub fn report_unresolved_type_ref<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
) {
    if !matches!(ctx.fim().language, vlie_core::Language::Java) {
        return;
    }
    // Each component of a cast's intersection is a type of its own.
    let written = match type_ref.unannotated() {
        vlie_item_tree::TypeRef::Intersection(parts) => parts.as_ref(),
        _ => std::slice::from_ref(type_ref),
    };
    for (index, ty) in written.iter().enumerate() {
        let site = ctx.java_sites().named_classes(&expr_id).get(index);
        let site = site.copied().flatten();
        report_unresolved_type_name(ctx, expr_id, ty.innermost_element(), site);
    }
}

/// The right operand of a Kotlin equality that context-sensitive resolution
/// takes from the left operand's type: a bare name of an enum entry or
/// singleton there that ordinary resolution doesn't find. Records the
/// resolution and returns its type.
pub fn resolve_context_operand<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    expected: &InferTy<'db>,
) -> Option<InferTy<'db>> {
    let vlie_hir_queries::Expr::Path(path) = &ctx.bwsm.body.exprs[expr_id] else {
        return None;
    };
    let [name] = path.segments.as_ref() else {
        return None;
    };
    let base = context_classifier(ctx, expected)?;
    let entry = enum_constant_member(ctx, base, name.as_str());
    let leaves = sealed_object_leaves(ctx, base, name.as_str());
    if entry.is_none() && leaves.len() != 1 {
        return None;
    }
    let site = UseSite {
        imports: ctx.fim(),
        func: ctx.func,
        body: &ctx.bwsm,
        scope: path_scope(ctx, expr_id),
    };
    let ordinary = resolve_matching_value_in_body(
        ctx.db,
        &site,
        name.as_str(),
        &ctx.resolution_facts(),
        &|candidate| is_read_candidate(ctx, candidate),
    );
    if !ordinary.is_empty()
        || resolve_read_name_as_type_id(ctx, name, ctx.expr_position(expr_id)).is_some()
    {
        return None;
    }
    Some(record_context_name(ctx, expr_id, base, entry, &leaves))
}

/// Resolve a `new` expression's own type reference, preferring a named local
/// class of the enclosing method (see `local_class_type_id`) before falling
/// back to ordinary import-based resolution. `at` is where the creation
/// stands; see [`local_class_type_id`].
pub fn resolve_new_class_type<'db>(
    ctx: &mut InferenceContext<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    outer_ty: Option<Type<'db>>,
    at: Option<rowan::TextSize>,
) -> Type<'db> {
    // JLS §15.9.1: a *qualified* creation (`outer.new Inner()`) names a member
    // type of the outer expression's compile-time type — the only scope the
    // name is looked up in. Nothing else can find it: `Inner` is typically
    // declared in another file and never imported, so ordinary resolution
    // below reports it unresolved and types the whole creation as `Error`.
    if let Some(outer_ty) = outer_ty
        && let vlie_item_tree::TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } = type_ref.unannotated()
        && qualifier.is_empty()
        && let TypeKind::Applied { base, .. } = outer_ty.kind(ctx.db)
        && let Some(tid) = nested_type_in(ctx.db, ctx.view, *base, name.as_str())
    {
        return Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: type_args
                    .iter()
                    .map(|arg| resolve_type_arg_in_body_scope(ctx, arg, at, 0))
                    .collect(),
                outer: vlie_inference_context::context::enclosing_type_of(
                    ctx.db,
                    ctx.view,
                    tid,
                    Some(outer_ty),
                    None,
                ),
            },
            Nullability::NotNull,
        );
    }
    // A local class of the current method (JLS §14.3) shadows an enclosing
    // class's own nested type of the same name, so it takes priority; a bare
    // `new Counts()` for an enclosing class's own nested type (declared
    // directly, or *inherited* from a superclass) must fall back to the same
    // resolution `report_unresolved_type_ref` already trusts to suppress this
    // exact shape's own diagnostic (see `resolve_name_as_type_id`) — without
    // it, the type stayed `Type::Error` underneath that suppression, and the
    // constructed value's own type — not just a following member call on it
    // — was simply wrong. Restricted to bare (no type-argument) references:
    // `resolve_name_as_type_id` has no notion of the caller's own explicit
    // type arguments, so taking it for `new Container<String>()` would
    // silently discard them and report the raw type instead.
    //
    // Note this fallback is not restricted to genuinely "special" cases —
    // `resolve_name_as_type_id` tries ordinary import-based resolution
    // first, so it fires for any bare simple name, including an ordinary
    // top-level imported class (`new TreeSet<>(...)`). That is fine as long
    // as its result feeds into the *same* diamond-constructor solving step
    // in `resolve_new_expr_type` as the ordinary `resolve_type_ref_impl`
    // path.
    if let vlie_item_tree::TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = type_ref.unannotated()
        && qualifier.is_empty()
        && type_args.is_empty()
        && let Some(tid) = local_class_type_id(ctx, name.as_str(), at)
            .or_else(|| resolve_name_as_type_id(ctx, name.as_str(), at))
    {
        bare_class_type_in_body(ctx, tid, Nullability::NotNull)
    } else {
        resolve_type_ref_in_body_scope(ctx, type_ref, at)
    }
}

/// [`resolve_qualifier_as_type_id`] for a name that is read. Where a Kotlin
/// name denotes several classifiers of one scope, it reads the only one that
/// has a value.
pub fn resolve_read_name_as_type_id<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    resolve_qualifier_as_type_id(ctx, name, at).or_else(|| {
        denotes_several_classifiers(ctx, name, at)
            .then(|| {
                vlie_declarations_kotlin::value_of_ambiguous_classifier(
                    ctx.db,
                    ctx.fim().file,
                    name,
                )
            })
            .flatten()
    })
}

/// The type an `is` check or `is` condition names. A bare name that ordinary
/// resolution doesn't find is a classifier nested in the expected type
/// (context-sensitive resolution). Reports a name that neither finds when
/// `report` names the expression to report it at.
pub fn resolve_tested_type<'db>(
    ctx: &mut InferenceContext<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    at: Option<rowan::TextSize>,
    expected: &InferTy<'db>,
    report: Option<ExprId<'db>>,
) -> Type<'db> {
    let written = resolve_type_ref_in_body_scope(ctx, type_ref, at);
    if written.has_error(ctx.db)
        && !vlie_inference_context::utils::is_java(ctx)
        && let vlie_item_tree::TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } = type_ref.unannotated()
        && qualifier.is_empty()
        && type_args.is_empty()
        && let Some(base) = context_classifier(ctx, expected)
        && let Some(nested) =
            vlie_type_hierarchy::supertypes::nested_type_in(ctx.db, ctx.view, base, name.as_str())
    {
        return Type::new(
            ctx.db,
            TypeKind::Applied {
                base: nested,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
    }
    if let Some(expr) = report {
        report_unresolved_type_ref(ctx, expr, type_ref);
    }
    written
}

/// A type argument written in the body, resolved through the scope
/// [`resolve_type_ref_in_body_scope`] reads at `at`, its wildcard kept.
pub fn resolve_type_arg_in_body_scope<'db>(
    ctx: &InferenceContext<'db>,
    arg: &vlie_item_tree::TypeRef,
    at: Option<rowan::TextSize>,
    depth: usize,
) -> TypeArg<'db> {
    use vlie_item_tree::{TypeRef, WildcardBound};
    match arg.unannotated() {
        TypeRef::Wildcard { bound: None } => TypeArg::Star,
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, t)),
        } => TypeArg::Covariant(resolve_type_ref_in_body_scope_depth(ctx, t, at, depth)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, t)),
        } => TypeArg::Contravariant(resolve_type_ref_in_body_scope_depth(ctx, t, at, depth)),
        other => TypeArg::Invariant(resolve_type_ref_in_body_scope_depth(ctx, other, at, depth)),
    }
}

/// Resolve a `TypeRef` *written in the body* — a local variable's declared
/// type (`Stmt::Let`), a call's explicit type argument
/// (`Collections.<Marker>emptyList()`), a cast's target, a class literal's
/// type or an `instanceof` test — through the scope the author wrote it
/// in: a named local class of the enclosing method, one of the enclosing
/// class's own nested types (declared directly, or *inherited* from a
/// superclass — see `resolve_name_as_type_id`), the enclosing method's own type
/// parameters, the enclosing class's, and only then the file's imports.
///
/// Without this, `final Counts c = new Counts();` where `Counts` is a nested
/// type of the enclosing class resolved `c` to `Type::Error`, even though no
/// diagnostic fired for the type reference itself — every member access on `c`
/// then read as unresolved.
///
/// `at` is where the body writes the type, the start of the expression,
/// statement or pattern holding it: a local class names a type only from
/// its declaration to the end of its block (JLS 6.3); see
/// [`local_class_type_id`].
pub fn resolve_type_ref_in_body_scope<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    at: Option<rowan::TextSize>,
) -> Type<'db> {
    resolve_type_ref_in_body_scope_depth(ctx, type_ref, at, 0)
}

/// Resolve type ref in body scope depth.
pub fn resolve_type_ref_in_body_scope_depth<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    at: Option<rowan::TextSize>,
    depth: usize,
) -> Type<'db> {
    if depth >= MAX_DEPTH {
        return Type::new_error(ctx.db);
    }
    // Generic methods, constructors, or properties of anonymous or local
    // classes—and every enclosing inner declaration around a nested class—
    // declare type parameters that shadow outer ones of the same name (JLS
    // 6.4.1). Collect all enclosing inner frames (innermost-first) so a type
    // reference like `Pair<T, U>` sees both outer and inner type parameters.
    let mut inner_frames: Vec<(Box<[vlie_item_tree::TypeParam]>, TypeId<'db>)> = Vec::new();
    for body_func in std::iter::successors(Some(ctx.func), |f| {
        f.inner_step(ctx.db).map(|_| f.parent(ctx.db))
    })
    .take_while(|f| f.inner_step(ctx.db).is_some())
    {
        if let Some(frame) =
            vlie_type_hierarchy::declared_bounds::function_type_params(ctx.db, body_func)
        {
            inner_frames.push(frame);
        }
    }
    if !inner_frames.is_empty()
        && type_ref_mentions_name(type_ref, &|name| {
            inner_frames
                .iter()
                .any(|(params, _)| params.iter().any(|tp| tp.name.as_str() == name))
        })
    {
        return resolve_with_inner_frames(ctx, type_ref, at, &inner_frames);
    }
    let type_ref = type_ref.unannotated();
    if let Some(aliased) = member_alias_in_body(ctx, type_ref, at) {
        return resolve_type_ref_in_body_scope_depth(ctx, &aliased, at, depth + 1);
    }
    if let vlie_item_tree::TypeRef::Named {
        qualifier,
        name,
        type_args,
        nullable,
        ..
    } = type_ref
        && qualifier.is_empty()
        && type_args.is_empty()
    {
        // A local class is declared in a block inside the method, so it
        // shadows the method's type parameters; they in turn shadow every
        // class the enclosing classes, the imports and the package name
        // (JLS 6.4.1), so `<Item> Item first()` reads `Item` as its type
        // variable beside a class `Item`.
        if let Some(tid) = local_class_type_id(ctx, name.as_str(), at) {
            return bare_class_type_in_body(ctx, tid, *nullable);
        }
        let method_type_param = resolve_via_method_type_param_scope(ctx, type_ref);
        if let TypeKind::TypeParam { owner, .. } = method_type_param.kind(ctx.db)
            && Some(*owner) != enclosing_owner_type_id(ctx)
        {
            return method_type_param;
        }
        // A file-scope Kotlin typealias can stand for a parameterized class
        // or function type. Its complete expansion belongs to type-ref
        // resolution below; a classifier ID alone loses the type arguments.
        match body_scope_type_name(ctx, name.as_str(), at) {
            Some(vlie_inference_context::context::BodyTypeName::Class(tid)) => {
                if vlie_type_hierarchy::type_resolve::written_class_inaccessible(
                    ctx.db, ctx.file, tid,
                ) {
                    return Type::new_error(ctx.db);
                }
                return bare_class_type_in_body(ctx, tid, *nullable);
            }
            Some(vlie_inference_context::context::BodyTypeName::TypeVariable { owner, index }) => {
                return Type::new(ctx.db, TypeKind::TypeParam { owner, index }, *nullable);
            }
            Some(vlie_inference_context::context::BodyTypeName::Unresolved) => {
                return Type::new_error(ctx.db);
            }
            None => {}
        }
    }
    // A qualified name's head is a simple type name, read in the body's
    // scope (JLS 6.5.5.2): a local class (`Outer.Sub` with `Outer` declared
    // in the method), or a member type a class around the body declares or
    // inherits, an anonymous class's from its supertype among them
    // (byte-buddy's `new Cancelable.ForFuture(...)` in an anonymous
    // `ResubmissionScheduler`, which inherits `Cancelable`).
    if let vlie_item_tree::TypeRef::Named {
        qualifier,
        name,
        type_args,
        nullable,
        ..
    } = type_ref
        && let [first, rest @ ..] = &qualifier[..]
        && let Some(head) = local_class_type_id(ctx, first.as_str(), at)
            .or_else(|| resolve_qualifier_as_type_id(ctx, first.as_str(), at))
        && let Some(tid) = rest
            .iter()
            .map(|s| s.as_str())
            .chain(std::iter::once(name.as_str()))
            .try_fold(head, |owner, segment| {
                nested_type_in(ctx.db, ctx.view, owner, segment)
            })
    {
        if vlie_type_hierarchy::type_resolve::written_class_inaccessible(ctx.db, ctx.file, tid) {
            return Type::new_error(ctx.db);
        }
        // The qualifier gives an inner member class its enclosing type, as a
        // local class that inherits it from a generic superclass does.
        let outer = vlie_inference_context::context::enclosing_type_of_ref(
            ctx.db,
            ctx.view,
            tid,
            type_ref,
            innermost_class(ctx),
            &|qualifier| resolve_type_ref_in_body_scope_depth(ctx, qualifier, at, depth + 1),
        );
        let args = type_args
            .iter()
            .map(|arg| resolve_type_arg_in_body_scope(ctx, arg, at, depth + 1))
            .collect();
        return Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args,
                outer,
            },
            *nullable,
        );
    }
    // Compound types inside a body class use the same lexical class as
    // simple names, including member types inherited by that body class.
    if ctx.func.inner_class(ctx.db).is_some() {
        let resolved = resolve_with_inner_frames(ctx, type_ref, at, &inner_frames);
        if !matches!(resolved.kind(ctx.db), TypeKind::Error) {
            return resolved;
        }
    }
    // A local class named inside type arguments is in scope as much as a bare
    // one (JLS 6.3).
    let resolved = if mentions_local_class(ctx, type_ref, at) {
        resolve_in_method_scope(ctx, type_ref, true, at)
    } else {
        // Try method-level type parameters first, then fall back to class-level.
        resolve_via_method_type_param_scope(ctx, type_ref)
    };
    if !matches!(resolved.kind(ctx.db), TypeKind::Error) {
        return resolved;
    }
    vlie_inference_context::context::resolve_type_ref_with_owner(
        ctx.db,
        ctx.fim(),
        type_ref,
        enclosing_owner_type_id(ctx),
    )
}

/// Resolve `type_ref` with all enclosing inner-method type-parameter frames
/// (`inner_frames`, innermost-first), local classes in scope at `at`, the
/// enclosing local/anonymous class scopes, and the outermost declaring
/// function or class scope.
pub fn resolve_with_inner_frames<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    at: Option<rowan::TextSize>,
    inner_frames: &[(Box<[vlie_item_tree::TypeParam]>, TypeId<'db>)],
) -> Type<'db> {
    let enclosing = innermost_class(ctx).map(|class| (&[][..], class));
    let scoped = |name: &str| {
        if let Some(tid) = local_class_type_id(ctx, name, at) {
            return Some(vlie_inference_context::context::BodyTypeName::Class(tid));
        }
        for (params, frame_owner) in inner_frames {
            if let Some(index) = params.iter().position(|tp| tp.name.as_str() == name)
                && let Ok(index) = u16::try_from(index)
            {
                return Some(
                    vlie_inference_context::context::BodyTypeName::TypeVariable {
                        owner: *frame_owner,
                        index,
                    },
                );
            }
        }
        inner_signature_type_name(ctx, name)
    };
    vlie_inference_context::context::resolve_type_ref_with_optional_type_params_scoped(
        ctx.db,
        ctx.fim(),
        type_ref,
        None,
        enclosing,
        Some(&scoped),
    )
}

/// `ty`, a member type `owner` declares, as a receiver whose `owner` type
/// arguments are `receiver_args` sees it: captured and projected upward, so
/// a wildcard argument takes its bound and a `? super` of it widens to `?`
/// (see [`project_wildcard_args`]).
pub fn substitute_receiver_args<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    receiver_args: &[TypeArg<'db>],
) -> Type<'db> {
    let ty = project_wildcard_args(ctx, owner, ty, receiver_args);
    substitute_class_type_params(
        ctx,
        owner,
        ty,
        &type_args_as_solved(ctx, owner, receiver_args),
    )
}

/// Convert a class's actual type arguments (`Applied { args, .. }`) into the
/// `solved` slice `substitute_class_type_params` expects, capture-converting a
/// wildcard (`Star`) argument to the corresponding type parameter's own
/// declared bound (JLS §5.1.10 or Kotlin star projection). Kotlin
/// declarations read in Kotlin preserve nullable upper bounds, including
/// the implicit `Any?` bound.
///
/// A `?` used to become plain `Object`, which erases the one thing a bounded
/// parameter guarantees. Self-typed builders are where that hurts:
/// `MapperBuilder<M extends ObjectMapper, B extends MapperBuilder<M, B>>`
/// reached through a `MapperBuilder<?, ?>` returned `Object` from every
/// `B`-returning step, so the whole chain
/// (`newMapperBuilder().disable(f).build()`) lost its receiver type and each
/// following call reported J06005.
pub fn type_args_as_solved<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
) -> Vec<Type<'db>> {
    let mode = if vlie_inference_context::utils::is_java(ctx)
        || vlie_inference_context::utils::owner_is_java(ctx, owner)
    {
        CaptureMode::Java
    } else {
        CaptureMode::Kotlin
    };
    let mut solved: Vec<Type<'db>> = args
        .iter()
        .enumerate()
        .map(|(i, a)| match a {
            TypeArg::Invariant(t) | TypeArg::Contravariant(t) => *t,
            // `? extends B` captures to a variable bounded by B met with the
            // parameter's declared bound (JLS 5.1.10): `G<? extends Runnable>`
            // of `G<T extends Number>` reaches `Number & Runnable`.
            TypeArg::Covariant(t) => match u16::try_from(i) {
                Ok(idx) => meet_with_declared_bound(
                    ctx,
                    owner,
                    *t,
                    star_capture_bound_in_mode(ctx, owner, idx, args, mode),
                    mode,
                ),
                Err(_) => *t,
            },
            TypeArg::Star => u16::try_from(i)
                .map(|idx| star_capture_bound_in_mode(ctx, owner, idx, args, mode))
                .unwrap_or_else(|_| object_type(ctx.db, ctx.view)),
        })
        .collect();
    // Second pass for mutually dependent star-projected parameters
    // (`class Impl<S extends Base<P>, P extends Props>` on `Impl<*, *>`):
    // substitute sibling captured bounds while keeping slot `i` itself as `*`
    // so self-referential bounds stay finite (`Self<*>`).
    if args.iter().filter(|a| matches!(a, TypeArg::Star)).count() > 1 {
        let mut sibling_args: Vec<TypeArg<'db>> = args
            .iter()
            .zip(&solved)
            .map(|(a, &ty)| match a {
                TypeArg::Star => TypeArg::Invariant(ty),
                other => other.clone(),
            })
            .collect();
        for (i, a) in args.iter().enumerate() {
            if matches!(a, TypeArg::Star)
                && let Ok(idx) = u16::try_from(i)
            {
                let saved = std::mem::replace(&mut sibling_args[i], TypeArg::Star);
                solved[i] = star_capture_bound_in_mode(ctx, owner, idx, &sibling_args, mode);
                sibling_args[i] = saved;
            }
        }
    }
    solved
}
