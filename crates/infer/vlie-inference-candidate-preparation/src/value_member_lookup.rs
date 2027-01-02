// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds value and field members through receiver types and applies their visibility rules.

use smol_str::SmolStr;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, ScopeIdx};
use vlie_name_resolution::{Namespace, ResolvedName};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// Bound recursive type traversals and body alias expansions against
/// pathologically nested or cyclic types.
use vlie_declaration_types::FieldScope;
use vlie_inference_member_attribution::member_access_and_type_resolution::capture_receiver;
use vlie_inference_member_attribution::member_access_and_type_resolution::field_type_through_receiver;
use vlie_inference_member_attribution::member_access_and_type_resolution::inherited_field_accessible;
use vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_hidden;
use vlie_inference_member_attribution::member_access_and_type_resolution::path_candidates_for_use;
use vlie_inference_member_attribution::member_access_and_type_resolution::project_wildcard_args;
use vlie_inference_member_attribution::member_access_and_type_resolution::substitute_receiver_args;
use vlie_inference_member_attribution::member_access_and_type_resolution::type_args_as_solved;
use vlie_inference_overload_applicability::member_type_lookup::member_type_from_index;
use vlie_inference_type_attribution::member_type_projection::InheritedField;
use vlie_inference_type_attribution::member_type_projection::SelectedField;
use vlie_inference_type_attribution::member_type_projection::body_value_member;
use vlie_inference_type_attribution::member_type_projection::declared_value_member;
use vlie_inference_type_attribution::member_type_projection::declares_value_named;
use vlie_inference_type_attribution::member_type_projection::kotlin_property_mutability;
use vlie_inference_type_attribution::member_type_projection::path_scope;
use vlie_inference_type_attribution::member_type_projection::receiver_args_for;
use vlie_inference_type_attribution::member_type_projection::resolve_body_class_signature_type;
use vlie_inference_type_attribution::member_type_projection::substitute_class_type_params;
use vlie_inference_type_lookup::body_scope_type_lookup::is_kotlin_property;
use vlie_inference_type_lookup::body_scope_type_lookup::resolve_member_type_ref;
use vlie_inference_type_lookup::body_scope_type_lookup::value_candidate;

/// The best field named `field_name` over `class`'s direct supertypes: the
/// first accessible hit, else the first inaccessible one.
pub fn java_field_in_supertypes<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    field_name: &str,
    access_pkg: &SmolStr,
    visited: &mut rustc_hash::FxHashSet<TypeId<'db>>,
) -> Option<InheritedField<'db>> {
    let mut best: Option<InheritedField<'db>> = None;
    let mut stack = vlie_type_hierarchy::supertypes::direct_supertypes(ctx.db, ctx.view, class);
    stack.reverse();
    while let Some(super_tid) = stack.pop() {
        if !visited.insert(super_tid) {
            continue;
        }
        if let Some((_, member_idx)) =
            lookup_field_in_type(ctx, super_tid, field_name, FieldScope::Any)
        {
            let hit = InheritedField {
                owner: super_tid,
                accessible: inherited_field_accessible(ctx, super_tid, member_idx, access_pkg),
            };
            if hit.accessible {
                return Some(hit);
            }
            if best.is_none() {
                best = Some(hit);
            }
        } else {
            let direct =
                vlie_type_hierarchy::supertypes::direct_supertypes(ctx.db, ctx.view, super_tid);
            stack.extend(direct.into_iter().rev());
        }
    }
    best
}

/// The supertype of `class` whose field `field_name` a Java access through a
/// `class` receiver selects, when `class` declares none itself.
///
/// The lookup follows JLS 8.3 as javac reads it: each direct supertype,
/// superclass first, is searched for the name, and a search stops at the
/// first supertype that declares it, so a field hidden by a nearer one is
/// never reached, even when the nearer one is inaccessible. An inaccessible
/// hit, a `private` field or a package-private one of another package
/// (JLS 8.2) or one access control denies, yields only to an accessible hit
/// found through another direct supertype, such as an interface constant.
/// It is still the selection when nothing beats it, so the access reports
/// J04001 rather than an unresolved name.
pub fn java_inherited_field_owner<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    field_name: &str,
) -> Option<TypeId<'db>> {
    let access_pkg = class.fqn(ctx.db).package;
    let mut visited = rustc_hash::FxHashSet::default();
    visited.insert(class);
    java_field_in_supertypes(ctx, class, field_name, &access_pkg, &mut visited).map(|hit| hit.owner)
}

/// Property stability of a binding presented as a local by lowering.
/// The class initialization body binds constructor properties alongside
/// ordinary parameters. In a class member initializer or `init` block a
/// mutable property is read, while the constructor header sees a parameter.
pub fn local_property_instability<'db>(
    ctx: &InferenceContext<'db>,
    owner: FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
    expr: ExprId<'db>,
) -> Option<vlie_diagnostics::DiagnosticKind> {
    if crate::place_receivers::delegated_local(ctx, owner, binding) {
        return Some(vlie_diagnostics::DiagnosticKind::KDelegatedPropertySmartcastImpossible);
    }
    let body = &ctx.bwsm.body;
    if owner != ctx.func
        || !body.constructor_properties.contains(&binding)
        || !body.bindings[binding].is_mutable
    {
        return None;
    }
    let Expr::Block { stmts, .. } = &body.exprs[body.body_expr?] else {
        return None;
    };
    let member_start = stmts.iter().find_map(|&stmt| {
        let ptr = ctx.bwsm.source_map.stmt_source(stmt)?.as_ref()?;
        matches!(
            ptr.kind(),
            vlie_syntax_kind::SyntaxKind::KT_INIT_BLOCK
                | vlie_syntax_kind::SyntaxKind::KT_PROPERTY_DECL
        )
        .then(|| ptr.range_in_body().start())
    })?;
    (ctx.expr_diagnostic_range(expr).start() >= member_start)
        .then_some(vlie_diagnostics::DiagnosticKind::KMutablePropertySmartcastImpossible)
}

/// Look up a field/property by name directly in a `TypeId`'s class tree
/// (one level only — does not walk supertypes).
///
/// Returns the resolved field type if found among the class's direct
/// members. Kotlin extension properties require a separate extension
/// receiver and are selected through the extension-property scope tower.
pub fn lookup_field_in_type<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    field_name: &str,
    scope: FieldScope,
) -> Option<(Type<'db>, u32)> {
    use vlie_declaration_index::class_item_for_fqn;
    use vlie_item_tree::MemberItem;

    let file_id = match tid.origin(ctx.db) {
        DeclOrigin::Source(f) => f,
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            // `type_decl` has no members for a local or an anonymous class,
            // so its field is read from its declaration, at the member index
            // name resolution reports it by. Its type is resolved in the
            // class's own naming scope, not just the file's imports: it may
            // name a member type of that same class (`class Outer { Inner f;
            // class Inner {} }`) or a type variable of the method that
            // declares it.
            let members = vlie_hir_queries::local_or_anon_members(ctx.db, tid)?;
            let (index, member) = body_value_member(&members, field_name, scope)?;
            let ty = match member {
                MemberItem::Field(f) => resolve_body_class_signature_type(ctx, tid, &f.type_ref),
                MemberItem::Property(p) => {
                    vlie_inference_member_attribution::property_cycles::body_class_property_type(
                        ctx, tid, p,
                    )
                    .unwrap_or_else(|| Type::new_error(ctx.db))
                }
                _ => return None,
            };
            return Some((ty, index));
        }
        _ => {
            // A method is no field: a Kotlin read `al.isEmpty` of a classpath
            // `isEmpty()` is a getter read, which `java_property_lookup::find`
            // decides by kotlinc's rules (REQ-9917).
            let decl = ctx.type_decl(tid);
            return declared_value_member(ctx, &decl, field_name, scope).and_then(|m| {
                // A class file's field typed by one of its class's type
                // variables (AssertJ's `protected final ACTUAL actual`)
                // names that variable, which the receiver's arguments
                // then substitute, as a source field's does.
                //
                // A Kotlin read of a property takes the type its
                // `@Metadata` declares, as `member_type_from_index`
                // does. A `@Metadata`-only property has no JVM field or
                // getter to give a type reference; its type is then
                // unknown (`Error`), not "no member". A Java read finds
                // no such property at all: javac sees only the class
                // file's own fields.
                let kotlin = ctx.view.source_view() == vlie_declaration_index::SourceView::Declared;
                let type_ref = kotlin
                    .then(|| decl.kotlin_return_type(m.member_index))
                    .flatten()
                    .or_else(|| decl.member_type_ref(ctx.db, m.member_index));
                let ty = match type_ref {
                    Some(type_ref) => {
                        let resolved = vlie_inference_context::context::resolve_type_ref_with_owner(
                            ctx.db,
                            ctx.fim(),
                            &type_ref,
                            Some(tid),
                        );
                        let canonical = vlie_inference_context::context::canonicalize_type_in_view(
                            ctx.db, ctx.view, resolved,
                        );
                        vlie_type_nullability_java::enhance_java_field_type(
                            ctx.nullability_scope(),
                            tid,
                            m.member_index,
                            canonical,
                        )
                    }
                    None if kotlin => Type::new_error(ctx.db),
                    None => return None,
                };
                Some((ty, m.member_index))
            });
        }
    };
    let sf = ctx.db.lookup_file(file_id)?;
    let tree = ctx.declarations(sf);
    let owner_fqn = tid.fqn(ctx.db);
    // A field's own declared type must resolve against *its* file's imports,
    // not the accessing site's (see `member_type_from_index`, hit by the same
    // bug for call-target member types).
    let owner_fim = vlie_name_resolution::file_import_map(ctx.db, sf);
    let cls = class_item_for_fqn(tree, &owner_fqn)?;

    for (idx, member) in cls.members.iter().enumerate() {
        let (name, ty) = match member {
            MemberItem::Field(f) if scope.allows_field(f.modifiers) => (&f.name, Some(&f.type_ref)),
            MemberItem::Property(p)
                if p.receiver_type.is_none()
                    && scope.allows_property(cls.kind.into(), p.modifiers) =>
            {
                (
                    &p.name,
                    vlie_inference_member_attribution::property_cycles::read_type_ref(
                        ctx,
                        Some(tid),
                        file_id,
                        p,
                    ),
                )
            }
            MemberItem::EnumConstant(ec) if scope != FieldScope::InstanceOnly => {
                if ec.name.as_str() == field_name
                    && vlie_name_resolution::is_kotlin_member_available(
                        ctx.db,
                        tid,
                        idx as u32,
                        ctx.file,
                        vlie_declaration_index::KotlinApiUseSite::Read,
                    )
                {
                    let enum_ty = Type::new(
                        ctx.db,
                        TypeKind::Applied {
                            base: tid,
                            args: Box::new([]),
                            outer: None,
                        },
                        Nullability::NotNull,
                    );
                    return Some((enum_ty, idx as u32));
                }
                continue;
            }
            _ => continue,
        };
        if name.as_str() == field_name {
            let resolved_ty = match ty {
                Some(tr) => {
                    let resolved =
                        vlie_inference_receiver_lookup::property_declarations::omitted_member_type(
                            ctx, tid, idx as u32, tr,
                        )
                        .unwrap_or_else(|| resolve_member_type_ref(ctx, tid, &owner_fim, tr));
                    if matches!(member, MemberItem::Field(_)) {
                        vlie_type_nullability_java::enhance_java_field_type(
                            ctx.nullability_scope(),
                            tid,
                            idx as u32,
                            resolved,
                        )
                    } else {
                        resolved
                    }
                }
                // A property no body gives a type is still a member, whose
                // type is a missing fact.
                None => vlie_declaration_index::locate_class_path(tree, &owner_fqn.class_path)
                    .zip(match member {
                        MemberItem::Property(p) => Some(p),
                        _ => None,
                    })
                    .and_then(|(loc, p)| {
                        vlie_inference_type_lookup::property_type_inference::inferred_property_type(
                            ctx, sf, &loc, idx as u32, p,
                        )
                    })
                    .unwrap_or_else(|| Type::new_error(ctx.db)),
            };
            return Some((resolved_ty, idx as u32));
        }
    }
    if !vlie_inference_context::utils::is_java(ctx)
        && field_name == "entries"
        && scope != FieldScope::InstanceOnly
        && ctx
            .type_decl(tid)
            .member(ctx.db, vlie_declaration_types::SYNTHETIC_ENUM_ENTRIES_INDEX)
            .is_some()
        && let InferTy::Resolved(ty) = member_type_from_index(
            ctx,
            tid,
            vlie_declaration_types::SYNTHETIC_ENUM_ENTRIES_INDEX,
        )
    {
        return Some((ty, vlie_declaration_types::SYNTHETIC_ENUM_ENTRIES_INDEX));
    }
    // Found the class but not the field at this level.
    None
}

/// [`member_type_from_index`], substituting `owner`'s own class type
/// parameters using `receiver_ty`'s actual applied arguments when `owner` is
/// an ancestor of `receiver_ty` rather than `receiver_ty` itself.
///
/// `member_type_from_index` alone always returns the member's type with
/// `owner`'s bare type parameters as unbound `TypeParam` placeholders — fine
/// when calling/accessing a member declared directly on the receiver's own
/// class, but wrong for an *inherited* generic member: `class Base<G> { G
/// getGen() {...} }` called through `this` inside `class Mid extends
/// Base<Holder<String>>` needs `G` resolved to `Holder<String>` via `Mid`'s
/// own `extends` clause, not left as `Base`'s bare `G`. Without this, every
/// call chained off an inherited generic accessor (`getSubjectGenerator().
/// create(...)`, guava-testlib's own shape) reports the chained member as
/// unresolved.
pub fn member_type_from_index_via_receiver<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    receiver_ty: Type<'db>,
) -> InferTy<'db> {
    let raw = member_type_from_index(ctx, owner, member_index);
    let InferTy::Resolved(raw_ty) = raw else {
        return raw;
    };
    // A member typed by an enclosing class's parameter takes its argument
    // from the receiver's enclosing type (`Outer<String>.Inner`'s `T`).
    let raw_ty = match receiver_ty.kind(ctx.db) {
        TypeKind::Applied { outer, .. } => {
            vlie_inference_context::context::substitute_enclosing(ctx.db, *outer, raw_ty)
        }
        _ => raw_ty,
    };
    // Projected against the receiver's arguments as written: the capture below
    // replaces a `?` before the supertype walk, and a bare placeholder kept
    // for later substitution never sees the wildcard again.
    let raw_ty = match receiver_args_for(ctx, owner, receiver_ty) {
        Some(args) => project_wildcard_args(ctx, owner, raw_ty, &args),
        None => raw_ty,
    };
    if let TypeKind::Applied { base, args, .. } = receiver_ty.kind(ctx.db)
        && *base == owner
    {
        // A member declared directly on the receiver's own class keeps its
        // bare `TypeParam` placeholders, which later substitution resolves
        // against the receiver — except when the receiver's argument is a
        // wildcard, where that fallback yields `Object` and throws the
        // parameter's declared bound away. Capture-convert here so a
        // `Builder<?, ?>`-typed receiver's `B`-returning method still answers
        // with a `Builder`, keeping a self-typed builder chain resolvable.
        if args.iter().any(|a| matches!(a, TypeArg::Star)) {
            return InferTy::Resolved(substitute_receiver_args(ctx, owner, raw_ty, args));
        }
        return InferTy::Resolved(raw_ty);
    }
    // Capture at the receiver, before walking to the declaring supertype — see
    // `capture_receiver`.
    let supers = vlie_type_hierarchy::supertypes::parameterized_supertypes(
        ctx.db,
        ctx.view,
        capture_receiver(ctx, receiver_ty),
    );
    let Some((solved_args, super_outer)) = supers.iter().find_map(|s| match s.kind(ctx.db) {
        TypeKind::Applied { base, args, outer } if *base == owner => Some((args, *outer)),
        _ => None,
    }) else {
        return InferTy::Resolved(raw_ty);
    };
    // An inner supertype carries its own enclosing type, the one the clause
    // naming it gives (`extends Out<Long>.A`), which the receiver's needn't.
    let raw_ty = vlie_inference_context::context::substitute_enclosing(ctx.db, super_outer, raw_ty);
    let solved = type_args_as_solved(ctx, owner, solved_args);
    InferTy::Resolved(substitute_class_type_params(ctx, owner, raw_ty, &solved))
}

/// [`member_type_from_index_via_receiver`] for a member that an extension's
/// body reads without a receiver: `receiver_ty`'s own arguments replace the
/// type parameters of its class too, since no written receiver is left to
/// give them.
pub fn member_type_on_extension_receiver<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    receiver_ty: Type<'db>,
) -> InferTy<'db> {
    let declared = member_type_from_index_via_receiver(ctx, owner, member_index, receiver_ty);
    match (declared, receiver_ty.kind(ctx.db)) {
        (InferTy::Resolved(declared), TypeKind::Applied { base, args, .. })
            if *base == owner && !args.is_empty() =>
        {
            InferTy::Resolved(substitute_receiver_args(ctx, owner, declared, args))
        }
        (declared, _) => declared,
    }
}

/// Resolve the value a path's use names. A plain assignment resolves setter
/// availability, like the attribution of its target.
pub fn resolve_value_path<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> ResolvedName<'db> {
    value_candidate(
        ctx,
        &path_candidates_for_use(
            ctx,
            path_scope(ctx, expr_id),
            name,
            if ctx.is_assignment_target(expr_id) {
                vlie_declaration_index::KotlinApiUseSite::Write
            } else {
                vlie_declaration_index::KotlinApiUseSite::Read
            },
        ),
    )
}

/// The field or property `name` that the class of `receiver_t` or a supertype
/// declares.
///
/// In Java (JLS §8.3), a subclass field hides any supertype field of the same
/// name regardless of accessibility. In Kotlin (matching kotlinc's
/// `JavaClassUseSiteMemberScope.collectProperties`), a declared instance Java
/// field still hides inherited Java fields of the same name, while an
/// accessible inherited Kotlin property survives beside it; Kotlin falls back
/// to an inaccessible match only when no accessible match exists (preserving
/// `K04002` reporting).
pub fn select_field<'db>(
    ctx: &InferenceContext<'db>,
    receiver_t: Type<'db>,
    name: &str,
    scope: FieldScope,
) -> Option<SelectedField<'db>> {
    select_field_for_use(
        ctx,
        receiver_t,
        name,
        scope,
        vlie_declaration_index::KotlinApiUseSite::Read,
    )
}

/// Like [`select_field`], resolving overrides over all declared properties
/// first and then checking Kotlin API availability for `use_site` so a hidden
/// overriding property shadows the inherited declaration rather than falling
/// back to it.
pub fn select_field_for_use<'db>(
    ctx: &InferenceContext<'db>,
    receiver_t: Type<'db>,
    name: &str,
    scope: FieldScope,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> Option<SelectedField<'db>> {
    let TypeKind::Applied { base, .. } = receiver_t.kind(ctx.db) else {
        return None;
    };
    let selected = |owner, owner_ty, ty, member_index, hidden| SelectedField {
        owner,
        member_index,
        ty: field_type_through_receiver(ctx, owner, member_index, ty, receiver_t, owner_ty),
        hidden,
    };
    let is_java = vlie_inference_context::utils::is_java(ctx);
    let mut hidden_fallback = None;
    let mut saw_field = false;
    // Java reads a field of a Kotlin multi-file facade on whichever part
    // declares it.
    for part in vlie_declaration_index::source_facade_parts(ctx.db, *base) {
        if let Some((ty, index)) = lookup_field_in_type(ctx, part, name, scope) {
            if is_java || !kotlin_member_hidden(ctx, *base, part, index) {
                if !is_java
                    && !vlie_name_resolution::is_kotlin_member_available(
                        ctx.db, part, index, ctx.file, use_site,
                    )
                {
                    return None;
                }
                return Some(selected(part, receiver_t, ty, index, false));
            }
            if !is_kotlin_property(ctx, part, index) {
                saw_field = true;
            }
            if vlie_name_resolution::is_kotlin_member_available(
                ctx.db, part, index, ctx.file, use_site,
            ) {
                hidden_fallback.get_or_insert_with(|| selected(part, receiver_t, ty, index, true));
            }
        }
    }
    // Not found among accessible direct members — walk the supertypes. A Java
    // access selects the field `java_inherited_field_owner` names; Kotlin
    // selects the first accessible supertype match, a property before those
    // it overrides (skipping inherited Java
    // fields once a closer Java field was seen), falling back to an
    // inaccessible match only if no accessible one exists.
    let java_owner = if is_java {
        java_inherited_field_owner(ctx, *base, name)
    } else {
        None
    };
    let supers =
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver_t);
    let ordered = if is_java {
        supers.to_vec()
    } else {
        vlie_inference_receiver_lookup::call_site::overriders_first(ctx, &supers, &|class| {
            declares_value_named(ctx, class, name)
        })
    };
    for &super_ty in &ordered {
        let TypeKind::Applied { base: owner, .. } = super_ty.kind(ctx.db) else {
            continue;
        };
        if is_java && java_owner != Some(*owner) {
            continue;
        }
        let Some((ty, index)) = lookup_field_in_type(ctx, *owner, name, scope) else {
            continue;
        };
        if vlie_inference_type_attribution::invocation_types::replaced_by_delegation(
            ctx,
            *base,
            &ordered,
            (*owner, index),
        ) {
            continue;
        }
        let is_property = !is_java && is_kotlin_property(ctx, *owner, index);
        if !is_java && saw_field && !is_property {
            continue;
        }
        if is_java || !kotlin_member_hidden(ctx, *base, *owner, index) {
            if !is_java
                && !vlie_name_resolution::is_kotlin_member_available(
                    ctx.db, *owner, index, ctx.file, use_site,
                )
            {
                return None;
            }
            return Some(selected(*owner, super_ty, ty, index, false));
        }
        if !is_property {
            saw_field = true;
        }
        if vlie_name_resolution::is_kotlin_member_available(
            ctx.db, *owner, index, ctx.file, use_site,
        ) {
            hidden_fallback.get_or_insert_with(|| selected(*owner, super_ty, ty, index, true));
        }
    }
    hidden_fallback
}

/// Select a field or property across all member classes of `receiver_t` (a
/// single class, a multi-bound type parameter, a Kotlin intersection, or a
/// flexible Kotlin receiver's lower bound):
/// prefers accessible mutable properties, then the most specific read type
/// across the bounds, falling back to an inaccessible match when necessary.
pub fn select_field_on_receiver<'db>(
    ctx: &InferenceContext<'db>,
    receiver_t: Type<'db>,
    name: &str,
    scope: FieldScope,
) -> Option<SelectedField<'db>> {
    select_field_on_receiver_for_use(
        ctx,
        receiver_t,
        name,
        scope,
        vlie_declaration_index::KotlinApiUseSite::Read,
    )
}

/// Like [`select_field_on_receiver`], observing Kotlin API-version bounds for
/// `use_site`.
pub fn select_field_on_receiver_for_use<'db>(
    ctx: &InferenceContext<'db>,
    receiver_t: Type<'db>,
    name: &str,
    scope: FieldScope,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> Option<SelectedField<'db>> {
    let mut hidden_fallback = None;
    let mut selected: Option<SelectedField<'db>> = None;
    for site in vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver_t) {
        let site_scope =
            vlie_inference_receiver_lookup::receiver_scope::narrow_field_scope(ctx, site, scope);
        let Some(field) = select_field_for_use(ctx, site, name, site_scope, use_site) else {
            continue;
        };
        if field.hidden {
            hidden_fallback.get_or_insert(field);
            continue;
        }
        if vlie_inference_context::utils::is_java(ctx) {
            return Some(field);
        }
        // A var supplies both accessors even when a competing val has a
        // more specific read type. Otherwise prefer the covariant read type.
        if selected.as_ref().is_none_or(|prior| {
            let mutable = |field: &SelectedField<'db>| {
                kotlin_property_mutability(ctx, field.owner, field.member_index)
            };
            if let (Some(a), Some(b)) = (mutable(&field), mutable(prior))
                && a != b
            {
                return a;
            }
            let mut checker = vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view);
            field.ty != prior.ty
                && checker.is_subtype(field.ty, prior.ty)
                && !checker.is_subtype(prior.ty, field.ty)
        }) {
            selected = Some(field);
        }
    }
    selected.or(hidden_fallback)
}

/// What a Kotlin name read that no variable or classifier answers reports.
/// A name a function answers is wrong here but not unresolved, unless every
/// such function is an extension no implicit receiver fits.
pub fn unresolved_read<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
) -> Option<vlie_diagnostics::DiagnosticKind> {
    let functions = vlie_type_hierarchy::qualified_anonymous::resolve_name_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        name,
        Namespace::Value,
        &ctx.resolution_facts(),
    );
    let mut kind = vlie_diagnostics::DiagnosticKind::KUnresolvedReference;
    for function in &functions {
        kind = crate::candidate_preparation::unfit_extension(ctx, expr_id, function)?;
    }
    Some(kind)
}
