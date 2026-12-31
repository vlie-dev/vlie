// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Walk the inheritance chain of a type, substituting type arguments.
//!
//! Given `ArrayList<String>`, produces `[AbstractList<String>, List<String>,
//! Collection<String>, ...]` — the transitive closure of `DeclProvider`
//! superclass and interfaces with type arguments propagated from each
//! declaration's `extends`/`implements` clauses (falling back to positional
//! substitution only for providers that do not report clause arguments).

use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_def::{ClassViewKey, type_decl_in};
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_types::{Type, TypeArg, TypeKind};

use crate::context::BodyTypeName;

/// [`supertypes_in_view`]'s value at the start of a cycle it heads.
fn supertypes_in_view_cycle_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&Arc<[Type<'db>]>>,
    _ty: Type<'db>,
    _view: ClassViewKey<'db>,
) -> Arc<[Type<'db>]> {
    crate::counters::CYCLE_SEEDS.incr();
    Arc::from([])
}

/// Returns the transitive closure of `ty`'s parameterized supertypes in `view`.
///
/// The result includes **all** ancestors (superclass + interfaces) with type
/// arguments substituted from `ty`'s own arguments. The order is depth-first:
/// superclass first, then interfaces, then their ancestors recursively.
///
/// For an intersection, includes each applied component followed by its
/// ancestors, in declaration order, keeping the first occurrence of each
/// parameterization. Other non-class types have no nominal supertypes.
///
/// [`ClassViewKey::for_walk`] preserves the Kotlin source view. Within that
/// view, compilations share a walk when they select the same library copies
/// for every class whose copies differ in the hierarchy. If resolving a
/// name depends on the compilation's own modules, each compilation gets
/// its own walk.
pub fn parameterized_supertypes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Arc<[Type<'db>]> {
    use vlie_def::ViewDependence;
    let dependence = match ty.kind(db) {
        TypeKind::Applied { base, .. } => view_matters(db, *base),
        TypeKind::Intersection(_) => {
            crate::declared_bounds::applied_bound_parts_in_view(db, view, ty)
                .iter()
                .filter_map(|part| match part.kind(db) {
                    TypeKind::Applied { base, .. } => Some(view_matters(db, *base)),
                    _ => None,
                })
                .fold(ViewDependence::None, |combined, next| {
                    combined.join(db, next)
                })
        }
        _ => return Arc::from([]),
    };
    let view = view.for_walk(db, dependence);
    closure_in_view(db, ty, view)
}

/// A capture local to one invocation must not enter the query key or result.
fn closure_in_view<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    view: ClassViewKey<'db>,
) -> Arc<[Type<'db>]> {
    if ty.has_transient_capture(db) {
        compute_supertypes(db, ty, view)
    } else {
        supertypes_in_view(db, ty, view)
    }
}

/// [`view_matters`]'s value at the start of a cycle it heads: the walk
/// depends on nothing until a step of the cycle finds what it does.
fn view_matters_cycle_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&vlie_def::ViewDependence<'db>>,
    _tid: TypeId<'db>,
) -> vlie_def::ViewDependence<'db> {
    vlie_def::ViewDependence::None
}

/// What the supertypes of `class` depend on in the class view reading
/// them: what `class`'s own declaration and that of every class it inherits
/// from depend on ([`vlie_def::own_view_dependence`]), the classes the
/// pool's first copies name and those every other copy of a class whose
/// copies differ names. A walk that meets no such class reads the same in
/// every view.
#[salsa::tracked(returns(copy), cycle_initial = view_matters_cycle_initial)]
fn view_matters<'db>(db: &'db dyn Db, class: TypeId<'db>) -> vlie_def::ViewDependence<'db> {
    let own = vlie_def::own_view_dependence(db, class);
    if own == vlie_def::ViewDependence::Compilation {
        return own;
    }
    let mut supertypes = direct_supertypes(db, ClassViewKey::POOL, class);
    if matches!(own, vlie_def::ViewDependence::Copies(_)) {
        for sup in vlie_def::later_copy_supertypes(db, class) {
            if !supertypes.contains(&sup) {
                supertypes.push(sup);
            }
        }
    }
    supertypes.extend(vlie_resolve::kotlin_side(db, ClassViewKey::POOL, class));
    supertypes.into_iter().fold(own, |dependence, sup| {
        dependence.join(db, view_matters(db, sup))
    })
}

/// [`parameterized_supertypes`] under the view it settled on.
// Memoized per interned `Type` and view. B9 measured this running 1,676-3,855 times per
// generic call site and ~16.5x per subtype check, flat across arity — pure
// recomputation, and the earlier "recompute cheaply" choice this reverses.
//
// Landing this the first time served *stale* supertypes after an edit, because
// `TypeDecl`'s `PartialEq` compared only a `type_index` and Salsa
// backdated `type_decl` past a real change. That comparison is now
// structural; `editing_a_supertype_invalidates_the_memo` guards the behavior
// this memo depends on.
//
// A diamond anonymous class's supertypes read its creating body's inference,
// which may read them in turn (ADR-0543), so this query can head a cycle and
// starts its fixpoint iteration from no supertypes.
#[salsa::tracked(returns(clone), cycle_initial = supertypes_in_view_cycle_initial)]
fn supertypes_in_view<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    view: ClassViewKey<'db>,
) -> Arc<[Type<'db>]> {
    compute_supertypes(db, ty, view)
}

fn compute_supertypes<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    view: ClassViewKey<'db>,
) -> Arc<[Type<'db>]> {
    crate::counters::record_parameterized_supertypes();
    vlie_common::alloc_stats::measure_allocs(vlie_common::alloc_stats::Phase::Supertypes, || {
        if matches!(ty.kind(db), TypeKind::Intersection(_)) {
            let mut seen = FxHashSet::default();
            let mut result = Vec::new();
            for part in crate::declared_bounds::applied_bound_parts_in_view(db, view, ty) {
                let part = if part.nullability(db) == vlie_types::Nullability::NotNull {
                    part
                } else {
                    Type::new(db, part.kind(db).clone(), vlie_types::Nullability::NotNull)
                };
                let part = crate::platform_reading::canonicalize_type_in_view(db, view, part);
                let ancestors = closure_in_view(db, part, view);
                result.extend(
                    std::iter::once(part)
                        .chain(ancestors.iter().copied())
                        .filter(|ty| seen.insert(*ty)),
                );
            }
            return Arc::from(result);
        }
        let TypeKind::Applied { base, args, outer } = ty.kind(db) else {
            return Arc::from([]);
        };

        let mut out = SupertypeCollector::default();

        collect_supertypes(
            db,
            view,
            &mut out,
            *base,
            args,
            *outer,
            erases_raw_supertypes(view) && is_raw_class_type(db, view, ty),
        );

        Arc::from(out.result)
    })
}

/// The declared direct supertypes of `tid`, superclass first, for every
/// origin: a local or anonymous class's from its lowering-time record, which
/// `type_decl` doesn't cover, and every other type's from its
/// `DeclProvider`, a library class's from the copy `view` reads.
pub fn direct_supertypes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Vec<TypeId<'db>> {
    resolve_direct_supertypes_impl(db, view, tid, false).ids
}

/// Whether the class of `ty` and each of its supertypes resolve every
/// supertype they declare, so a member none of them has is absent rather
/// than inherited from a class that isn't found.
pub(crate) fn hierarchy_resolved<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    let mut roots = Vec::new();
    match ty.kind(db) {
        TypeKind::Applied { .. } => roots.push(ty),
        TypeKind::Intersection(_) => {
            let mut pending = vec![ty];
            let mut seen_parts = FxHashSet::default();
            while let Some(part) = pending.pop() {
                if !seen_parts.insert(part) {
                    continue;
                }
                match part.kind(db) {
                    TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
                    TypeKind::Applied { .. } => roots.push(part),
                    _ => return false,
                }
            }
            if roots.is_empty() {
                return false;
            }
        }
        _ => return false,
    }
    let supertypes = parameterized_supertypes(db, view, ty);
    let mut seen = FxHashSet::default();
    roots
        .iter()
        .chain(supertypes.iter())
        .all(|class| match class.kind(db) {
            TypeKind::Applied { base, .. } => {
                if !seen.insert(*base) {
                    return true;
                }
                !matches!(base.origin_ref(db), DeclOrigin::Error)
                    && resolve_direct_supertypes(db, view, *base).complete
            }
            _ => false,
        })
}

/// Whether `tid` and each of its supertypes resolve every supertype they
/// declare.
pub fn supertypes_resolved<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> bool {
    let mut seen = FxHashSet::default();
    supertypes_resolved_with_seen(db, view, tid, &mut seen)
}

fn supertypes_resolved_with_seen<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
    seen: &mut FxHashSet<TypeId<'db>>,
) -> bool {
    let mut pending = vec![tid];
    while let Some(next) = pending.pop() {
        if !seen.insert(next) {
            continue;
        }
        let supertypes = resolve_direct_supertypes(db, view, next);
        if !supertypes.complete {
            return false;
        }
        pending.extend(supertypes.ids);
    }
    true
}

/// Whether a negative compatibility comparison can rely on the complete
/// nominal hierarchy of this type and the arguments of its supertypes.
/// Modeled Kotlin builtins have known hierarchies even without members.
pub(crate) fn comparison_hierarchy_resolved<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    let mut expanded = FxHashSet::default();
    let mut resolved_seen = FxHashSet::default();
    crate::kotlin_view::type_graph_all(db, ty, |ty, pending| match ty.kind(db) {
        TypeKind::Error | TypeKind::InferVar { .. } => false,
        TypeKind::Applied { base, .. } if expanded.insert(*base) => {
            if !supertypes_resolved_with_seen(db, view, *base, &mut resolved_seen) {
                return false;
            }
            for ancestor in parameterized_supertypes(db, view, ty).iter() {
                if let TypeKind::Applied { args, outer, .. } = ancestor.kind(db) {
                    pending.extend(args.iter().filter_map(TypeArg::inner));
                    pending.extend(outer.iter().copied());
                }
            }
            true
        }
        _ => true,
    })
}

pub(crate) struct DirectSupertypes<'db> {
    pub(crate) ids: Vec<TypeId<'db>>,
    pub(crate) complete: bool,
}

/// Keep recovery edges available to lookup while preserving whether each
/// written supertype resolved for checks that depend on the whole hierarchy.
pub(crate) fn resolve_direct_supertypes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> DirectSupertypes<'db> {
    resolve_direct_supertypes_impl(db, view, tid, true)
}

fn resolve_direct_supertypes_impl<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
    need_complete: bool,
) -> DirectSupertypes<'db> {
    let as_read = |sup: TypeId<'db>| vlie_def::canonical_in_view(db, view, sup);
    if vlie_hir::is_local_or_anonymous(db, tid) {
        if crate::qualified_anonymous::depends_on_qualified_anonymous(db, tid)
            && let Some(body) = local_supertypes(db, tid, &[])
                .or_else(|| anonymous_clause_supertypes(db, tid, true))
        {
            let ids = body
                .types()
                .filter_map(|ty| match ty.kind(db) {
                    TypeKind::Applied { base, .. } => Some(as_read(*base)),
                    _ => None,
                })
                .collect();
            return DirectSupertypes {
                ids,
                complete: body.complete,
            };
        }
        if need_complete
            && let Some((func, anon_index)) =
                matches!(tid.origin_ref(db), DeclOrigin::Anonymous { .. })
                    .then(|| vlie_hir::declaring_body(db, tid))
                    .flatten()
            && let Some(info) = vlie_hir::function_body(db, func)
                .body
                .anonymous_classes
                .get(anon_index as usize)
            && info.diamond
        {
            let superclass = vlie_resolve::resolved_superclass(db, tid);
            let interfaces = vlie_resolve::resolved_interfaces(db, tid);
            let base_has_params = superclass
                .into_iter()
                .chain(interfaces.iter().copied())
                .any(|sup| own_type_param_count(db, view, sup) > 0);
            let resolved_complete = vlie_resolve::resolved_supertypes_complete(db, tid);
            let settled = if resolved_complete && base_has_params {
                crate::inference_cyclic(db, func)
                    .anonymous_supertype(anon_index)
                    .is_some_and(|ty| is_settled_diamond(db, view, ty))
            } else {
                false
            };
            let ids = superclass
                .into_iter()
                .chain(interfaces.iter().copied())
                .map(as_read)
                .collect();
            return DirectSupertypes {
                ids,
                complete: resolved_complete && (!base_has_params || settled),
            };
        }
        let superclass = vlie_resolve::resolved_superclass(db, tid);
        let interfaces = vlie_resolve::resolved_interfaces(db, tid);
        let ids = superclass
            .into_iter()
            .chain(interfaces.iter().copied())
            .map(as_read)
            .collect();
        return DirectSupertypes {
            ids,
            complete: need_complete && vlie_resolve::resolved_supertypes_complete(db, tid),
        };
    }
    let supertypes = vlie_resolve::direct_supertypes_in(db, view, tid);
    DirectSupertypes {
        ids: supertypes.iter().map(as_read).collect(),
        complete: supertypes.complete,
    }
}

#[derive(Default)]
struct SupertypeCollector<'db> {
    result: Vec<Type<'db>>,
    visited: FxHashSet<(TypeId<'db>, TypeId<'db>)>,
    seen_types: FxHashSet<Type<'db>>,
}

impl<'db> SupertypeCollector<'db> {
    fn push(&mut self, ty: Type<'db>) {
        if self.seen_types.insert(ty) {
            self.result.push(ty);
        }
    }
}

/// Recursively collect supertypes with type args substituted. `current_raw`
/// says the supertypes of `current_base` are erased (JLS 4.8): the walk starts
/// from a raw type, a clause names `current_base` raw, or, to a Java reader,
/// one of the types on the way to it is raw (see [`erases_raw_supertypes`]).
/// A caller that wants the arguments a class's own clauses give starts from
/// the class applied to its own type variables, not from the bare class.
fn collect_supertypes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    out: &mut SupertypeCollector<'db>,
    current_base: TypeId<'db>,
    current_args: &[TypeArg<'db>],
    current_outer: Option<Type<'db>>,
    current_raw: bool,
) {
    // A named local class (`DeclOrigin::Local`) or an anonymous class
    // (`DeclOrigin::Anonymous`) has no `DeclProvider` of its own — each is a
    // lowering-time record in its enclosing function's `Body`, not a
    // class-file member. `local_supertypes`/`anonymous_supertypes` read the
    // `extends`/`implements` clause straight from that record, fully
    // resolved (type arguments included) against the declaring file's
    // imports — unlike an ordinary `DeclProvider`, there is no
    // `supertype_type_args` to separately consult, so this step's own
    // `current_args` substitution below does not apply to them at all: the
    // clause was written with whatever type arguments it names already
    // (`new WithMember<JsonProperty.Access>() { ... }`), not in terms of a
    // type parameter this local/anonymous type would forward. A raw local
    // class's supertypes are the erasures of its clause's (JLS 4.8), as a
    // raw member class's are, so none of its own type variables escapes the
    // walk unsubstituted.
    if let Some(clauses) = local_or_anonymous_clauses(db, current_base, current_args) {
        for (ty, clause_raw) in clauses {
            let ty = crate::platform_reading::canonicalize_type_in_view(db, view, ty);
            let ty = match ty.kind(db) {
                TypeKind::Applied { base, .. } if current_raw => {
                    erased_class_type(db, view, *base, ty.nullability(db))
                }
                _ => ty,
            };
            let next_raw = current_raw || clause_raw;
            let TypeKind::Applied {
                base: next_base,
                args: next_args,
                outer: next_outer,
            } = ty.kind(db)
            else {
                continue;
            };
            if out.visited.insert((current_base, *next_base)) {
                out.push(ty);
                collect_supertypes(db, view, out, *next_base, next_args, *next_outer, next_raw);
            }
        }
        return;
    }

    // A mapped Java type is a Kotlin class to a Kotlin reader, whose members
    // and supertypes it has first.
    if let Some(kotlin) = vlie_resolve::kotlin_side(db, view, current_base)
        && out.visited.insert((current_base, kotlin))
    {
        out.push(Type::new(
            db,
            TypeKind::Applied {
                base: kotlin,
                args: current_args.into(),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        ));
        collect_supertypes(db, view, out, kotlin, current_args, None, current_raw);
    }

    let vlie_def::DirectSupertypes {
        superclass,
        interfaces,
        ..
    } = vlie_resolve::direct_supertypes_in(db, view, current_base);

    // Superclass
    if let Some(super_type_id) = superclass {
        let key = (current_base, super_type_id);
        if out.visited.insert(key) {
            let substituted = build_applied_with_substitution(
                db,
                view,
                current_base,
                super_type_id,
                current_args,
                current_outer,
                current_raw,
            );
            if let Some((ty, next_raw)) = substituted {
                // Recurse with *this* step's own substituted args, not the
                // caller's `current_args` — `current_args` belongs to
                // `current_base`, not `super_type_id`. Reusing it here would
                // resolve `super_type_id`'s own forwarded type parameters
                // (`class Mid<N> extends Grand<N>`) against the wrong
                // argument list two hops up the chain, silently degrading
                // every further-substituted type argument to `Star`/`Object`
                // beyond the first supertype step.
                let TypeKind::Applied {
                    base: next_base,
                    args: next_args,
                    outer: next_outer,
                } = ty.kind(db)
                else {
                    unreachable!("build_applied_with_substitution always returns Applied")
                };
                out.push(ty);
                collect_supertypes(db, view, out, *next_base, next_args, *next_outer, next_raw);
            }
        }
    }

    // Interfaces
    for iface_type_id in interfaces.iter().copied() {
        let key = (current_base, iface_type_id);
        if out.visited.insert(key) {
            let substituted = build_applied_with_substitution(
                db,
                view,
                current_base,
                iface_type_id,
                current_args,
                current_outer,
                current_raw,
            );
            if let Some((ty, next_raw)) = substituted {
                let TypeKind::Applied {
                    base: next_base,
                    args: next_args,
                    outer: next_outer,
                } = ty.kind(db)
                else {
                    unreachable!("build_applied_with_substitution always returns Applied")
                };
                out.push(ty);
                collect_supertypes(db, view, out, *next_base, next_args, *next_outer, next_raw);
            }
        }
    }
}

/// The member type `name` of `class`, declared or inherited (JLS 8.5).
/// Local and anonymous classes route through `vlie-resolve`'s tracked
/// hierarchy queries (`resolved_nested_types`), with a qualified Java
/// anonymous creation (`outer.new Inner() {}`) inheriting member types from
/// its inferred supertype.
pub(crate) fn nested_type_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    if vlie_hir::declaring_body(db, class).is_none() {
        return vlie_resolve::resolve_nested_type_in(db, view, class, name).type_id();
    }
    crate::qualified_anonymous::body_nested_candidates(db, view, class, name)
        .first()
        .copied()
}

/// The member type `name` that `class` itself declares, not one it inherits:
/// the one member type that shadows a type variable of `class` of the same
/// name (javac's `Resolve.findType` takes `findImmediateMemberType` before the
/// type variable and `findInheritedMemberType` after it).
pub(crate) fn declared_nested_type_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    if vlie_hir::is_local_or_anonymous(db, class) {
        return vlie_hir::local_or_anon_member_type(db, class, name);
    }
    vlie_def::declared_nested_type_id_in(db, view, class, name)
}

/// The anonymous or local class whose member `func` is, as a type.
fn inner_class_of<'db>(db: &'db dyn Db, func: vlie_hir::FunctionLoc<'db>) -> Option<TypeId<'db>> {
    let class = func.inner_class(db)?;
    let declaring = vlie_hir::declaring_function(db, func);
    match class {
        vlie_hir::InnerClass::Anonymous(anon_index) => {
            Some(vlie_hir::anonymous_class_type_id(db, declaring, anon_index))
        }
        vlie_hir::InnerClass::Local(local_index) => {
            let body = &vlie_hir::function_body(db, declaring).body;
            vlie_hir::local_class_type_id(db, body, declaring, local_index)
        }
    }
}

fn enclosing_class_tid<'db>(
    db: &'db dyn Db,
    file: vlie_salsa::FileId,
    top_level: u32,
    nesting: &[u32],
) -> Option<TypeId<'db>> {
    let sf = db.lookup_file(file)?;
    let tree = vlie_def::queries::item_tree(db, sf);
    let loc = vlie_def::ItemLoc {
        top_level,
        nesting: nesting.into(),
    };
    Some(TypeId::new(
        db,
        DeclOrigin::Source(file),
        vlie_def::compute_fqn(file, tree, &loc),
    ))
}

/// The superclass of the local class `tid`, applied to `args`, or of the
/// anonymous class `tid`, which no `DeclProvider` serves, or `None` for any
/// other class.
pub(crate) fn body_class_superclass<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    args: &[TypeArg<'db>],
) -> Option<Type<'db>> {
    let body = local_supertypes(db, tid, args).or_else(|| anonymous_supertypes(db, tid))?;
    body.superclass
}

struct BodySupertypes<'db> {
    superclass: Option<Type<'db>>,
    interfaces: Vec<Type<'db>>,
    complete: bool,
}

impl<'db> BodySupertypes<'db> {
    fn types(&self) -> impl Iterator<Item = Type<'db>> {
        self.superclass
            .into_iter()
            .chain(self.interfaces.iter().copied())
    }
}

fn is_interface_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, class: TypeId<'db>) -> bool {
    if matches!(class.origin(db), DeclOrigin::Local { .. }) {
        return vlie_hir::local_class_item(db, class).is_some_and(|c| {
            matches!(
                c.kind,
                vlie_def::ClassKind::Interface | vlie_def::ClassKind::AnnotationDecl
            )
        });
    }
    matches!(
        type_decl_in(db, view, class).kind(db),
        vlie_def::DeclKind::Interface
            | vlie_def::DeclKind::AnnotationDecl
            | vlie_def::DeclKind::FunInterface
    )
}

/// Resolve a written clause's type arguments and enclosing qualifier directly
/// against a tracked supertype `target`, preserving generic parameterization
/// even when the inference-layer base lookup did not resolve the base name
/// (e.g. via a Java module import).
#[expect(
    clippy::too_many_arguments,
    reason = "clause resolution takes the header scope components directly"
)]
fn resolve_written_args_for_base<'db>(
    db: &'db dyn Db,
    fim: &vlie_resolve::FileImportMap<'db>,
    clause: &vlie_def::TypeRef,
    target: TypeId<'db>,
    params: &[(&str, u16)],
    owner: TypeId<'db>,
    enclosing: crate::context::EnclosingTypeParams<'_, 'db>,
    local_lookup: crate::context::LocalTypeLookup<'_, 'db>,
) -> Type<'db> {
    let view = ClassViewKey::of_file(db, fim.file);
    let (type_args, nullable) = match clause.unannotated() {
        vlie_def::TypeRef::Named {
            type_args,
            nullable,
            ..
        } => (&type_args[..], *nullable),
        _ => (&[][..], vlie_types::Nullability::NotNull),
    };
    let resolve = |r: &vlie_def::TypeRef| {
        crate::context::resolve_type_ref_with_type_params_scoped(
            db,
            fim,
            r,
            params,
            owner,
            enclosing,
            local_lookup,
        )
    };
    let args: Box<[TypeArg<'db>]> = type_args
        .iter()
        .map(|arg| crate::context::resolve_signature_type_arg(arg, &resolve))
        .collect();
    let lexical = enclosing.map(|(_, o)| o).unwrap_or(owner);
    let outer =
        crate::context::enclosing_type_of_ref(db, view, target, clause, Some(lexical), &resolve);
    Type::new(
        db,
        TypeKind::Applied {
            base: target,
            args,
            outer,
        },
        nullable,
    )
}

/// Pair each supertype `TypeId` from `vlie-resolve`'s hierarchy queries with
/// its parameterized `Type` from resolved written clauses when available.
/// When a written clause matches `edge`'s simple name but failed base lookup
/// in the inference layer, attach its resolved type arguments and qualifier
/// directly to `edge` instead of manufacturing a raw type.
fn applied_for_edge<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    edge: TypeId<'db>,
    written: &[(&vlie_def::TypeRef, Type<'db>)],
    resolve_clause_for_base: &dyn Fn(&vlie_def::TypeRef, TypeId<'db>) -> Type<'db>,
) -> Type<'db> {
    let target = vlie_def::canonical_in_view(db, view, edge);
    if let Some((_, ty)) = written.iter().find(|(_, ty)| match ty.kind(db) {
        TypeKind::Applied { base, .. } => vlie_def::canonical_in_view(db, view, *base) == target,
        _ => false,
    }) {
        return *ty;
    }
    let target_fqn = target.fqn(db);
    let target_name = target_fqn.class_path.last().map(|n| n.as_str());
    if let Some((tr, _)) = written.iter().find(|(tr, ty)| {
        !matches!(ty.kind(db), TypeKind::Applied { .. })
            && matches!(
                tr.unannotated(),
                vlie_def::TypeRef::Named { name, .. } if Some(name.as_str()) == target_name
            )
    }) {
        return resolve_clause_for_base(tr, target);
    }
    Type::new(
        db,
        TypeKind::Applied {
            base: target,
            args: Box::new([]),
            outer: None,
        },
        vlie_types::Nullability::NotNull,
    )
}

/// The type a supertype clause of a local or anonymous class names. A Kotlin
/// class that implements a function type implements its function class.
fn resolve_supertype_clause<'db>(
    db: &'db dyn Db,
    fim: &vlie_resolve::FileImportMap<'db>,
    clause: &vlie_def::TypeRef,
    params: &[(&str, u16)],
    owner: TypeId<'db>,
    enclosing: crate::context::EnclosingTypeParams<'_, 'db>,
    local_lookup: crate::context::LocalTypeLookup<'_, 'db>,
) -> Type<'db> {
    let ty = crate::context::resolve_type_ref_with_type_params_scoped(
        db,
        fim,
        clause,
        params,
        owner,
        enclosing,
        local_lookup,
    );
    let view = ClassViewKey::of_file(db, fim.file);
    crate::subtype_checker::function_class(db, view, ty).unwrap_or(ty)
}

/// The superclass of a local or anonymous class whose declaration names
/// none: `Object` in Java (JLS 8.1.4) and `Any` in Kotlin.
fn implicit_superclass<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Type<'db> {
    if crate::kotlin_view::is_kotlin(view) {
        crate::kotlin_view::top_class(db, view)
    } else {
        object_type(db, view)
    }
}

/// The supertypes of a `DeclOrigin::Local` type, resolved in the class's own
/// header scope (`header_scope_name`) and anchored on `vlie-resolve`'s tracked
/// hierarchy queries (except when lexically enclosed by a Java qualified
/// anonymous creation, whose inherited member types depend on inference).
///
/// `current_args` are the type arguments the *subtype* supplied for this
/// local class's own type parameters, threaded down by
/// [`collect_supertypes`].
fn local_supertypes<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    current_args: &[TypeArg<'db>],
) -> Option<BodySupertypes<'db>> {
    if !matches!(tid.origin(db), DeclOrigin::Local { .. }) {
        return None;
    }
    let (func, local_index) = vlie_hir::declaring_body(db, tid)?;
    let file = func.file(db);
    let view = vlie_def::ClassViewKey::of_file(db, file);
    let sf = db.lookup_file(file)?;
    let bwsm = vlie_hir::function_body(db, func);
    let info = bwsm.body.local_classes.get(local_index as usize)?;
    let fim = vlie_resolve::file_import_map(db, sf);
    let enclosing = lexically_enclosing_class(db, tid);
    let own_params: Vec<(&str, u16)> = info
        .type_params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
        .collect();
    let solved: Vec<Type<'db>> = current_args
        .iter()
        .map(|a| match a {
            TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => *t,
            TypeArg::Star => object_type(db, view),
        })
        .collect();
    let local_lookup = |name: &str| -> Option<BodyTypeName<'db>> {
        header_scope_name(db, view, &fim, tid, name).map(SignatureTypeName::body_type_name)
    };
    let enclosing_ctx = enclosing.map(|e| (&[][..], e));
    let resolve = |tr: &vlie_def::TypeRef| -> Type<'db> {
        let resolved = resolve_supertype_clause(
            db,
            &fim,
            tr,
            &own_params,
            tid,
            enclosing_ctx,
            Some(&local_lookup),
        );
        crate::context::substitute_owner_type_params(db, tid, resolved, &solved, None)
    };
    let resolve_for_base = |tr: &vlie_def::TypeRef, target: TypeId<'db>| -> Type<'db> {
        let resolved = resolve_written_args_for_base(
            db,
            &fim,
            tr,
            target,
            &own_params,
            tid,
            enclosing_ctx,
            Some(&local_lookup),
        );
        crate::context::substitute_owner_type_params(db, tid, resolved, &solved, None)
    };
    let enum_supertype = |sup: TypeId<'db>| {
        let self_ty = Type::new(
            db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_def::canonical_in_view(db, view, sup),
                args: Box::new([TypeArg::Invariant(self_ty)]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        )
    };
    let written_super = info.superclass.as_ref().map(|tr| (tr, resolve(tr)));
    let written_ifaces: Vec<(&vlie_def::TypeRef, Type<'db>)> =
        info.interfaces.iter().map(|tr| (tr, resolve(tr))).collect();
    if crate::qualified_anonymous::depends_on_qualified_anonymous(db, tid) {
        let super_ty = written_super
            .as_ref()
            .map(|(_, ty)| *ty)
            .filter(|ty| matches!(ty.kind(db), TypeKind::Applied { .. }));
        let mut iface_tys: Vec<Type<'db>> = written_ifaces
            .iter()
            .map(|(_, ty)| *ty)
            .filter(|ty| matches!(ty.kind(db), TypeKind::Applied { .. }))
            .collect();
        let complete = (info.superclass.is_none() || super_ty.is_some())
            && iface_tys.len() == info.interfaces.len();
        let superclass = super_ty.or_else(|| {
            if info.superclass.is_some() {
                return None;
            }
            match info.kind {
                vlie_def::ClassKind::Enum => {
                    vlie_def::resolve_type_id_from(db, file, "java.lang", "Enum")
                        .map(enum_supertype)
                }
                vlie_def::ClassKind::Record => {
                    vlie_def::resolve_type_id_from(db, file, "java.lang", "Record").map(|rec| {
                        Type::new(
                            db,
                            TypeKind::Applied {
                                base: vlie_def::canonical_in_view(db, view, rec),
                                args: Box::new([]),
                                outer: None,
                            },
                            vlie_types::Nullability::NotNull,
                        )
                    })
                }
                vlie_def::ClassKind::Interface if info.interfaces.is_empty() => {
                    Some(implicit_superclass(db, view))
                }
                vlie_def::ClassKind::Interface | vlie_def::ClassKind::AnnotationDecl => None,
                _ => Some(implicit_superclass(db, view)),
            }
        });
        if info.kind == vlie_def::ClassKind::AnnotationDecl
            && let Some(ann) =
                vlie_def::resolve_type_id_from(db, file, "java.lang.annotation", "Annotation")
        {
            iface_tys.push(Type::new(
                db,
                TypeKind::Applied {
                    base: vlie_def::canonical_in_view(db, view, ann),
                    args: Box::new([]),
                    outer: None,
                },
                vlie_types::Nullability::NotNull,
            ));
        }
        return Some(BodySupertypes {
            superclass,
            interfaces: iface_tys,
            complete,
        });
    }
    let written: Vec<(&vlie_def::TypeRef, Type<'db>)> =
        written_super.into_iter().chain(written_ifaces).collect();
    let resolved_super = vlie_resolve::resolved_superclass(db, tid);
    let resolved_ifaces = vlie_resolve::resolved_interfaces(db, tid);
    // JLS 8.9: a local enum implicitly extends `Enum<E>` parameterized by itself.
    let superclass = resolved_super.map(|sup| {
        if info.kind == vlie_def::ClassKind::Enum && info.superclass.is_none() {
            enum_supertype(sup)
        } else {
            applied_for_edge(db, view, sup, &written, &resolve_for_base)
        }
    });
    let interfaces = resolved_ifaces
        .iter()
        .map(|&iface| applied_for_edge(db, view, iface, &written, &resolve_for_base))
        .collect();
    Some(BodySupertypes {
        superclass,
        interfaces,
        complete: vlie_resolve::resolved_supertypes_complete(db, tid),
    })
}

/// Whether `tid` is an anonymous class whose creation writes its base type's
/// arguments as a diamond, `new Box<>() {}`.
pub(crate) fn is_diamond_anonymous<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    if !matches!(tid.origin(db), DeclOrigin::Anonymous { .. }) {
        return false;
    }
    vlie_hir::declaring_body(db, tid).is_some_and(|(func, anon_index)| {
        vlie_hir::function_body(db, func)
            .body
            .anonymous_classes
            .get(anon_index as usize)
            .is_some_and(|info| info.diamond)
    })
}

/// The supertype a diamond anonymous class creation names before its type
/// arguments are inferred, or where their inference failed: each is unknown,
/// which tells it from the raw supertype of a creation that applies only by
/// an unchecked conversion (JLS 15.12.2.6, 18.5.2.1).
pub(crate) fn unsettled_diamond<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    base: TypeId<'db>,
    outer: Option<Type<'db>>,
    nullability: vlie_types::Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: (0..own_type_param_count(db, view, base))
                .map(|_| TypeArg::Invariant(Type::new_error(db)))
                .collect(),
            outer,
        },
        nullability,
    )
}

/// Whether `ty`, the supertype of a diamond anonymous class, is the one its
/// creation inferred: raw, or with every type argument known.
fn is_settled_diamond<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, args, .. } = ty.kind(db) else {
        return false;
    };
    args.is_empty()
        || (args.len() == own_type_param_count(db, view, *base)
            && !ty.flags(db).intersects(
                vlie_types::TypeFlags::HAS_ERROR | vlie_types::TypeFlags::HAS_INFER_VAR,
            ))
}

/// Where a type in a signature of a local or anonymous class is written,
/// which decides the scopes its simple names are read in (JLS 6.3, 8.1.4).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SignatureScope {
    /// The class's type parameter section or its `extends` or `implements`
    /// clause, outside its body: the class's own name and type variables,
    /// then the scope the class is declared in, its own members left out.
    Header,
    /// A record component or the signature of a member: the class's own
    /// members as well, before the scope around it.
    Members,
}

impl SignatureScope {
    /// The scope a type written at `place` is read in.
    pub(crate) fn of(place: vlie_hir::BodyClassSignaturePlace) -> Self {
        match place {
            vlie_hir::BodyClassSignaturePlace::TypeParameterBound
            | vlie_hir::BodyClassSignaturePlace::SupertypeClause => SignatureScope::Header,
            vlie_hir::BodyClassSignaturePlace::Member => SignatureScope::Members,
        }
    }
}

/// What a simple type name in a signature of a local or anonymous class
/// names, as [`body_class_signature_name`] reads it.
#[derive(Copy, Clone, Debug)]
pub(crate) enum SignatureTypeName<'db> {
    /// A class or interface.
    Class(TypeId<'db>),
    /// Two different member types a class around the signature inherits
    /// (JLS 8.5), which javac reports as ambiguous; the first stands in for
    /// typing, as it does for `J06003` everywhere (SPC-1140).
    Ambiguous(TypeId<'db>),
    /// A type variable: the `index`-th type parameter of `owner`.
    TypeVariable {
        /// The type parameter's owner, as its `TypeKind::TypeParam` carries.
        owner: TypeId<'db>,
        /// The type parameter's position in its owner's list.
        index: u16,
    },
}

impl<'db> SignatureTypeName<'db> {
    /// The name as typing reads it, an ambiguous name as its first type.
    pub(crate) fn body_type_name(self) -> BodyTypeName<'db> {
        match self {
            SignatureTypeName::Class(tid) | SignatureTypeName::Ambiguous(tid) => {
                BodyTypeName::Class(tid)
            }
            SignatureTypeName::TypeVariable { owner, index } => {
                BodyTypeName::TypeVariable { owner, index }
            }
        }
    }
}

/// What the simple type name `name` names in a signature of `class`, a local
/// or anonymous class, written in `scope`: the scopes around the class
/// innermost first, as javac's `Resolve.findType` walks them (JLS 6.3,
/// 6.4.1), then the file `fim` maps, its imports, package and `java.lang`.
/// The one reading every reader of such a signature shares: the inference
/// walk typing a member it calls, the bounds of a member's type variables,
/// and the diagnosis of a name nothing names. `None` when nothing names it;
/// a single-type import of a class that doesn't exist imports no type (JLS
/// 7.5.1).
///
/// So `<T extends Bar>` on a method of an anonymous class names the
/// enclosing class's member `Bar`, not a class `Bar` of the package, and
/// `T get()` of a local class in `<T> T m()` names `m`'s type variable. A
/// type variable read across a static context, a class's from a local class
/// in a static method or one a local record declares, is still the variable,
/// as javac finds it before it reports the context (`J07001`, the semantic
/// validator's).
pub(crate) fn body_class_signature_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    fim: &vlie_resolve::FileImportMap<'db>,
    class: TypeId<'db>,
    scope: SignatureScope,
    name: &str,
) -> Option<SignatureTypeName<'db>> {
    let scoped = match scope {
        SignatureScope::Header => header_scope_name(db, view, fim, class, name),
        SignatureScope::Members => members_scope_name(db, view, fim, class, name),
    };
    scoped.or_else(|| {
        let bare = vlie_def::TypeRef::named([], vlie_def::Name::new(name));
        let tid = vlie_resolve::resolve_type_ref_to_id(db, fim, &bare)?;
        (!matches!(tid.origin_ref(db), DeclOrigin::Error)).then_some(SignatureTypeName::Class(tid))
    })
}

/// Resolve a type in a member signature of a local or anonymous class,
/// including the class's lexical type declarations and type parameters.
pub fn resolve_body_class_member_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    fim: &vlie_resolve::FileImportMap<'db>,
    class: TypeId<'db>,
    type_ref: &vlie_def::TypeRef,
) -> Type<'db> {
    let scope = |name: &str| {
        body_class_signature_name(db, view, fim, class, SignatureScope::Members, name)
            .map(SignatureTypeName::body_type_name)
    };
    crate::context::resolve_type_ref_with_type_params_scoped(
        db,
        fim,
        type_ref,
        &[],
        class,
        None,
        Some(&scope),
    )
}

/// [`body_class_signature_name`] in the header of `class`: its own name and
/// type variables, then the scope the class is declared in, where its own
/// members aren't (JLS 6.3, 8.1.4). A class a body declares sees the local
/// classes declared before it and the type variables of the method or
/// constructor declaring it; a member class of a body class sees that
/// class's members.
fn header_scope_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    fim: &vlie_resolve::FileImportMap<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<SignatureTypeName<'db>> {
    if matches!(class.origin_ref(db), DeclOrigin::Local { .. })
        && class.fqn(db).class_path.last().map(|n| n.as_str()) == Some(name)
    {
        return Some(SignatureTypeName::Class(class));
    }
    let own = vlie_hir::class_type_params(db, view, class);
    if let Some(index) = type_param_index(own.iter().map(|tp| tp.name.as_str()), name) {
        return Some(SignatureTypeName::TypeVariable {
            owner: class,
            index,
        });
    }
    if let Some((func, _)) = declared_in_body(db, class) {
        if let Some(tid) = sibling_local_class_in_scope(db, class, name) {
            return Some(SignatureTypeName::Class(tid));
        }
        if let Some((params, owner)) = crate::declared_bounds::function_type_params(db, func)
            && let Some(index) = type_param_index(params.iter().map(|tp| tp.name.as_str()), name)
        {
            return Some(SignatureTypeName::TypeVariable { owner, index });
        }
    }
    let around = lexically_enclosing_class(db, class)?;
    members_scope_name(db, view, fim, around, name)
}

/// [`body_class_signature_name`] in the body of `class`, which sees its
/// members: for `class` and each local or anonymous class around it, a local
/// class's own name, its type variables and member types, declared or
/// inherited, the local classes of the body that declares it in scope where
/// it is declared ([`sibling_local_class_in_scope`]), and the type variables
/// of the method or constructor whose body declares it, then the type
/// variables and member types of the named classes around them. `None`
/// leaves the name to the file's imports and its package.
fn members_scope_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    fim: &vlie_resolve::FileImportMap<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<SignatureTypeName<'db>> {
    let mut current = Some(class);
    while let Some(c) = current.filter(|c| vlie_hir::is_local_or_anonymous(db, *c)) {
        if matches!(c.origin(db), DeclOrigin::Local { .. })
            && c.fqn(db).class_path.last().map(|n| n.as_str()) == Some(name)
        {
            return Some(SignatureTypeName::Class(c));
        }
        let own = vlie_hir::class_type_params(db, view, c);
        if let Some(index) = type_param_index(own.iter().map(|tp| tp.name.as_str()), name) {
            return Some(match declared_nested_type_in(db, view, c, name) {
                Some(tid) => SignatureTypeName::Class(tid),
                None => SignatureTypeName::TypeVariable { owner: c, index },
            });
        }
        if let Some(found) = body_class_member_type(db, view, c, name) {
            return Some(found);
        }
        if let Some(tid) = sibling_local_class_in_scope(db, c, name) {
            return Some(SignatureTypeName::Class(tid));
        }
        let next = lexically_enclosing_class(db, c);
        // The declaring method's type variables are in scope between the
        // class and the class around that method; a member class of a local
        // class shares its declaring body and meets them later.
        let declaring = vlie_hir::declaring_body(db, c).map(|(func, _)| func);
        let leaves_body =
            next.is_none_or(|n| vlie_hir::declaring_body(db, n).map(|(func, _)| func) != declaring);
        if leaves_body
            && let Some(func) = declaring
            && let Some((params, owner)) = crate::declared_bounds::function_type_params(db, func)
            && let Some(index) = type_param_index(params.iter().map(|tp| tp.name.as_str()), name)
        {
            return Some(SignatureTypeName::TypeVariable { owner, index });
        }
        current = next;
    }
    std::iter::successors(current, |c| {
        vlie_def::enclosing_class_type_id_in(db, view, *c)
    })
    .find_map(|c| {
        let own = vlie_hir::class_type_params(db, view, c);
        if let Some(index) = type_param_index(own.iter().map(|tp| tp.name.as_str()), name) {
            return Some(SignatureTypeName::TypeVariable { owner: c, index });
        }
        let tid = nested_type_in(db, view, c, name)?;
        // A member type the named class inherits from two supertypes is
        // ambiguous there, as the class-scope lookup reads it.
        let ambiguous = declared_nested_type_in(db, view, c, name).is_none()
            && vlie_resolve::enclosing_member_type_is_ambiguous(
                db,
                fim,
                &c.fqn(db).class_path,
                name,
            );
        Some(if ambiguous {
            SignatureTypeName::Ambiguous(tid)
        } else {
            SignatureTypeName::Class(tid)
        })
    })
}

/// The member type `name` of the local or anonymous class `class`: the one
/// it declares, or the one it inherits, ambiguous when two of its direct
/// supertypes each have a different one of the name (JLS 8.5).
fn body_class_member_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<SignatureTypeName<'db>> {
    let candidates = crate::qualified_anonymous::body_nested_candidates(db, view, class, name);
    let &found = candidates.first()?;
    Some(if candidates.len() > 1 {
        SignatureTypeName::Ambiguous(found)
    } else {
        SignatureTypeName::Class(found)
    })
}

/// The position of the type parameter `name` among `names`, a declaration's
/// type parameter names in order. A declaration lists far fewer than
/// `u16::MAX` type parameters; one past it names none.
fn type_param_index<'a>(names: impl IntoIterator<Item = &'a str>, name: &str) -> Option<u16> {
    let index = names.into_iter().position(|n| n == name)?;
    u16::try_from(index).ok()
}

/// The local class named `name` of the body that declares the local or
/// anonymous class `class`, in scope where `class` is declared (JLS 6.3): a
/// class declared directly in a block whose block holds that declaration and
/// that is declared before it or is it, the innermost such class where
/// blocks nest. A class declared in a block that has ended, or later in the
/// block, isn't in scope. A body whose blocks lowering didn't record, a
/// Kotlin one, takes a class of the name only when the body declares one.
fn sibling_local_class_in_scope<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let (creator, index) = vlie_hir::declaring_body(db, class)?;
    let bwsm = vlie_hir::function_body(db, creator);
    let at = declaration_start(db, class, &bwsm.body, index)?;
    local_class_in_body(db, creator, &bwsm.body, name, Some(at))
}

/// Where the local or anonymous class `class`, at `index` among the classes
/// of its kind that `body` declares, is declared.
fn declaration_start<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    body: &vlie_hir::Body<'db>,
    index: u32,
) -> Option<rowan::TextSize> {
    let start = match class.origin_ref(db) {
        DeclOrigin::Local { .. } => body
            .local_classes
            .get(index as usize)?
            .declaration_site
            .start_in_body(),
        _ => body
            .anonymous_classes
            .get(index as usize)?
            .declaration_site
            .as_ref()?
            .start_in_body(),
    };
    Some(start)
}

/// Where the local or anonymous class `class` is declared in the body that
/// declares it as one of its statements or expressions, the position its
/// signature reads that body's scope at (JLS 6.3). `None` for a member type
/// of another local or anonymous class, whose scope is that class's body,
/// and for any other class.
pub(crate) fn body_declaration_position<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
) -> Option<rowan::TextSize> {
    let (func, index) = declared_in_body(db, class)?;
    let bwsm = vlie_hir::function_body(db, func);
    declaration_start(db, class, &bwsm.body, index)
}

/// What the simple type name `name` names in `body`, the body of `func`, from
/// the scopes code in a body adds, innermost first, as javac's
/// `Resolve.findType` walks them (JLS 6.3, 6.4.1): the local classes the body
/// declares, then for each local or anonymous class around the body, its own
/// type variables and member types, declared or inherited, and then the
/// local classes of the body that class is declared in. A member type of a
/// local class so shadows a local class of the body around it. `None` leaves
/// the name to the classes of the file and the imports. It reads no
/// inference, so an anonymous class's supertype clause resolves through it as
/// the creating body's walk does.
///
/// `at` is where in `body` the name is written, which scopes the body's own
/// local classes (JLS 6.3); each body around it is read at the declaration
/// of the class it declares. With no position, a synthetic expression's,
/// which stands nowhere in the source, the body's own local class of the
/// name stands wherever it is declared.
///
/// `parameters` tells whether a type variable answers where the name stands.
pub(crate) fn body_scope_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    func: vlie_hir::FunctionLoc<'db>,
    body: &vlie_hir::Body<'db>,
    parameters: vlie_def::TypeParameterScope,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<crate::context::BodyTypeName<'db>> {
    use crate::context::BodyTypeName;
    let local = local_class_in_body(db, func, body, name, at);
    if !body.anonymous_classes.is_empty()
        && let Some(at) = at
        && let Some(file) = db.lookup_file(func.file(db))
        && file.language(db).is_kotlin()
    {
        let imports = vlie_resolve::file_import_map(db, file);
        if let Some((range, class)) =
            vlie_resolve::kotlin_supertype_argument_classifiers(db, &imports, func, body, name, at)
                .into_iter()
                .next()
        {
            let local_inside = local
                .and_then(|local| vlie_hir::declaring_body(db, local))
                .filter(|(owner, _)| *owner == func)
                .and_then(|(_, index)| body.local_classes.get(index as usize))
                .is_some_and(|local| range.contains_range(local.declaration_site.range_in_body()));
            if !local_inside {
                return Some(BodyTypeName::Class(class));
            }
        }
    }
    if let Some(found) = local {
        return Some(BodyTypeName::Class(found));
    }
    let mut class = inner_class_of(db, func);
    while let Some(current) = class.filter(|c| vlie_hir::is_local_or_anonymous(db, *c)) {
        let own = vlie_hir::class_type_params(db, view, current);
        if parameters.includes()
            && let Some(index) = type_param_index(own.iter().map(|tp| tp.name.as_str()), name)
        {
            return Some(match declared_nested_type_in(db, view, current, name) {
                Some(tid) => BodyTypeName::Class(tid),
                None => BodyTypeName::TypeVariable {
                    owner: current,
                    index,
                },
            });
        }
        if let Some(tid) = nested_type_in(db, view, current, name) {
            return Some(BodyTypeName::Class(tid));
        }
        if let Some((declaring, index)) = declared_in_body(db, current) {
            let declaring_body = vlie_hir::function_body(db, declaring);
            let declared = declaration_start(db, current, &declaring_body.body, index);
            if let Some(found) =
                local_class_in_body(db, declaring, &declaring_body.body, name, declared)
            {
                return Some(BodyTypeName::Class(found));
            }
        }
        class = lexically_enclosing_class(db, current);
    }
    None
}

/// The class that the simple name `name` names at `at` in `body`, the body of
/// `func`, by the scopes that code in a body adds: the local classes in scope
/// and the member types of the local and anonymous classes around the body.
/// `at` counts from the start of the body. `None` leaves the name to the
/// classes of the file and the imports, which name resolution looks up.
pub fn body_class_named<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    func: vlie_hir::FunctionLoc<'db>,
    body: &vlie_hir::Body<'db>,
    name: &str,
    at: rowan::TextSize,
) -> Option<TypeId<'db>> {
    let parameters = vlie_def::TypeParameterScope::Hidden;
    match body_scope_name(db, view, func, body, parameters, name, Some(at))? {
        crate::context::BodyTypeName::Class(class) => Some(class),
        crate::context::BodyTypeName::TypeVariable { .. } => None,
    }
}

/// The body that declares the local or anonymous class `class` as one of
/// its statements or expressions, with the class's index there, or `None`
/// for a member type of another local or anonymous class, whose scope is
/// that class's body.
fn declared_in_body<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
) -> Option<(vlie_hir::FunctionLoc<'db>, u32)> {
    let (func, index) = vlie_hir::declaring_body(db, class)?;
    if matches!(class.origin(db), DeclOrigin::Local { .. }) {
        let body = vlie_hir::function_body(db, func);
        let info = body.body.local_classes.get(index as usize)?;
        if info.parent_local_index.is_some() || info.parent_anonymous_index.is_some() {
            return None;
        }
    }
    Some((func, index))
}

/// The named local class `name` that `body`, the body of `func`, declares,
/// in scope at `at` (JLS 6.3): a class declared directly in a block that
/// holds `at`, at or before `at`, the innermost such class where blocks
/// nest. A class declared in a block that has ended, or later in the block,
/// isn't in scope, in Kotlin as in Java. With no position the body's first
/// class of the name stands.
fn local_class_in_body<'db>(
    db: &'db dyn Db,
    func: vlie_hir::FunctionLoc<'db>,
    body: &vlie_hir::Body<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    // Only a class declared directly in the body is nameable here: JLS
    // §8.1.3 scopes a *member* type of a local class to that class's own
    // body, and member types share this list (see
    // `LocalClassInfo::parent_local_index`), as is a member type of an
    // anonymous class (`parent_anonymous_index`).
    let named = |lc: &vlie_hir::LocalClassInfo| {
        lc.parent_local_index.is_none()
            && lc.parent_anonymous_index.is_none()
            && lc.name.as_str() == name
    };
    let Some(at) = at else {
        let local_index = body.local_classes.iter().position(named)?;
        return vlie_hir::local_class_type_id(db, body, func, local_index as u32);
    };
    let sites = vlie_hir::body_sites(db, func);
    let (found, _) = body
        .local_classes
        .iter()
        .enumerate()
        .filter(|(_, lc)| named(lc))
        .filter_map(|(i, _)| {
            let scope = sites.local_class_scope_in_body(i)?;
            let declared = scope.declared_in_body().start();
            (scope.block_in_body().contains(at) && declared <= at).then_some((i as u32, declared))
        })
        .max_by_key(|&(_, declared)| declared)?;
    vlie_hir::local_class_type_id(db, body, func, found)
}

/// The class an anonymous class's creation names and extends, whose
/// constructor the creation's arguments select (JLS 15.9.3, 15.9.5), or
/// `None` when the creation names an interface, whose anonymous class takes
/// no arguments, or names nothing that resolved. A creation naming `Object`
/// itself reads as one that resolved to nothing, so it is `None` too.
pub(crate) fn anonymous_class_superclass<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
) -> Option<Type<'db>> {
    // The creation reads its clause as written: the diamond's arguments are
    // what its own inference is about to infer.
    let BodySupertypes {
        superclass,
        interfaces,
        ..
    } = anonymous_clause_supertypes(db, tid, false)?;
    let superclass = superclass?;
    let view = vlie_hir::declaring_body(db, tid)
        .map_or(vlie_def::ClassViewKey::POOL, |(func, _)| {
            vlie_def::ClassViewKey::of_file(db, func.file(db))
        });
    (interfaces.is_empty() && superclass != object_type(db, view)).then_some(superclass)
}

/// The interface an anonymous class's creation names and implements, as
/// written, or `None` when the creation names a class.
pub(crate) fn anonymous_class_interface<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
) -> Option<Type<'db>> {
    match anonymous_clause_supertypes(db, tid, false)?
        .interfaces
        .as_slice()
    {
        [interface] => Some(*interface),
        _ => None,
    }
}

/// A Kotlin anonymous object's single exposed supertype. The implicit
/// top type does not compete with an explicitly implemented interface.
pub(crate) fn anonymous_declaration_supertype<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<Type<'db>> {
    let body = anonymous_supertypes(db, tid)?;
    if !body.complete {
        return None;
    }
    let top = implicit_superclass(db, view);
    match body.interfaces.as_slice() {
        [] => Some(body.superclass.unwrap_or(top)),
        [interface] if body.superclass.is_none_or(|class| class == top) => Some(*interface),
        _ => None,
    }
}

/// [`anonymous_clause_supertypes`] with a diamond's inferred arguments.
fn anonymous_supertypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<BodySupertypes<'db>> {
    anonymous_clause_supertypes(db, tid, true)
}

/// The supertypes of a `DeclOrigin::Anonymous` type — `None`
/// for any other origin (the ordinary `DeclProvider` path applies instead).
/// Like [`local_supertypes`], an anonymous class has no `DeclProvider` of its
/// own: it is a lowering-time record (`AnonymousClassInfo`) in its enclosing
/// function's `Body`, not a class-file member, so `type_decl` never resolved
/// its `extends`/`implements` clause at all — every anonymous-class
/// assignability check (`Thread t = new Thread() { ... };`) failed to find
/// `Thread` anywhere in the anonymous type's supertype chain, and resolving
/// only the clause's bare *name* (rather than the full `Type`, as this now
/// does — see [`local_supertypes`]'s own note) additionally lost any type
/// argument it named (`new WithMember<Access>() { ... }` read as raw
/// `WithMember`, not `WithMember<Access>`), which then made a same-arity
/// generic-method call passing the anonymous instance report a spurious
/// J10002 contradiction between it and any other argument that correctly
/// informed the same type parameter.
///
/// `base_type` names either a superclass (`new Thread() { ... }`) or a single
/// interface (`new Runnable() { ... }`) — Java anonymous classes can extend
/// one class *or* implement one interface, never both — disambiguated by the
/// resolved type's own `DeclKind`; a class implicitly extends `Object` too
/// (JLS §15.9.5).
///
/// A diamond's arguments are those the creating body's inference recorded
/// when `inferred` is set (ADR-0543), and unknown otherwise or when its
/// inference failed. Reading them makes the creating body's `inference` a
/// dependency, and that body may itself read this class's supertypes, a
/// cycle Salsa's fixpoint iteration settles from `inference`'s and
/// [`parameterized_supertypes`]'s initial values.
fn anonymous_clause_supertypes<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    inferred: bool,
) -> Option<BodySupertypes<'db>> {
    if !matches!(tid.origin(db), DeclOrigin::Anonymous { .. }) {
        return None;
    }
    let (func, anon_index) = vlie_hir::declaring_body(db, tid)?;
    let file = func.file(db);
    // The clause is read as its declaring file's compilation reads it.
    let view = ClassViewKey::of_file(db, file);
    let sf = db.lookup_file(file)?;
    let bwsm = vlie_hir::function_body(db, func);
    let info = bwsm.body.anonymous_classes.get(anon_index as usize)?;
    let fim = vlie_resolve::file_import_map(db, sf);
    let enclosing = lexically_enclosing_class(db, tid);
    let enclosing_ctx = enclosing.map(|e| (&[][..], e));
    let owner = enclosing.unwrap_or(tid);
    let local_lookup = |name: &str| -> Option<BodyTypeName<'db>> {
        header_scope_name(db, view, &fim, tid, name).map(SignatureTypeName::body_type_name)
    };
    let resolve_for_base = |tr: &vlie_def::TypeRef, target: TypeId<'db>| -> Type<'db> {
        resolve_written_args_for_base(
            db,
            &fim,
            tr,
            target,
            &[],
            owner,
            enclosing_ctx,
            Some(&local_lookup),
        )
    };
    // A qualified creation names a member class of the outer instance's
    // type (JLS 15.9.1), which the creating body records once it has typed
    // the outer instance; read as written, the name could find another class.
    if info.qualified {
        let recorded = inferred
            .then(|| crate::inference_cyclic(db, func).anonymous_supertype(anon_index))
            .flatten()
            .filter(|t| matches!(t.kind(db), TypeKind::Applied { .. }));
        let complete = recorded.is_some_and(|ty| !info.diamond || is_settled_diamond(db, view, ty));
        return Some(BodySupertypes {
            superclass: recorded.or_else(|| Some(implicit_superclass(db, view))),
            interfaces: Vec::new(),
            complete,
        });
    }
    let resolved_super = vlie_resolve::resolved_superclass(db, tid);
    let resolved_ifaces = vlie_resolve::resolved_interfaces(db, tid);
    if info.is_enum_constant_body() {
        return Some(BodySupertypes {
            superclass: resolved_super
                .map(|sup| applied_for_edge(db, view, sup, &[], &resolve_for_base)),
            interfaces: Vec::new(),
            complete: vlie_resolve::resolved_supertypes_complete(db, tid),
        });
    }
    let has_written_base = !(fim.language.is_kotlin()
        && matches!(info.base_type, vlie_def::TypeRef::Error)
        && info.other_supertypes.is_empty());
    let base_ty = has_written_base.then(|| {
        let base_ty = resolve_supertype_clause(
            db,
            &fim,
            &info.base_type,
            &[],
            owner,
            enclosing_ctx,
            Some(&local_lookup),
        );
        // A diamond's arguments are inferred (JLS 15.9.3) by the creating body;
        // until they are, or where that failed, each is unknown. Only a
        // recorded supertype without arguments is raw (JLS 4.8).
        match base_ty.kind(db) {
            TypeKind::Applied { base, args, outer }
                if info.diamond && args.is_empty() && own_type_param_count(db, view, *base) > 0 =>
            {
                let recorded = inferred
                    .then(|| crate::inference_cyclic(db, func).anonymous_supertype(anon_index))
                    .flatten()
                    .filter(
                        |t| matches!(t.kind(db), TypeKind::Applied { base: b, .. } if b == base),
                    );
                recorded.unwrap_or_else(|| {
                    unsettled_diamond(db, view, *base, *outer, base_ty.nullability(db))
                })
            }
            _ => base_ty,
        }
    });
    let other_resolved: Vec<(&vlie_def::TypeRef, Type<'db>)> = info
        .other_supertypes
        .iter()
        .map(|other| {
            (
                other,
                resolve_supertype_clause(
                    db,
                    &fim,
                    other,
                    &[],
                    owner,
                    enclosing_ctx,
                    Some(&local_lookup),
                ),
            )
        })
        .collect();
    if crate::qualified_anonymous::depends_on_qualified_anonymous(db, tid) {
        let base_applied = base_ty.filter(|t| matches!(t.kind(db), TypeKind::Applied { .. }));
        let mut other_applied: Vec<Type<'db>> = other_resolved
            .iter()
            .map(|(_, t)| *t)
            .filter(|t| matches!(t.kind(db), TypeKind::Applied { .. }))
            .collect();
        let diamond_settled =
            !info.diamond || base_applied.is_some_and(|ty| is_settled_diamond(db, view, ty));
        let complete = (!has_written_base || (base_applied.is_some() && diamond_settled))
            && other_applied.len() == info.other_supertypes.len();
        let (superclass, interfaces) = if let Some(bt) = base_applied {
            if !fim.language.is_kotlin()
                && matches!(bt.kind(db), TypeKind::Applied { base, .. } if is_interface_type(db, view, *base))
            {
                let mut ifaces = vec![bt];
                ifaces.append(&mut other_applied);
                (Some(implicit_superclass(db, view)), ifaces)
            } else {
                (Some(bt), other_applied)
            }
        } else if !has_written_base {
            (Some(implicit_superclass(db, view)), other_applied)
        } else {
            (None, other_applied)
        };
        return Some(BodySupertypes {
            superclass,
            interfaces,
            complete,
        });
    }
    let mut written: Vec<(&vlie_def::TypeRef, Type<'db>)> = base_ty
        .map(|ty| (&info.base_type, ty))
        .into_iter()
        .chain(other_resolved)
        .collect();
    // Anchor diamond supertype arguments if base_ty did not resolve via
    // `resolve_supertype_clause` (e.g. an imported or inherited nested base).
    let has_applied_written = written
        .iter()
        .any(|(_, t)| matches!(t.kind(db), TypeKind::Applied { .. }));
    if info.diamond
        && !has_applied_written
        && let Some(edge) = resolved_super
            .filter(|&sup| {
                !matches!(object_type(db, view).kind(db), TypeKind::Applied { base, .. } if base == &sup)
            })
            .or_else(|| resolved_ifaces.first().copied())
        && own_type_param_count(db, view, edge) > 0
    {
        let recorded = inferred
            .then(|| crate::inference_cyclic(db, func).anonymous_supertype(anon_index))
            .flatten()
            .filter(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == edge));
        written.push((
            &info.base_type,
            recorded.unwrap_or_else(|| {
                unsettled_diamond(db, view, edge, None, vlie_types::Nullability::NotNull)
            }),
        ));
    }
    let superclass =
        resolved_super.map(|sup| applied_for_edge(db, view, sup, &written, &resolve_for_base));
    let interfaces: Vec<Type<'db>> = resolved_ifaces
        .iter()
        .map(|&iface| applied_for_edge(db, view, iface, &written, &resolve_for_base))
        .collect();
    Some(BodySupertypes {
        superclass,
        interfaces,
        complete: vlie_resolve::resolved_supertypes_complete(db, tid),
    })
}

/// The supertypes the `extends` and `implements` clause of the local or
/// anonymous class `class`, applied to `args`, names, each with whether the
/// clause names it raw (JLS 4.8), or `None` for any other class. A Java
/// clause naming a generic class without arguments names it raw, as does an
/// anonymous class's diamond, `new Box<>(raw) {}`, that applies only by an
/// unchecked conversion (JLS 18.5.2.1).
fn local_or_anonymous_clauses<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    args: &[TypeArg<'db>],
) -> Option<Vec<(Type<'db>, bool)>> {
    let body = local_supertypes(db, class, args).or_else(|| anonymous_supertypes(db, class))?;
    let (DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. }) = class.origin(db)
    else {
        return None;
    };
    let names_raw = db
        .lookup_file(file)
        .is_some_and(|sf| sf.language(db) == vlie_common::Language::Java);
    let view = ClassViewKey::of_file(db, file);
    Some(
        body.types()
            .map(|ty| {
                let ty = if ty.nullability(db) == vlie_types::Nullability::NotNull {
                    ty
                } else {
                    ty.with_top_nullability(db, vlie_types::Nullability::NotNull)
                };
                let raw = names_raw
                    && matches!(ty.kind(db), TypeKind::Applied { base, args, .. }
                        if args.is_empty() && own_type_param_count(db, view, *base) > 0);
                (ty, raw)
            })
            .collect(),
    )
}

/// Whether `class` is generic in the sense raw types read it (JLS 4.8): it
/// declares type parameters, or it is an inner class of a class that does,
/// so its instances depend on the enclosing class's arguments too.
pub(crate) fn is_generic_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> bool {
    std::iter::successors(Some(class), |c| {
        vlie_def::enclosing_instance_class_in(db, view, *c)
    })
    .any(|c| !vlie_hir::class_type_params(db, view, c).is_empty())
}

/// Whether the class type `ty` is a raw type (JLS 4.8): a generic class
/// named without its type arguments, or an inner class whose enclosing type
/// is raw, as `Outer.Inner` is, whose enclosing type is the erased `Outer`
/// (see `erased_enclosing`). An inner class with no enclosing type has one
/// nobody set, not a raw one, so it is not raw.
pub fn is_raw_class_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, args, outer } = ty.kind(db) else {
        return false;
    };
    if args.is_empty() && !vlie_hir::class_type_params(db, view, *base).is_empty() {
        return true;
    }
    let Some(mut cur) = *outer else {
        return false;
    };
    let mut seen = FxHashSet::default();
    seen.insert(ty);
    while seen.insert(cur) {
        let TypeKind::Applied { base, args, outer } = cur.kind(db) else {
            return false;
        };
        if args.is_empty() && !vlie_hir::class_type_params(db, view, *base).is_empty() {
            return true;
        }
        let Some(enclosing) = *outer else {
            return false;
        };
        cur = enclosing;
    }
    false
}

/// How a class sees one of its proper supertypes, read along its own and its
/// supertypes' `extends` and `implements` clauses (JLS 8.1.4, 8.1.5, 9.1.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SupertypeView<'db> {
    /// A clause on the way names a generic supertype raw, so that supertype
    /// and every supertype above it are raw (JLS 4.8).
    Raw,
    /// The supertype's arguments, in terms of the arguments the class was
    /// applied to.
    Args(Box<[TypeArg<'db>]>),
}

/// How the class `class`, applied to `args`, sees its proper supertype
/// `target`, or `None` when no Java declaration's clauses lead from `class`
/// to `target`. This is the one walk that decides whether a member reached
/// through a supertype is a member of a raw type, and the arguments an
/// inherited member class takes from the class that inherits it.
pub(crate) fn supertype_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    args: &[TypeArg<'db>],
    target: TypeId<'db>,
) -> Option<SupertypeView<'db>> {
    let mut visited = FxHashSet::default();
    supertype_view_from(db, view, class, Some(args), target, &mut visited)
}

/// [`supertype_view`] from `class`, whose arguments are `args`, or `None`
/// once a clause on the way named a supertype raw.
fn supertype_view_from<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    args: Option<&[TypeArg<'db>]>,
    target: TypeId<'db>,
    visited: &mut FxHashSet<(TypeId<'db>, bool)>,
) -> Option<SupertypeView<'db>> {
    // Each class is walked once per rawness: an interface reached along two
    // paths, and a cyclic hierarchy javac rejects (JLS 8.1.4), which would
    // otherwise never end.
    if !visited.insert((class, args.is_none())) {
        return None;
    }
    // A local or anonymous class's clause is read from its body, resolved
    // whole: it names a generic class raw when it gives no arguments. An
    // anonymous class's diamond that isn't inferred gives unknown ones.
    if let Some(body) =
        local_supertypes(db, class, args.unwrap_or(&[])).or_else(|| anonymous_supertypes(db, class))
    {
        let names_raw = match class.origin_ref(db) {
            DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => db
                .lookup_file(*file)
                .is_some_and(|sf| sf.language(db) == vlie_common::Language::Java),
            _ => false,
        };
        return body.types().find_map(|sup| {
            let TypeKind::Applied {
                base,
                args: sup_args,
                ..
            } = sup.kind(db)
            else {
                return None;
            };
            let arity = own_type_param_count(db, view, *base);
            let raw_clause = names_raw && sup_args.is_empty() && arity > 0;
            let next = args.filter(|_| !raw_clause).map(|_| sup_args.clone());
            if *base == target {
                return Some(match next {
                    Some(args) => SupertypeView::Args(args),
                    None => SupertypeView::Raw,
                });
            }
            supertype_view_from(db, view, *base, next.as_deref(), target, visited)
        });
    }
    if !matches!(
        class.origin_ref(db),
        DeclOrigin::Source(_) | DeclOrigin::Bytecode
    ) && !vlie_def::is_kotlin_builtin(class.fqn_ref(db))
    {
        return None;
    }
    let decl = type_decl_in(db, view, class);
    let java_raw_clauses = matches!(
        class.origin_ref(db),
        DeclOrigin::Source(_) | DeclOrigin::Bytecode
    ) && names_java_raw_types(db, class);
    vlie_resolve::direct_supertypes_in(db, view, class)
        .iter()
        .find_map(|sup| {
            let next: Option<Box<[TypeArg<'db>]>> = args.and_then(|args| {
                let clause = decl.supertype_type_args(db, sup);
                if java_raw_clauses
                    && clause.is_empty()
                    && !vlie_hir::class_type_params(db, view, sup).is_empty()
                {
                    None
                } else {
                    Some(
                        clause
                            .iter()
                            .map(|a| type_arg_from_supertype_arg(db, view, None, args, a))
                            .collect(),
                    )
                }
            });
            if sup == target {
                return Some(match next {
                    Some(args) => SupertypeView::Args(args),
                    None => SupertypeView::Raw,
                });
            }
            supertype_view_from(db, view, sup, next.as_deref(), target, visited)
        })
}

/// The number of type parameters `class` declares, a local class's included
/// (see [`vlie_hir::class_type_params`]).
fn own_type_param_count<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> usize {
    vlie_hir::class_type_params(db, view, class).len()
}

/// The class whose body immediately contains the declaration of `class`
/// (JLS 8.1.3, 6.3): a member class's declaring class, a member class of a
/// local or anonymous class that class, and for a local or anonymous class
/// in a method body the class declaring that method, which may be local or
/// anonymous itself.
pub fn lexically_enclosing_class<'db>(db: &'db dyn Db, class: TypeId<'db>) -> Option<TypeId<'db>> {
    if !vlie_hir::is_local_or_anonymous(db, class) {
        return vlie_def::enclosing_class_type_id(db, class);
    }
    let (func, index) = vlie_hir::declaring_body(db, class)?;
    if matches!(class.origin(db), DeclOrigin::Local { .. }) {
        let body = &vlie_hir::function_body(db, func).body;
        let info = body.local_classes.get(index as usize)?;
        if let Some(parent) = info.parent_local_index {
            return vlie_hir::local_class_type_id(db, body, func, parent);
        }
        if let Some(anon_index) = info.parent_anonymous_index {
            return Some(vlie_hir::anonymous_class_type_id(db, func, anon_index));
        }
    }
    inner_class_of(db, func).or_else(|| {
        let item_loc = func.item_loc(db)?;
        enclosing_class_tid(db, func.file(db), item_loc.top_level, &item_loc.nesting)
    })
}

/// `java.lang.Object`, as a bare `Applied` type — the implicit supertype a
/// local or anonymous class with no resolvable superclass still has (JLS
/// §8.1.4/§15.9.5). Falls back to `Type::new_error` in the (practically
/// unreachable) case where `java.lang.Object` itself cannot be found.
pub(crate) fn object_type<'db>(db: &'db dyn Db, view: vlie_def::ClassViewKey<'db>) -> Type<'db> {
    match vlie_def::resolve_type_id_in_view(db, view, "java.lang", "Object") {
        Some(tid) => Type::new(
            db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        ),
        None => Type::new_error(db),
    }
}

/// Build one substituted `TypeArg` from a resolved `SupertypeTypeArg`,
/// recursing through a `Concrete` argument's own nested arguments — a
/// concrete type in an extends/implements clause can itself be parameterized
/// (`implements Callable<List<StubEvent>>`), and its nested arguments can
/// still reference the current declaration's own type parameter
/// (`class Foo<T> extends Bar<List<T>>`), so both `Concrete` and
/// `OwnTypeParam` may appear at any depth.
///
/// A `Concrete` type no Kotlin clause states the nullness of is built
/// `Unknown`-nullability, matching the same
/// unannotated-Java-reference default `resolve_type_ref_impl` gives an
/// ordinary type reference — not `NotNull`: an invariant type-argument
/// comparison checks the *whole* nested `Type` for equality, nullability
/// included, so a `NotNull` built here would never structurally match a
/// same-named `Unknown` type built through the ordinary path (e.g. a
/// declared `Future<List<StubEvent>>` return type compared against one
/// derived from a `Callable<List<StubEvent>>` supertype clause).
///
/// `class`, when given, is the class whose clause names `arg`, applied to
/// `current_args`. A `Concrete` inner class then takes the enclosing type
/// its reference writes, read as the qualifier of a qualified name is, or
/// else the one `class`'s body gives its simple name, `class`'s own
/// parameters replaced by `current_args`, so a raw `Holder.Inner` has the
/// erased `Holder` and a bare `Inner` in `Holder<M>`'s clause has
/// `Holder<M>`. [`supertype_view`] passes none and builds no enclosing type,
/// because the one a simple name takes is read through that same view of
/// `class`'s supertypes, which would never finish.
fn type_arg_from_supertype_arg<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: Option<TypeId<'db>>,
    current_args: &[TypeArg<'db>],
    arg: &vlie_def::SupertypeTypeArg<'db>,
) -> TypeArg<'db> {
    match arg {
        // A type without arguments has none to forward, so where rawness
        // doesn't erase them the supertypes' arguments are unknown rather
        // than `?`: a `LinkedHashMap` so built is a `Map` of unknown
        // arguments, which a `Map<String, Object>` takes by unchecked
        // conversion.
        vlie_def::SupertypeTypeArg::OwnTypeParam(idx) => current_args
            .get(*idx as usize)
            .cloned()
            .unwrap_or_else(|| TypeArg::Invariant(Type::new_error(db))),
        vlie_def::SupertypeTypeArg::Concrete(tid, nested, written_enclosing) => {
            let args: Box<[TypeArg<'db>]> = nested
                .iter()
                .map(|a| type_arg_from_supertype_arg(db, view, class, current_args, a))
                .collect();
            let outer = class.and_then(|class| match written_enclosing.as_deref() {
                Some(qualifier) => {
                    match type_arg_from_supertype_arg(
                        db,
                        view,
                        Some(class),
                        current_args,
                        qualifier,
                    ) {
                        TypeArg::Invariant(qualifier)
                            if matches!(qualifier.kind(db), TypeKind::Applied { .. }) =>
                        {
                            crate::context::enclosing_type_of(
                                db,
                                view,
                                *tid,
                                Some(qualifier),
                                Some(class),
                            )
                        }
                        _ => None,
                    }
                }
                None => {
                    crate::context::enclosing_type_of(db, view, *tid, None, Some(class)).map(|o| {
                        crate::context::substitute_owner_type_params(
                            db,
                            class,
                            o,
                            &crate::context::type_args_as_types(db, class, current_args),
                            None,
                        )
                    })
                }
            });
            let ty = Type::new(
                db,
                TypeKind::Applied {
                    base: *tid,
                    args,
                    outer,
                },
                vlie_types::Nullability::Unknown,
            );
            TypeArg::Invariant(crate::platform_reading::canonicalize_type_in_view(
                db, view, ty,
            ))
        }
        // Left as the enclosing class's parameter, which reading the
        // supertype through the subclass's enclosing type then replaces.
        vlie_def::SupertypeTypeArg::EnclosingTypeParam { owner, index } => {
            TypeArg::Invariant(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: *owner,
                    index: *index,
                },
                vlie_types::Nullability::NotNull,
            ))
        }
        vlie_def::SupertypeTypeArg::Array(element) => {
            let element = match element.as_ref() {
                vlie_def::SupertypeTypeArg::Primitive(p) => crate::context::primitive_type(db, *p),
                // An unknown element leaves the whole array unknown.
                other => match type_arg_from_supertype_arg(db, view, class, current_args, other) {
                    TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Error) => {
                        return TypeArg::Invariant(t);
                    }
                    TypeArg::Invariant(t) => t,
                    _ => return TypeArg::Star,
                },
            };
            let ty = Type::new(
                db,
                TypeKind::Array(element),
                vlie_types::Nullability::Unknown,
            );
            TypeArg::Invariant(crate::platform_reading::canonicalize_type_in_view(
                db, view, ty,
            ))
        }
        vlie_def::SupertypeTypeArg::Extends(bound) | vlie_def::SupertypeTypeArg::Super(bound) => {
            // An unknown bound leaves the argument unknown, and a bound that is
            // itself a wildcard says nothing beyond `?`.
            let bound_ty = match type_arg_from_supertype_arg(db, view, class, current_args, bound) {
                TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Error) => {
                    return TypeArg::Invariant(t);
                }
                TypeArg::Invariant(t) => t,
                _ => return TypeArg::Star,
            };
            if matches!(arg, vlie_def::SupertypeTypeArg::Extends(_)) {
                TypeArg::Covariant(bound_ty)
            } else {
                TypeArg::Contravariant(bound_ty)
            }
        }
        vlie_def::SupertypeTypeArg::Stated { nullable, ty } => {
            // A type parameter's argument keeps its own nullness unless the
            // clause adds `null` to it.
            let stated = |t: Type<'db>| match t.kind(db) {
                TypeKind::Error
                | TypeKind::Primitive(_)
                | TypeKind::Unit
                | TypeKind::IntegerLiteral(_) => t,
                kind if *nullable => Type::new(db, kind.clone(), vlie_types::Nullability::Nullable),
                kind => Type::new(db, kind.clone(), vlie_types::Nullability::NotNull),
            };
            match type_arg_from_supertype_arg(db, view, class, current_args, ty) {
                TypeArg::Invariant(t) => TypeArg::Invariant(stated(t)),
                TypeArg::Covariant(t) => TypeArg::Covariant(stated(t)),
                TypeArg::Contravariant(t) => TypeArg::Contravariant(stated(t)),
                other => other,
            }
        }
        vlie_def::SupertypeTypeArg::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            let resolve_part =
                |part: &vlie_def::SupertypeTypeArg<'db>| match type_arg_from_supertype_arg(
                    db,
                    view,
                    class,
                    current_args,
                    part,
                ) {
                    TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => t,
                    TypeArg::Star => Type::new_error(db),
                };
            let receiver_ty = receiver.as_deref().map(resolve_part);
            let param_tys: Box<[Type<'db>]> = params.iter().map(resolve_part).collect();
            let ret_ty = resolve_part(ret);
            if view.source_view() != vlie_def::SourceView::Declared {
                let arity =
                    usize::from(receiver_ty.is_some()) + param_tys.len() + usize::from(*suspend);
                let fn_name = format!("Function{arity}");
                if let Some(fn_tid) =
                    vlie_def::resolve_type_id_in_view(db, view, "kotlin.jvm.functions", &fn_name)
                {
                    let mut jvm_args: Vec<TypeArg<'db>> = receiver_ty
                        .into_iter()
                        .chain(param_tys.iter().copied())
                        .map(TypeArg::Contravariant)
                        .collect();
                    if *suspend {
                        let cont = vlie_def::resolve_type_id_in_view(
                            db,
                            view,
                            "kotlin.coroutines",
                            "Continuation",
                        )
                        .map(|cont_tid| {
                            Type::new(
                                db,
                                TypeKind::Applied {
                                    base: cont_tid,
                                    args: Box::new([TypeArg::Contravariant(ret_ty)]),
                                    outer: None,
                                },
                                vlie_types::Nullability::Unknown,
                            )
                        })
                        .unwrap_or_else(|| Type::new_error(db));
                        let object =
                            vlie_def::resolve_type_id_in_view(db, view, "java.lang", "Object")
                                .map(|obj_tid| {
                                    Type::new(
                                        db,
                                        TypeKind::Applied {
                                            base: obj_tid,
                                            args: Box::new([]),
                                            outer: None,
                                        },
                                        vlie_types::Nullability::Unknown,
                                    )
                                })
                                .unwrap_or_else(|| Type::new_error(db));
                        jvm_args.push(TypeArg::Contravariant(cont));
                        jvm_args.push(TypeArg::Covariant(object));
                    } else {
                        jvm_args.push(TypeArg::Covariant(ret_ty));
                    }
                    return TypeArg::Invariant(Type::new(
                        db,
                        TypeKind::Applied {
                            base: fn_tid,
                            args: jvm_args.into_boxed_slice(),
                            outer: None,
                        },
                        vlie_types::Nullability::Unknown,
                    ));
                }
            }
            TypeArg::Invariant(Type::new(
                db,
                TypeKind::Function {
                    receiver: receiver_ty,
                    params: param_tys,
                    ret: ret_ty,
                    suspend: *suspend,
                },
                vlie_types::Nullability::Unknown,
            ))
        }
        vlie_def::SupertypeTypeArg::Wildcard => TypeArg::Star,
        // A type the provider couldn't resolve is one unknown type, which every
        // argument check accepts, unlike a `?`, which meets no invariant
        // argument (JLS 4.10.2). A primitive is never a type argument itself,
        // only an array's element, which the arm above reads.
        vlie_def::SupertypeTypeArg::Primitive(_) | vlie_def::SupertypeTypeArg::Unresolved => {
            TypeArg::Invariant(Type::new_error(db))
        }
    }
}

/// JLS §4.10.2 / §5.1.10: when projecting `current_base<current_args>` to a
/// supertype, an unbounded wildcard `?` (`TypeArg::Star`) standing for a type
/// parameter `i` whose declared bound on `current_base` is narrower than
/// `Object` (such as an F-bound `C extends Cocartesian<?, ?, C>`) carries that
/// bound (`? extends Cocartesian<?, ?, ?>`). Without refining `Star` before
/// supertype substitution, `Cocartesian<?, ?, ?>` projects to
/// `Profunctor<?, ?, ?>`, discarding `C`'s tighter bound. A Kotlin star
/// projection reads the same way, as `out` the parameter's bound.
///
/// A bound that still names one of `current_base`'s parameters once the
/// arguments are substituted, `B extends A` in `X<A, B>` read as `X<?, ?>`,
/// leaves the `?` as it is, because that parameter is out of scope in the
/// supertype the walk builds.
fn refine_star_args_with_declared_bounds<'a, 'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    current_base: TypeId<'db>,
    current_args: &'a [TypeArg<'db>],
) -> std::borrow::Cow<'a, [TypeArg<'db>]> {
    if !current_args.iter().any(|a| matches!(a, TypeArg::Star)) {
        return std::borrow::Cow::Borrowed(current_args);
    }
    let mut refined: Option<Vec<TypeArg<'db>>> = None;
    for (i, arg) in current_args.iter().enumerate() {
        if !matches!(arg, TypeArg::Star) {
            continue;
        }
        let Ok(param_index) = u16::try_from(i) else {
            continue;
        };
        let bounds: Vec<Type<'db>> =
            crate::declared_bounds::declared_bound_types(db, view, current_base, param_index)
                .unwrap_or_default()
                .into_iter()
                .filter(|b| {
                    !matches!(b.kind(db), TypeKind::Error)
                        && !b.is_bare(db, vlie_salsa::WellKnownType::JavaLangObject)
                })
                .collect();
        if bounds.is_empty() {
            continue;
        }
        let substituted: Vec<Type<'db>> = bounds
            .into_iter()
            .map(|b| subst_type_args_for_star_bound(db, b, current_base, current_args))
            .collect();
        if substituted
            .iter()
            .any(|b| b.mentions_type_param_of(db, current_base))
        {
            continue;
        }
        let bound_ty = match substituted.len() {
            1 => substituted[0],
            _ => Type::new(
                db,
                TypeKind::Intersection(substituted.into_boxed_slice()),
                vlie_types::Nullability::Unknown,
            ),
        };
        let vec = refined.get_or_insert_with(|| current_args.to_vec());
        vec[i] = TypeArg::Covariant(bound_ty);
    }
    match refined {
        Some(v) => std::borrow::Cow::Owned(v),
        None => std::borrow::Cow::Borrowed(current_args),
    }
}

/// Depth cap for [`subst_type_args_for_star_bound`] so deeply nested bounds
/// cannot overflow the stack.
const MAX_STAR_BOUND_DEPTH: usize = 64;

/// `ty`, a declared bound of one of `owner`'s type parameters, with each of
/// `owner`'s parameters it names replaced by its argument in
/// `current_args`. A parameter in an argument position whose argument is a
/// wildcard the position can't carry becomes `?`; one standing alone, or
/// as an array's element, whose argument is `?` or `? super` stays the
/// parameter, which the caller reads as a bound it can't use.
fn subst_type_args_for_star_bound<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    owner: TypeId<'db>,
    current_args: &[TypeArg<'db>],
) -> Type<'db> {
    subst_type_args_for_star_bound_inner(db, ty, owner, current_args, 0)
}

fn subst_type_args_for_star_bound_inner<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    owner: TypeId<'db>,
    current_args: &[TypeArg<'db>],
    depth: usize,
) -> Type<'db> {
    if depth >= MAX_STAR_BOUND_DEPTH || !ty.has_type_param(db) {
        return ty;
    }
    let next_depth = depth + 1;
    match ty.kind(db) {
        TypeKind::TypeParam {
            owner: tp_owner,
            index,
        } if *tp_owner == owner => match current_args.get(*index as usize) {
            Some(TypeArg::Invariant(t) | TypeArg::Covariant(t)) => *t,
            _ => ty,
        },
        TypeKind::Applied { base, args, outer } => {
            let new_args: Box<[TypeArg<'db>]> = args
                .iter()
                .map(|a| match a {
                    TypeArg::Invariant(t) => match t.kind(db) {
                        TypeKind::TypeParam {
                            owner: tp_owner,
                            index,
                        } if *tp_owner == owner => current_args
                            .get(*index as usize)
                            .cloned()
                            .unwrap_or(TypeArg::Star),
                        _ => TypeArg::Invariant(subst_type_args_for_star_bound_inner(
                            db,
                            *t,
                            owner,
                            current_args,
                            next_depth,
                        )),
                    },
                    TypeArg::Covariant(t) => match t.kind(db) {
                        TypeKind::TypeParam {
                            owner: tp_owner,
                            index,
                        } if *tp_owner == owner => match current_args.get(*index as usize) {
                            Some(TypeArg::Invariant(inner) | TypeArg::Covariant(inner)) => {
                                TypeArg::Covariant(*inner)
                            }
                            _ => TypeArg::Star,
                        },
                        _ => TypeArg::Covariant(subst_type_args_for_star_bound_inner(
                            db,
                            *t,
                            owner,
                            current_args,
                            next_depth,
                        )),
                    },
                    TypeArg::Contravariant(t) => match t.kind(db) {
                        TypeKind::TypeParam {
                            owner: tp_owner,
                            index,
                        } if *tp_owner == owner => match current_args.get(*index as usize) {
                            Some(TypeArg::Invariant(inner) | TypeArg::Contravariant(inner)) => {
                                TypeArg::Contravariant(*inner)
                            }
                            _ => TypeArg::Star,
                        },
                        _ => TypeArg::Contravariant(subst_type_args_for_star_bound_inner(
                            db,
                            *t,
                            owner,
                            current_args,
                            next_depth,
                        )),
                    },
                    TypeArg::Star => TypeArg::Star,
                })
                .collect();
            let new_outer = outer.map(|o| {
                subst_type_args_for_star_bound_inner(db, o, owner, current_args, next_depth)
            });
            Type::new(
                db,
                TypeKind::Applied {
                    base: *base,
                    args: new_args,
                    outer: new_outer,
                },
                ty.nullability(db),
            )
        }
        TypeKind::Array(elem) => Type::new(
            db,
            TypeKind::Array(subst_type_args_for_star_bound_inner(
                db,
                *elem,
                owner,
                current_args,
                next_depth,
            )),
            ty.nullability(db),
        ),
        TypeKind::Intersection(parts) => Type::new(
            db,
            TypeKind::Intersection(
                parts
                    .iter()
                    .map(|p| {
                        subst_type_args_for_star_bound_inner(
                            db,
                            *p,
                            owner,
                            current_args,
                            next_depth,
                        )
                    })
                    .collect(),
            ),
            ty.nullability(db),
        ),
        _ => ty,
    }
}

/// Build an `Applied` type for a supertype with type args substituted.
///
/// Prefers `current_base`'s own `DeclProvider::supertype_type_args` — the
/// actual type arguments named in its extends/implements clause, which may
/// be a concrete or self-referencing type rather than one of its own type
/// parameters (`class Foo$Builder extends Bar$Builder<Foo$Builder, Foo>`,
/// where `Foo$Builder` has no type parameters of its own at all). Falls back
/// to positional substitution — the Nth type param of the supertype maps to
/// the Nth type arg of the current type — only when that returns nothing
/// (a `DeclProvider` that hasn't implemented it, e.g. the Kotlin-builtin and
/// error providers); positional substitution is correct only for the
/// `class Foo<T> extends Bar<T>` shape where the subclass merely forwards
/// its own parameters unchanged.
///
/// An inner class's supertype is also read through `current_outer`, the
/// enclosing type of the `current_base` being walked. A supertype that is an
/// inner class named inside its enclosing class's body takes that class, with
/// its own parameters, as its enclosing type, and an argument naming an
/// enclosing class's parameter is that parameter; reading both through
/// `current_base`'s arguments and `current_outer` makes `Outer<String>.Sub`'s
/// `Inner<T>` the type `Outer<String>.Inner<String>`.
///
/// `current_raw` says `current_base` is raw (JLS 4.8), as is a non-static
/// member type whose enclosing type is raw. A raw type's supertypes are the
/// erasures of its class's supertypes (JLS 4.8), and so is a supertype a Java
/// or class-file clause names without arguments, `extends ArrayList`: each
/// comes back with no arguments. A reader that erases none (see
/// [`erases_raw_supertypes`]) keeps the arguments a raw type's clause states
/// without its type variables. The flag returned beside the supertype says
/// whether its own supertypes are erased too: always to a Java reader,
/// otherwise when it is raw itself, being generic.
fn build_applied_with_substitution<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    current_base: TypeId<'db>,
    super_type_id: TypeId<'db>,
    current_args: &[TypeArg<'db>],
    current_outer: Option<Type<'db>>,
    current_raw: bool,
) -> Option<(Type<'db>, bool)> {
    let current_decl = type_decl_in(db, view, current_base);
    let raw_args = current_decl.supertype_type_args(db, super_type_id);

    // A source or class-file declaration reports every argument its clause
    // names, so none means a raw supertype (JLS 4.8), `implements Callable`.
    // An argument nothing else supplies, as for an anonymous class whose
    // supertype is a diamond or a Kotlin clause the provider left without
    // arguments, is unknown rather than `?`: a `Callable` is a
    // `Callable<List<String>>` by unchecked conversion.
    let clause_without_args = raw_args.is_empty()
        && matches!(
            current_base.origin_ref(db),
            DeclOrigin::Source(_) | DeclOrigin::Bytecode
        );
    let super_generic = !vlie_hir::class_type_params(db, view, super_type_id).is_empty();
    let make_raw = || {
        let ty = Type::new(
            db,
            TypeKind::Applied {
                base: super_type_id,
                args: Box::new([]),
                outer: erased_enclosing(db, view, super_type_id),
            },
            vlie_types::Nullability::NotNull,
        );
        Some((ty, super_generic || erases_raw_supertypes(view)))
    };
    let definitely_raw = (current_raw && erases_raw_supertypes(view))
        || has_raw_enclosing(db, view, current_outer)
        || (clause_without_args && super_generic && names_java_raw_types(db, current_base));
    if definitely_raw || (current_raw && raw_args.is_empty()) {
        return make_raw();
    }

    let effective_args =
        refine_star_args_with_declared_bounds(db, view, current_base, current_args);
    let substituted_args: Vec<TypeArg<'db>> = if !raw_args.is_empty() {
        let clause_args: Vec<TypeArg<'db>> = raw_args
            .iter()
            .map(|arg| {
                type_arg_from_supertype_arg(db, view, Some(current_base), &effective_args, arg)
            })
            .collect();
        // A raw type supplies no argument for its own type variables, so a
        // clause argument that names one is unknown. Only such an argument
        // keeps the supertype from being a parameterization where rawness
        // erases none.
        if current_raw
            && clause_args
                .iter()
                .any(|arg| arg.inner().is_some_and(|ty| ty.has_error(db)))
        {
            return make_raw();
        }
        clause_args
    } else {
        vlie_hir::class_type_params(db, view, super_type_id)
            .iter()
            .enumerate()
            .map(|(pos, _)| match effective_args.get(pos) {
                Some(arg) if !clause_without_args => arg.clone(),
                _ => TypeArg::Invariant(Type::new_error(db)),
            })
            .collect()
    };

    // The clause names the supertype from inside `current_base`, so an inner
    // class supertype's enclosing class is the one its written qualifier
    // gives, `Out<Long>` for `extends Out<Long>.A`, or else appears with its
    // own parameters, and `current_base`'s own among them come from
    // `current_args`.
    let outer = qualified_clause_outer(db, view, current_base, super_type_id)
        .unwrap_or_else(|| {
            crate::context::enclosing_type_of(db, view, super_type_id, None, Some(current_base))
        })
        .map(|o| {
            crate::context::substitute_owner_type_params(
                db,
                current_base,
                o,
                &crate::context::type_args_as_types(db, current_base, current_args),
                None,
            )
        });
    let kind = TypeKind::Applied {
        base: super_type_id,
        args: substituted_args.into_boxed_slice(),
        outer,
    };
    // The resulting nullability mirrors the current type's nullability.
    // In practice, supertypes are almost always NotNull.
    let ty = Type::new(db, kind, vlie_types::Nullability::NotNull);
    Some((
        crate::context::substitute_enclosing(db, current_outer, ty),
        false,
    ))
}

/// Whether `view` reads every supertype of a raw type as erased (JLS 4.8), one
/// it reaches through a class without type parameters included, as javac's
/// `Types.supertype` does (`hasErasedSupertypes`). Kotlin has no raw type: to
/// it, a Java `Fixed extends Scale<String>` is a `Scale<String!>` below any
/// raw subclass.
fn erases_raw_supertypes(view: ClassViewKey<'_>) -> bool {
    !crate::kotlin_view::is_kotlin(view)
}

/// Whether `class`'s clauses name Java types, where a generic class named
/// without arguments is raw (JLS 4.8): a Java source or a class file. A
/// Kotlin type has no raw form.
fn names_java_raw_types(db: &dyn Db, class: TypeId<'_>) -> bool {
    match class.origin_ref(db) {
        DeclOrigin::Source(file) => db
            .lookup_file(*file)
            .is_some_and(|sf| sf.language(db) == vlie_common::Language::Java),
        DeclOrigin::Bytecode => true,
        _ => false,
    }
}

/// Whether some level of `outer`, an inner class's enclosing type, is a
/// generic class with no arguments, which makes the inner class raw (JLS
/// 4.8): `Outer.Inner` for `class Outer<T> { class Inner {} }`.
fn has_raw_enclosing<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    outer: Option<Type<'db>>,
) -> bool {
    outer.is_some_and(|o| is_raw_class_type(db, view, o))
}

/// The enclosing type of the class `class` in its erasure (JLS 4.6): its
/// enclosing instance class without arguments, read through that class's own
/// erased enclosing type, or `None` when `class` has no enclosing instance
/// class or no level of the chain is generic. This is the one form a raw
/// enclosing type takes, so `Outer.Inner` for `class Outer<T> { class Inner
/// {} }` is `Inner` with the enclosing type `Outer`, raw, however it was
/// written.
pub(crate) fn erased_enclosing<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Option<Type<'db>> {
    let enclosing = vlie_def::enclosing_instance_class_in(db, view, class)?;
    let outer = erased_enclosing(db, view, enclosing);
    if outer.is_none() && type_decl_in(db, view, enclosing).type_params(db).is_empty() {
        return None;
    }
    Some(Type::new(
        db,
        TypeKind::Applied {
            base: enclosing,
            args: Box::new([]),
            outer,
        },
        vlie_types::Nullability::NotNull,
    ))
}

/// The erasure of the class `class` (JLS 4.6): the class without arguments,
/// with its enclosing type erased too (see [`erased_enclosing`]).
pub(crate) fn erased_class_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    nullability: vlie_types::Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: Box::new([]),
            outer: erased_enclosing(db, view, class),
        },
        nullability,
    )
}

/// The enclosing type the class `class` gives its inner supertype `sup` when
/// its `extends` or `implements` clause writes `sup` qualified, as `extends
/// Out<Long>.A` does: the type the clause resolves to in a source class's
/// scope carries it, and a class file's `Signature` writes each enclosing
/// class's arguments, `LOut<Ljava/lang/Long;>.A;`. `None` when no such
/// clause names `sup`, so the caller reads the simple name from the scope.
fn qualified_clause_outer<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    sup: TypeId<'db>,
) -> Option<Option<Type<'db>>> {
    let enclosing = vlie_def::enclosing_instance_class_in(db, view, sup)?;
    let file = match class.origin(db) {
        DeclOrigin::Source(file) => file,
        DeclOrigin::Bytecode => {
            let levels = type_decl_in(db, view, class).supertype_enclosing_type_args(db, sup);
            if levels.is_empty() {
                return None;
            }
            let own: Vec<TypeArg<'db>> = (0..vlie_hir::class_type_params(db, view, class).len())
                .filter_map(|index| {
                    let index = u16::try_from(index).ok()?;
                    Some(TypeArg::Invariant(Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner: class,
                            index,
                        },
                        vlie_types::Nullability::NotNull,
                    )))
                })
                .collect();
            return Some(signature_outer(db, view, enclosing, &levels, &own));
        }
        _ => return None,
    };
    let sup_name = sup.fqn(db).class_path.last()?.clone();
    let sf = db.lookup_file(file)?;
    let tree = vlie_def::declarations_in(db, view, sf);
    let item = vlie_def::class_item_for_fqn(tree, &class.fqn(db))?;
    item.superclass
        .iter()
        .chain(item.interfaces.iter())
        .filter(|r| {
            matches!(r.unannotated(), vlie_def::TypeRef::Named { qualifier, name, .. }
                if !qualifier.is_empty() && name.as_str() == sup_name.as_str())
        })
        .find_map(|r| {
            let fim = vlie_resolve::file_import_map(db, sf);
            let ty = crate::context::resolve_type_ref_with_owner(db, &fim, r, Some(class));
            let ty = crate::context::canonicalize_type_in_view(db, view, ty);
            match ty.kind(db) {
                TypeKind::Applied { base, outer, .. } if *base == sup => Some(*outer),
                _ => None,
            }
        })
}

/// The enclosing type `class` has where a class file's supertype
/// `Signature` gives `levels`, the arguments of `class` and then of each
/// class enclosing it in turn, each read in terms of `own`, the declaring
/// class's own type parameters. `None` when no level carries arguments, as
/// [`crate::context::enclosing_type_of`] gives a non-generic enclosing class.
fn signature_outer<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    levels: &[Arc<[vlie_def::SupertypeTypeArg<'db>]>],
    own: &[TypeArg<'db>],
) -> Option<Type<'db>> {
    let (args, rest) = levels.split_first()?;
    let outer = vlie_def::enclosing_instance_class_in(db, view, class)
        .and_then(|enclosing| signature_outer(db, view, enclosing, rest, own));
    if args.is_empty() && outer.is_none() {
        return None;
    }
    Some(Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: args
                .iter()
                .map(|a| type_arg_from_supertype_arg(db, view, None, own, a))
                .collect(),
            outer,
        },
        vlie_types::Nullability::NotNull,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    /// A class file `name` extending `superclass`, both internal names, at
    /// version 52, with no members.
    fn class_file(name: &str, superclass: &str) -> Vec<u8> {
        let utf8 = |s: &str| {
            let mut e = vec![1];
            e.extend((s.len() as u16).to_be_bytes());
            e.extend(s.as_bytes());
            e
        };
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 52];
        out.extend(5u16.to_be_bytes());
        for entry in [utf8(name), vec![7, 0, 1], utf8(superclass), vec![7, 0, 3]] {
            out.extend(entry);
        }
        out.extend(0x0021u16.to_be_bytes());
        out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0]);
        out
    }

    /// A class directory holding `classes`, each an internal name and its
    /// bytes, as a classpath entry.
    fn class_directory(tag: &str, classes: &[(&str, Vec<u8>)]) -> vlie_salsa::JarEntry {
        let dir = std::env::temp_dir().join(format!("vlie-views-{}-{tag}", std::process::id()));
        for (name, bytes) in classes {
            let path = dir.join(format!("{name}.class"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        let mut hash = [0u8; 16];
        hash[..tag.len().min(16)].copy_from_slice(&tag.as_bytes()[..tag.len().min(16)]);
        hash[15] = std::process::id() as u8;
        vlie_salsa::JarEntry::new(dir, hash)
    }

    #[test]
    fn jls_lub_orders_intersection_parts_in_the_compilation_view() {
        use std::collections::BTreeMap;
        let interface = |name| {
            let mut bytes = class_file(name, "java/lang/Object");
            let flags = bytes.len() - 14;
            bytes[flags..flags + 2].copy_from_slice(&0x0601u16.to_be_bytes());
            bytes
        };
        let first = class_directory(
            "lub-kind-first",
            &[("lib/A", interface("lib/A")), ("lib/Z", interface("lib/Z"))],
        );
        let second = class_directory(
            "lub-kind-second",
            &[("lib/Z", class_file("lib/Z", "java/lang/Object"))],
        );
        let (id, compilation) = reading(":lub", &[&second.path, &first.path]);
        let mut db = TestDb::new();
        let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), Arc::from([first, second]));
        db.db_mut().set_classpath(classpath);
        let (_, file) = db.add_java("package p; class One extends lib.Z implements lib.A {} class Two extends lib.Z implements lib.A {}");
        db.seal_workspace();
        let input = vlie_salsa::FileCompilations::new(
            db.db(),
            BTreeMap::from([(file, id.clone())]),
            BTreeMap::from([(id, compilation)]),
        );
        db.db_mut().set_file_compilations(input);
        let db = db.db();
        let view = ClassViewKey::of_file(db, file);
        let class = |package, name| {
            let base = vlie_def::resolve_type_id_in_view(db, view, package, name).unwrap();
            erased_class_type(db, view, base, vlie_types::Nullability::NotNull)
        };
        let (a, z) = (class("lib", "A"), class("lib", "Z"));
        let TypeKind::Applied { base, .. } = z.kind(db) else {
            panic!("expected a class")
        };
        assert_eq!(
            vlie_def::type_decl(db, *base).kind(db),
            vlie_def::DeclKind::Interface
        );
        assert_eq!(
            vlie_def::type_decl_in(db, view, *base).kind(db),
            vlie_def::DeclKind::Class
        );
        let mut checker = crate::SubtypeChecker::new(db, view);
        let operands = [class("p", "One"), class("p", "Two")];
        let lub = checker.jls_lub(&operands);
        assert_eq!(lub.kind(db), &TypeKind::Intersection(Box::new([z, a])));
    }

    /// ADR-0620: a library class two archives hold with different
    /// superclasses is one type, and each compilation walks the supertypes
    /// of the copy it reads, in the subtype checker as in the supertype
    /// chain, while a class one archive holds is walked once for all.
    #[test]
    fn each_compilation_walks_the_supertypes_of_its_own_copy() {
        use std::collections::BTreeMap;
        let first = class_directory(
            "first",
            &[
                ("lib/Base", class_file("lib/Base", "lib/X")),
                ("lib/X", class_file("lib/X", "java/lang/Object")),
                ("lib/Y", class_file("lib/Y", "java/lang/Object")),
            ],
        );
        let second = class_directory("second", &[("lib/Base", class_file("lib/Base", "lib/Y"))]);
        let (first_path, second_path) = (first.path.clone(), second.path.clone());
        let mut db = TestDb::new();
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![first, second]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
        db.db_mut().set_classpath(classpath);
        let (_, one) = db.add_java("package p; class A {}");
        let (_, two) = db.add_java("package q; class B {}");
        db.seal_workspace();
        let id = |module: &str| vlie_salsa::CompilationId {
            module: module.into(),
            name: "main".into(),
        };
        let compilation = |archives: Vec<std::path::PathBuf>| vlie_salsa::Compilation {
            archives: Some(Arc::from(archives)),
            depends_on: Vec::new(),
            platform: None,
            patches: Default::default(),
            ..Default::default()
        };
        let by_file = BTreeMap::from([(one, id(":one")), (two, id(":two"))]);
        let compilations = BTreeMap::from([
            (id(":one"), compilation(vec![first_path.clone()])),
            (id(":two"), compilation(vec![second_path, first_path])),
        ]);
        let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);

        let db = db.db();
        let class = |name: &str| {
            let tid = vlie_def::classpath_type_id(db, "lib", name).expect("class resolves");
            Type::new(
                db,
                TypeKind::Applied {
                    base: tid,
                    args: Box::new([]),
                    outer: None,
                },
                vlie_types::Nullability::NotNull,
            )
        };
        let supers = |view: ClassViewKey<'_>| -> Vec<String> {
            parameterized_supertypes(db, view, class("Base"))
                .iter()
                .filter_map(|t| match t.kind(db) {
                    TypeKind::Applied { base, .. } => {
                        let fqn = base.fqn(db);
                        Some(format!("{}.{}", fqn.package, fqn.class_path.join(".")))
                    }
                    _ => None,
                })
                .collect()
        };
        let one = ClassViewKey::of_file(db, one);
        let two = ClassViewKey::of_file(db, two);
        assert!(
            supers(one).contains(&"lib.X".to_string()),
            "{:?}",
            supers(one)
        );
        assert!(
            supers(two).contains(&"lib.Y".to_string()),
            "{:?}",
            supers(two)
        );
        assert!(
            !supers(two).contains(&"lib.X".to_string()),
            "{:?}",
            supers(two)
        );
        assert!(crate::SubtypeChecker::new(db, one).is_subtype(class("Base"), class("X")));
        assert!(!crate::SubtypeChecker::new(db, two).is_subtype(class("Base"), class("X")));
        assert!(crate::SubtypeChecker::new(db, two).is_subtype(class("Base"), class("Y")));
        let x = vlie_def::classpath_type_id(db, "lib", "X").unwrap();
        assert_eq!(
            view_matters(db, x),
            vlie_def::ViewDependence::None,
            "one archive holds `X`"
        );

        // Only the last, nested component depends on the archive order.
        let intersection = |parts| {
            Type::new(
                db,
                TypeKind::Intersection(parts),
                vlie_types::Nullability::NotNull,
            )
        };
        let nested = intersection(Box::new([class("X"), class("Base")]));
        let ty = intersection(Box::new([class("X"), nested]));
        assert!(!parameterized_supertypes(db, one, ty).contains(&class("Y")));
        assert!(parameterized_supertypes(db, two, ty).contains(&class("Y")));
    }

    #[test]
    fn intersection_supertypes_keep_arguments_and_first_visit_order() {
        use vlie_types::Nullability;

        let (mut db, _) = TestDb::single_java(
            "interface Root<T> {} interface Left<T> extends Root<T> {}
             interface Right<T> extends Root<T> {} interface A<T> extends Left<T> {}
             interface B<T> extends Right<T> {} class Value {}",
        );
        db.seal_workspace();
        let db = db.db();
        let applied = |name, args| {
            Type::new(
                db,
                TypeKind::Applied {
                    base: vlie_def::resolve_type_id(db, "", name).unwrap(),
                    args,
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        let value = applied("Value", Box::new([]));
        let of_value = |name| applied(name, Box::new([TypeArg::Invariant(value)]));
        let a = Type::new(db, of_value("A").kind(db).clone(), Nullability::Unknown);
        let ty = Type::new(
            db,
            TypeKind::Intersection(Box::new([a, of_value("B")])),
            Nullability::NotNull,
        );
        assert_eq!(
            &*parameterized_supertypes(db, ClassViewKey::POOL, ty),
            &["A", "Left", "Root", "B", "Right"].map(of_value),
        );
    }

    /// The supertypes `Base` reads in `view`, as qualified names.
    fn base_supertypes<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Vec<String> {
        let base = vlie_def::classpath_type_id(db, "lib", "Base").expect("Base resolves");
        supertype_names(db, view, base)
    }

    fn supertype_names<'db>(
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        base: TypeId<'db>,
    ) -> Vec<String> {
        let ty = Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        parameterized_supertypes(db, view, ty)
            .iter()
            .filter_map(|t| match t.kind(db) {
                TypeKind::Applied { base, .. } => {
                    let fqn = base.fqn(db);
                    Some(format!("{}.{}", fqn.package, fqn.class_path.join(".")))
                }
                _ => None,
            })
            .collect()
    }

    /// A `main` compilation of `module` that reads `archives`, in order.
    fn reading(
        module: &str,
        archives: &[&std::path::Path],
    ) -> (vlie_salsa::CompilationId, vlie_salsa::Compilation) {
        let archives: Vec<std::path::PathBuf> = archives.iter().map(|p| p.to_path_buf()).collect();
        (
            vlie_salsa::CompilationId {
                module: module.into(),
                name: "main".into(),
            },
            vlie_salsa::Compilation {
                archives: Some(Arc::from(archives)),
                depends_on: Vec::new(),
                platform: None,
                patches: Default::default(),
                ..vlie_salsa::Compilation::default()
            },
        )
    }

    fn mixed_release_path() -> Option<std::path::PathBuf> {
        let Some(image) = vlie_stubs::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK", false);
            return None;
        };
        let (Some(path), Some(_)) = (
            vlie_stubs::jdk_release_view(&image.path, 17),
            vlie_stubs::jdk_release_view(&image.path, 21),
        ) else {
            vlie_common::testing::lacks("ct.sym with Java 17 and 21", false);
            return None;
        };
        Some(path)
    }

    /// Java 21 inserts SequencedCollection between List and Collection.
    /// Both releases read the same physical ct.sym archive.
    #[test]
    fn list_hierarchy_respects_the_platform_release() {
        use std::collections::BTreeMap;
        let Some(path) = mixed_release_path() else {
            return;
        };
        let mut test = TestDb::new();
        let jars = [17, 21]
            .map(|release| vlie_salsa::JarEntry::at_release(path.clone(), [0; 16], release));
        let cp = vlie_salsa::ClasspathInput::new(test.db(), Arc::from(jars));
        test.db_mut().set_classpath(cp);
        test.seal_workspace();
        let platform = |name, release| {
            let (id, mut c) = reading(name, &[]);
            c.platform = Some(vlie_salsa::PlatformArchive {
                path: path.clone(),
                release: Some(release),
            });
            (id, c)
        };
        let input = vlie_salsa::FileCompilations::new(
            test.db(),
            BTreeMap::new(),
            BTreeMap::from([platform("old", 17), platform("new", 21)]),
        );
        test.db_mut().set_file_compilations(input);
        let db = test.db();
        let list = vlie_def::classpath_type_id(db, "java.util", "List").unwrap();
        assert!(vlie_def::hierarchy_copies_differ(db, list));
        let supers = |name| {
            supertype_names(
                db,
                ClassViewKey::of_compilation(db, reading(name, &[]).0),
                list,
            )
        };
        let old = supers("old");
        let new = supers("new");
        assert!(old.iter().any(|name| name == "java.util.Collection"));
        assert!(
            !old.iter()
                .any(|name| name == "java.util.SequencedCollection")
        );
        assert!(
            new.iter()
                .any(|name| name == "java.util.SequencedCollection"),
            "{new:?}"
        );
    }

    /// The first Java 21 compilation lacks the library that declares the
    /// nested superclass. Its classpath must not truncate another reader's
    /// chain from Base through Outer.Inner to ArrayList (JLS 4.10.2).
    #[test]
    fn shared_walk_keeps_nested_bytecode_supertypes_across_releases() {
        use std::collections::BTreeMap;

        let Some(path) = mixed_release_path() else {
            return;
        };
        let library = class_directory(
            "nested",
            &[
                ("lib/Base", class_file("lib/Base", "lib/Outer$Inner")),
                ("lib/Outer", class_file("lib/Outer", "java/lang/Object")),
                (
                    "lib/Outer$Inner",
                    class_file("lib/Outer$Inner", "java/util/ArrayList"),
                ),
            ],
        );
        let outer_only = class_directory(
            "outer-only",
            &[("lib/Outer", class_file("lib/Outer", "java/lang/Object"))],
        );
        let platform = |name, release, archives: &[&std::path::Path]| {
            let (id, mut compilation) = reading(name, archives);
            compilation.platform = Some(vlie_salsa::PlatformArchive {
                path: path.clone(),
                release: Some(release),
            });
            (id, compilation)
        };
        let compilations = BTreeMap::from([
            platform(":a", 21, &[]),
            platform(":b", 21, &[&library.path]),
            platform(":c", 17, &[&library.path]),
            platform(":d", 21, &[&outer_only.path]),
        ]);
        let mut test = TestDb::new();
        let jars = [
            vlie_salsa::JarEntry::at_release(path.clone(), [0; 16], 17),
            library,
            vlie_salsa::JarEntry::at_release(path, [0; 16], 21),
            outer_only,
        ];
        let cp = vlie_salsa::ClasspathInput::new(test.db(), Arc::from(jars));
        test.db_mut().set_classpath(cp);
        test.seal_workspace();
        let input = vlie_salsa::FileCompilations::new(test.db(), BTreeMap::new(), compilations);
        test.db_mut().set_file_compilations(input);
        let db = test.db();
        let view = |name| ClassViewKey::of_compilation(db, reading(name, &[]).0);
        let modern = base_supertypes(db, view(":b"));
        let old = base_supertypes(db, view(":c"));
        for chain in [&modern, &old] {
            assert!(chain.iter().any(|n| n == "lib.Outer.Inner"), "{chain:?}");
            assert!(chain.iter().any(|n| n == "java.util.List"), "{chain:?}");
        }
        let sequenced = |n: &String| n == "java.util.SequencedCollection";
        assert!(modern.iter().any(sequenced), "{modern:?}");
        assert!(!old.iter().any(sequenced), "{old:?}");

        let base = vlie_def::classpath_type_id(db, "lib", "Base").unwrap();
        let outer = vlie_def::classpath_type_id(db, "lib", "Outer").unwrap();
        let inner = vlie_def::declared_nested_type_id(db, outer, "Inner").unwrap();
        assert!(vlie_def::resolve_type_id_in_view(db, view(":a"), "lib", "Outer").is_none());
        assert_eq!(direct_supertypes(db, view(":a"), base), [inner]);
        // A visible Outer must not acquire a hidden copy's Inner.
        assert!(direct_supertypes(db, view(":d"), base).is_empty());

        let dependence = view_matters(db, base);
        let shared = view(":b").for_walk(db, dependence);
        assert_eq!(shared, view(":a").for_walk(db, dependence));
        assert_ne!(shared, view(":c").for_walk(db, dependence));
        assert!(shared.compilation(db).is_none());
        // The Java 21 platform wins, Java 17 is hidden and the two
        // unrelated archives retain pool order on either side of slot 2.
        assert_eq!(vlie_def::archives_in(db, shared), [2, 1, 3]);
        assert!(vlie_def::class_copy_in(db, shared, inner).is_some());
        assert!(vlie_def::class_copy_in(db, view(":a"), inner).is_none());
    }

    /// A class two archives hold as the same class file, as every
    /// platform's `java.lang.Object` is, depends on no view: every
    /// compilation shares one walk of it, whichever copy it reads.
    #[test]
    fn copies_that_agree_are_walked_once_for_every_compilation() {
        use std::collections::BTreeMap;
        let first = class_directory(
            "agree-first",
            &[
                ("lib/Base", class_file("lib/Base", "lib/X")),
                ("lib/X", class_file("lib/X", "java/lang/Object")),
            ],
        );
        let second = class_directory(
            "agree-second",
            &[("lib/Base", class_file("lib/Base", "lib/X"))],
        );
        let (first_path, second_path) = (first.path.clone(), second.path.clone());
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![first, second]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
        db.db_mut().set_classpath(classpath);
        let (_, one) = db.add_java("package p; class A {}");
        let (_, two) = db.add_java("package q; class B {}");
        db.seal_workspace();
        let (one_id, one_compilation) = reading(":one", &[&first_path]);
        let (two_id, two_compilation) = reading(":two", &[&second_path, &first_path]);
        let input = vlie_salsa::FileCompilations::new(
            db.db(),
            BTreeMap::from([(one, one_id.clone()), (two, two_id.clone())]),
            BTreeMap::from([(one_id, one_compilation), (two_id, two_compilation)]),
        );
        db.db_mut().set_file_compilations(input);

        let db_ref = db.db();
        let base = vlie_def::classpath_type_id(db_ref, "lib", "Base").unwrap();
        assert_eq!(vlie_def::class_copies(db_ref, base).len(), 2);
        assert_eq!(view_matters(db_ref, base), vlie_def::ViewDependence::None);
        assert!(
            base_supertypes(db_ref, ClassViewKey::of_file(db_ref, one))
                .contains(&"lib.X".to_string())
        );
        *logs.lock() = Some(Vec::new());
        assert!(
            base_supertypes(db_ref, ClassViewKey::of_file(db_ref, two))
                .contains(&"lib.X".to_string())
        );
        let executed = logs.lock().take().unwrap();
        assert!(
            !executed.iter().any(|e| e.contains("supertypes_in_view")),
            "the second compilation reads the first one's walk; ran {executed:#?}"
        );
    }

    /// REQ-9422: compilations that search the archives holding the copies
    /// that differ in the same order share one walk of a class reaching
    /// them, whatever else their classpaths hold, and a classpath edit that
    /// changes which copy one of them reads walks it again on its own.
    #[test]
    fn compilations_reading_the_same_copies_share_one_walk() {
        use salsa::Setter as _;
        use std::collections::BTreeMap;
        let first = class_directory(
            "share-first",
            &[
                ("lib/Base", class_file("lib/Base", "lib/X")),
                ("lib/X", class_file("lib/X", "java/lang/Object")),
                ("lib/Y", class_file("lib/Y", "java/lang/Object")),
            ],
        );
        let second = class_directory(
            "share-second",
            &[("lib/Base", class_file("lib/Base", "lib/Y"))],
        );
        let other = class_directory(
            "share-other",
            &[("lib/Z", class_file("lib/Z", "java/lang/Object"))],
        );
        let (first_path, second_path, other_path) =
            (first.path.clone(), second.path.clone(), other.path.clone());
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![first, second, other]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
        db.db_mut().set_classpath(classpath);
        let (_, one) = db.add_java("package p; class A {}");
        let (_, two) = db.add_java("package q; class B {}");
        let (_, three) = db.add_java("package r; class C {}");
        db.seal_workspace();
        let (one_id, one_compilation) = reading(":one", &[&first_path]);
        let (two_id, two_compilation) = reading(":two", &[&second_path, &first_path]);
        let (three_id, three_compilation) =
            reading(":three", &[&other_path, &second_path, &first_path]);
        let input = vlie_salsa::FileCompilations::new(
            db.db(),
            BTreeMap::from([
                (one, one_id.clone()),
                (two, two_id.clone()),
                (three, three_id.clone()),
            ]),
            BTreeMap::from([
                (one_id.clone(), one_compilation.clone()),
                (two_id.clone(), two_compilation.clone()),
                (three_id.clone(), three_compilation),
            ]),
        );
        db.db_mut().set_file_compilations(input);

        {
            let db = db.db();
            let base = vlie_def::classpath_type_id(db, "lib", "Base").unwrap();
            let dependence = view_matters(db, base);
            assert!(
                matches!(dependence, vlie_def::ViewDependence::Copies(_)),
                "Base's copies name different superclasses: {dependence:?}"
            );
            let key = |file| ClassViewKey::of_file(db, file).for_walk(db, dependence);
            assert_eq!(
                key(two),
                key(three),
                ":two and :three read Base from `second`"
            );
            assert_ne!(key(one), key(two), ":one reads Base from `first`");
            assert!(
                base_supertypes(db, ClassViewKey::of_file(db, one)).contains(&"lib.X".to_string())
            );
            assert!(
                base_supertypes(db, ClassViewKey::of_file(db, two)).contains(&"lib.Y".to_string())
            );
            *logs.lock() = Some(Vec::new());
            let in_three = base_supertypes(db, ClassViewKey::of_file(db, three));
            assert!(in_three.contains(&"lib.Y".to_string()), "{in_three:?}");
            let executed = logs.lock().take().unwrap();
            assert!(
                !executed.iter().any(|e| e.contains("supertypes_in_view")),
                ":three reads :two's walk; ran {executed:#?}"
            );
        }

        // `:three` now searches `first` before `second`, and so reads `first`'s `Base`.
        let (_, moved) = reading(":three", &[&other_path, &first_path, &second_path]);
        input.set_compilations(db.db_mut()).to(BTreeMap::from([
            (one_id, one_compilation),
            (two_id, two_compilation),
            (three_id, moved),
        ]));
        let db = db.db();
        *logs.lock() = Some(Vec::new());
        let in_three = base_supertypes(db, ClassViewKey::of_file(db, three));
        let executed = logs.lock().take().unwrap();
        assert!(in_three.contains(&"lib.X".to_string()), "{in_three:?}");
        assert!(
            executed.iter().any(|e| e.contains("supertypes_in_view")),
            "the new archive order requires a fresh walk, ran {executed:#?}"
        );
        let base = vlie_def::classpath_type_id(db, "lib", "Base").unwrap();
        let dependence = view_matters(db, base);
        let key = |file| ClassViewKey::of_file(db, file).for_walk(db, dependence);
        assert_ne!(
            key(two),
            key(three),
            ":three no longer reads Base from `second`"
        );
        assert!(base_supertypes(db, ClassViewKey::of_file(db, two)).contains(&"lib.Y".to_string()));
    }

    /// Editing a class's `extends` clause must change what its supertype chain
    /// reports on the next query.
    ///
    /// `parameterized_supertypes` is memoized, and a memo whose invalidation is
    /// wrong is invisible to every batch measurement by construction: `vlie
    /// check` never mutates an input, so a stale entry can never be observed
    /// there. It would surface only in watch mode and the LSP, as *wrong*
    /// diagnostics rather than slow ones. Being a `#[salsa::tracked]` query
    /// rather than a hand-rolled map is what makes this correct — this test
    /// exists so that staying tracked is enforced rather than assumed.
    #[test]
    fn editing_a_supertype_invalidates_the_memo() {
        use salsa::Setter as _;
        use vlie_common::ContentHash;
        use vlie_types::Nullability;

        let (mut db, sf) = TestDb::single_java("class A {} class B {} class Leaf extends A {}");
        db.seal_workspace();

        fn names(db: &TestDb) -> Vec<String> {
            let tid = vlie_def::resolve_type_id(db.db(), "", "Leaf").expect("Leaf resolves");
            let leaf_ty = Type::new(
                db.db(),
                TypeKind::Applied {
                    base: tid,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            parameterized_supertypes(db.db(), ClassViewKey::POOL, leaf_ty)
                .iter()
                .filter_map(|s| match s.kind(db.db()) {
                    TypeKind::Applied { base, .. } => {
                        Some(base.fqn(db.db()).class_path[0].to_string())
                    }
                    _ => None,
                })
                .collect()
        }

        assert!(
            names(&db).contains(&"A".to_string()),
            "Leaf extends A, so A must be in its chain; got {:?}",
            names(&db)
        );

        // Re-point the `extends` clause at `B` and force the memo to be
        // consulted again.
        let edited: Arc<str> = Arc::from("class A {} class B {} class Leaf extends B {}");
        sf.set_text(db.db_mut())
            .to(vlie_salsa::SourceText::Loaded(edited.clone()));
        sf.set_content_hash(db.db_mut())
            .to(ContentHash::of(&edited));

        let after = names(&db);
        assert!(
            after.contains(&"B".to_string()),
            "after editing `extends A` to `extends B`, B must appear; got {after:?}"
        );
        assert!(
            !after.contains(&"A".to_string()),
            "after the edit, the stale supertype A must be gone; got {after:?}"
        );
    }

    /// Editing a member of one class leaves another class of the same file
    /// alone: its declaration compares equal, so Salsa backdates `type_decl`
    /// and its supertypes are not computed again (ADR-0862).
    ///
    /// The edited class comes last, so the edit shifts no position the
    /// untouched class's declaration records.
    #[test]
    fn editing_one_class_keeps_another_class_supertypes() {
        use salsa::Setter as _;
        use vlie_common::ContentHash;
        use vlie_types::Nullability;

        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let (sf, _) =
            db.add_java("class Base {} class Leaf extends Base {} class Other { void m() {} }");
        db.seal_workspace();

        fn supertypes_of_leaf(db: &TestDb) -> usize {
            let tid = vlie_def::resolve_type_id(db.db(), "", "Leaf").expect("Leaf resolves");
            let leaf = Type::new(
                db.db(),
                TypeKind::Applied {
                    base: tid,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            parameterized_supertypes(db.db(), ClassViewKey::POOL, leaf).len()
        }

        let before = supertypes_of_leaf(&db);
        let edited: Arc<str> =
            Arc::from("class Base {} class Leaf extends Base {} class Other { long m() {} }");
        sf.set_text(db.db_mut())
            .to(vlie_salsa::SourceText::Loaded(edited.clone()));
        sf.set_content_hash(db.db_mut())
            .to(ContentHash::of(&edited));
        *logs.lock() = Some(Vec::new());
        assert_eq!(supertypes_of_leaf(&db), before);

        let executed = logs.lock().take().unwrap_or_default();
        assert!(
            executed.iter().any(|e| e.contains("item_tree")),
            "the edit must reach the file's item tree; ran {executed:#?}"
        );
        assert!(
            !executed.iter().any(|e| e.contains("supertypes_in_view")),
            "Leaf's supertypes must stay memoized after an edit to Other; ran {executed:#?}"
        );
    }

    #[test]
    fn non_applied_returns_empty() {
        let db = TestDb::default();
        let ty = Type::new_primitive(db.db(), vlie_types::PrimitiveType::Int);
        let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, ty);
        assert!(result.is_empty());
    }

    #[test]
    fn two_hop_type_param_forwarding_substitutes_past_the_first_supertype() {
        // `Mid<N> extends Grand<N>` forwards its own type parameter to a
        // *second* supertype. Walking `Leaf extends Mid<Concrete>`'s chain
        // must substitute `N` with `Concrete` at both hops — `Grand<N>` needs
        // `Mid`'s own just-substituted argument, not `Leaf`'s (empty) one.
        // Regression for a bug where the recursive walk kept reusing the
        // caller's `current_args` instead of the args just solved for the
        // supertype it was recursing into, silently degrading every
        // argument beyond the first hop to `Star`.
        let (mut db, _sf) = TestDb::single_java(
            "class Concrete {} \
             abstract class Grand<N> { protected N wrapped; } \
             abstract class Mid<N> extends Grand<N> {} \
             class Leaf extends Mid<Concrete> {}",
        );
        db.seal_workspace();
        let leaf_tid = vlie_def::resolve_type_id(db.db(), "", "Leaf").expect("Leaf resolves");
        let concrete_tid =
            vlie_def::resolve_type_id(db.db(), "", "Concrete").expect("Concrete resolves");
        let leaf_ty = Type::new(
            db.db(),
            TypeKind::Applied {
                base: leaf_tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        let supers = parameterized_supertypes(db.db(), ClassViewKey::POOL, leaf_ty);
        let grand = supers
            .iter()
            .find_map(|s| match s.kind(db.db()) {
                TypeKind::Applied { base, args, .. }
                    if base.fqn(db.db()).class_path[0] == "Grand" =>
                {
                    Some(args)
                }
                _ => None,
            })
            .expect("Grand must appear in Leaf's supertype chain");
        assert_eq!(grand.len(), 1);
        match &grand[0] {
            TypeArg::Invariant(t) => assert_eq!(
                *t.kind(db.db()),
                TypeKind::Applied {
                    base: concrete_tid,
                    args: Box::new([]),
                    outer: None,
                },
                "Grand's N must resolve to Concrete, not degrade to Star two hops up"
            ),
            other => panic!("expected Grand<Concrete>, got {other:?}"),
        }
    }

    #[test]
    fn an_unresolved_supertype_argument_is_unknown_and_a_wildcard_stays_a_wildcard() {
        // A name the clause can't resolve is one unknown type, while a `?` is
        // a wildcard, which meets no invariant argument (JLS 4.10.2).
        let (mut db, _sf) = TestDb::single_java(
            "class Box<T> {} \
             class Wild extends Box<Box<?>> {} \
             class Named extends Box<Missing> {} \
             class Arr extends Box<Missing[]> {} \
             class Bounded extends Box<Box<? extends Missing>> {}",
        );
        db.seal_workspace();
        let db = db.db();
        let box_arg = |name: &str| -> TypeArg<'_> {
            let tid = vlie_def::resolve_type_id(db, "", name).expect("class resolves");
            let ty = Type::new(
                db,
                TypeKind::Applied {
                    base: tid,
                    args: Box::new([]),
                    outer: None,
                },
                vlie_types::Nullability::NotNull,
            );
            parameterized_supertypes(db, ClassViewKey::POOL, ty)
                .iter()
                .find_map(|s| match s.kind(db) {
                    TypeKind::Applied { base, args, .. } if base.fqn(db).class_path[0] == "Box" => {
                        args.first().cloned()
                    }
                    _ => None,
                })
                .expect("Box is a supertype")
        };
        fn inner<'db>(db: &'db dyn Db, arg: TypeArg<'db>) -> TypeArg<'db> {
            match arg {
                TypeArg::Invariant(t) => match t.kind(db) {
                    TypeKind::Applied { args, .. } => args[0].clone(),
                    other => panic!("expected Box<...>, got {other:?}"),
                },
                other => panic!("expected an invariant Box<...>, got {other:?}"),
            }
        }
        let is_error = |arg: &TypeArg<'_>| matches!(arg, TypeArg::Invariant(t) if *t.kind(db) == TypeKind::Error);
        assert_eq!(inner(db, box_arg("Wild")), TypeArg::Star);
        assert!(is_error(&box_arg("Named")));
        assert!(is_error(&box_arg("Arr")));
        assert!(is_error(&inner(db, box_arg("Bounded"))));
    }

    #[test]
    fn error_type_returns_empty() {
        let db = TestDb::default();
        let ty = Type::new_error(db.db());
        let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, ty);
        assert!(result.is_empty());
    }

    #[test]
    fn applied_with_empty_index_returns_empty() {
        let db = TestDb::default();
        let base = TypeId::new(
            db.db(),
            vlie_salsa::DeclOrigin::Error,
            vlie_salsa::FqName::empty(),
        );
        let ty = Type::new(
            db.db(),
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, ty);
        assert!(result.is_empty());
    }

    #[test]
    fn unit_type_returns_empty() {
        let db = TestDb::default();
        let ty = Type::new_unit(db.db());
        let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, ty);
        assert!(result.is_empty());
    }

    /// The argument a `?` gives `Y` when `class` is read with every argument
    /// `?`.
    fn y_arg_of_wildcard_class<'db>(db: &'db dyn Db, class: &str, arity: usize) -> TypeArg<'db> {
        let tid = vlie_def::resolve_type_id(db, "", class).expect("class resolves");
        let ty = Type::new(
            db,
            TypeKind::Applied {
                base: tid,
                args: vec![TypeArg::Star; arity].into_boxed_slice(),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        parameterized_supertypes(db, ClassViewKey::POOL, ty)
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if base.fqn(db).class_path[0] == "Y" => {
                    args.first().cloned()
                }
                _ => None,
            })
            .expect("Y is a supertype")
    }

    #[test]
    fn a_wildcard_takes_its_parameters_declared_bound_into_the_supertype() {
        // `N<?>` is an `N<? extends Base>` (JLS 4.10.2, 5.1.10), so its `Y`
        // is `Y<? extends Base>`, not `Y<?>`.
        let (mut db, _sf) = TestDb::single_java(
            "class Base {} interface Y<T> {} class N<C extends Base> implements Y<C> {}",
        );
        db.seal_workspace();
        let db = db.db();
        let base = vlie_def::resolve_type_id(db, "", "Base").expect("Base resolves");
        match y_arg_of_wildcard_class(db, "N", 1) {
            TypeArg::Covariant(bound) => assert!(
                matches!(bound.kind(db), TypeKind::Applied { base: b, .. } if *b == base),
                "N<?>'s Y must be Y<? extends Base>, got Y<? extends {:?}>",
                bound.kind(db)
            ),
            other => panic!("expected Y<? extends Base>, got Y<{other:?}>"),
        }
    }

    #[test]
    fn a_wildcard_bound_naming_another_parameter_stays_a_wildcard() {
        // `B extends A` read through `X<?, ?>` names `A`, which is out of
        // scope in `Y`, so `X<?, ?>`'s `Y` is `Y<?>`, never `Y<? extends A>`.
        let (mut db, _sf) =
            TestDb::single_java("interface Y<T> {} class X<A, B extends A> implements Y<B> {}");
        db.seal_workspace();
        let db = db.db();
        assert_eq!(y_arg_of_wildcard_class(db, "X", 2), TypeArg::Star);
    }

    #[test]
    fn java_body_member_class_preserves_parameterized_supertype() {
        let (mut db, sf) = TestDb::single_java(
            "class String {} \
             class Holder { \
                 void m() { \
                     class L { \
                         class B<T> { T get() { return null; } } \
                         class C extends B<String> {} \
                     } \
                 } \
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let view = ClassViewKey::of_file(db, file);
        let (func, bwsm) = vlie_hir::file_functions(db, sf)
            .iter()
            .copied()
            .find_map(|f| {
                let bwsm = vlie_hir::function_body(db, f);
                bwsm.body
                    .local_classes
                    .iter()
                    .any(|c| c.name.as_str() == "B")
                    .then_some((f, bwsm))
            })
            .expect("Holder.m");
        let b_idx = bwsm
            .body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == "B")
            .expect("local member B") as u32;
        let c_idx = bwsm
            .body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == "C")
            .expect("local member C") as u32;
        let b_tid = vlie_hir::local_class_type_id(db, &bwsm.body, func, b_idx).expect("B tid");
        let c_tid = vlie_hir::local_class_type_id(db, &bwsm.body, func, c_idx).expect("C tid");
        let string_tid = vlie_def::resolve_type_id(db, "", "String").expect("String tid");
        let c_ty = Type::new(
            db,
            TypeKind::Applied {
                base: c_tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        let b_args = parameterized_supertypes(db, view, c_ty)
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if *base == b_tid => Some(args.clone()),
                _ => None,
            })
            .expect("B must appear in C's parameterized supertypes");
        assert_eq!(b_args.len(), 1, "C extends B<String> must not become raw B");
        assert!(
            matches!(
                &b_args[0],
                TypeArg::Invariant(arg)
                    if matches!(arg.kind(db), TypeKind::Applied { base, .. } if *base == string_tid)
            ),
            "expected B<String>, got B<{b_args:?}>"
        );
    }

    #[test]
    fn kotlin_body_member_class_preserves_parameterized_supertype() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class Tag\n\
             fun m() {\n\
                 class L {\n\
                     open inner class B<T> {\n\
                         fun get(): T = TODO()\n\
                     }\n\
                     inner class C : B<Tag>()\n\
                 }\n\
             }\n",
        );
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let view = ClassViewKey::of_file(db, file);
        let func = vlie_hir::file_functions(db, sf)
            .iter()
            .copied()
            .find(|f| f.inner_class(db).is_none())
            .expect("fun m");
        let bwsm = vlie_hir::function_body(db, func);
        let b_idx = bwsm
            .body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == "B")
            .expect("local member B") as u32;
        let c_idx = bwsm
            .body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == "C")
            .expect("local member C") as u32;
        let b_tid = vlie_hir::local_class_type_id(db, &bwsm.body, func, b_idx).expect("B tid");
        let c_tid = vlie_hir::local_class_type_id(db, &bwsm.body, func, c_idx).expect("C tid");
        let tag_tid = vlie_def::resolve_type_id(db, "", "Tag").expect("Tag tid");
        let c_ty = Type::new(
            db,
            TypeKind::Applied {
                base: c_tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        let b_args = parameterized_supertypes(db, view, c_ty)
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if *base == b_tid => Some(args.clone()),
                _ => None,
            })
            .expect("B must appear in C's parameterized supertypes");
        assert_eq!(b_args.len(), 1, "C : B<Tag>() must retain Tag");
        assert!(
            matches!(
                &b_args[0],
                TypeArg::Invariant(arg)
                    if matches!(arg.kind(db), TypeKind::Applied { base, .. } if *base == tag_tid)
            ),
            "expected B<Tag>, got B<{b_args:?}>"
        );
    }

    #[test]
    fn qualified_anonymous_nested_anonymous_and_local_inherit_members() {
        let (mut db, sf) = TestDb::single_java(
            "package p;\n\
             class Outer {\n\
                 class Inner {\n\
                     class Deep {\n\
                         void m() {}\n\
                     }\n\
                 }\n\
             }\n\
             class Use {\n\
                 void f(Outer outer) {\n\
                     outer.new Inner() {\n\
                         void run() {\n\
                             new Deep() {\n\
                                 void call() { m(); }\n\
                             };\n\
                             class Sub extends Deep {\n\
                                 void call2() { m(); }\n\
                             }\n\
                         }\n\
                     };\n\
                 }\n\
             }\n",
        );
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let view = ClassViewKey::of_file(db, file);
        let fim = vlie_resolve::file_import_map(db, sf);
        let outer_tid = vlie_def::resolve_type_id(db, "p", "Outer").expect("Outer");
        let inner_tid = vlie_resolve::resolved_nested_type(
            db,
            outer_tid,
            vlie_salsa::Name::new(db, smol_str::SmolStr::new_static("Inner")),
        )
        .expect("Outer.Inner");
        let deep_tid = vlie_resolve::resolved_nested_type(
            db,
            inner_tid,
            vlie_salsa::Name::new(db, smol_str::SmolStr::new_static("Deep")),
        )
        .expect("Outer.Inner.Deep");
        let functions = vlie_hir::file_functions(db, sf);
        let run_func = functions
            .iter()
            .copied()
            .find(|&f| {
                vlie_hir::inner_member_item(db, f).is_some_and(
                    |m| matches!(m, vlie_def::MemberItem::Method(m) if m.name.as_str() == "run"),
                )
            })
            .expect("run method");
        let run_body = vlie_hir::function_body(db, run_func);
        assert_eq!(run_body.body.anonymous_classes.len(), 1);
        let nested_anon_tid = vlie_hir::anonymous_class_type_id(db, run_func, 0);
        let sub_tid =
            vlie_hir::local_class_type_id(db, &run_body.body, run_func, 0).expect("Sub tid");

        assert!(
            direct_supertypes(db, view, nested_anon_tid).contains(&deep_tid),
            "nested anonymous creation inside qualified anonymous must extend Deep"
        );
        assert!(supertypes_resolved(db, view, nested_anon_tid));
        assert!(
            direct_supertypes(db, view, sub_tid).contains(&deep_tid),
            "nested local class inside qualified anonymous must extend Deep"
        );
        assert!(supertypes_resolved(db, view, sub_tid));

        for method_name in ["call", "call2"] {
            let method_func = functions
                .iter()
                .copied()
                .find(|&f| {
                    vlie_hir::inner_member_item(db, f).is_some_and(|m| {
                        matches!(m, vlie_def::MemberItem::Method(m) if m.name.as_str() == method_name)
                    })
                })
                .expect("inner call method");
            let bwsm = vlie_hir::function_body(db, method_func);
            let scope = bwsm.scopes.root;
            let resolved = crate::resolve_callee_in_body(
                db,
                &fim,
                method_func,
                &bwsm,
                scope,
                "m",
                &crate::InferredFacts,
            );
            assert!(
                resolved.iter().any(|r| matches!(
                    r,
                    vlie_resolve::ResolvedName::Member { owner, .. } if *owner == deep_tid
                )),
                "{method_name} must resolve m() to Outer.Inner.Deep::m, got {resolved:?}"
            );
        }
    }

    #[test]
    fn same_package_local_qualified_anonymous_sees_package_private_member_type() {
        let (mut db, sf) = TestDb::single_java(
            "package p;\n\
             class Use {\n\
                 void f() {\n\
                     class O {\n\
                         class I {\n\
                             class N {}\n\
                         }\n\
                     }\n\
                     O o = new O();\n\
                     o.new I() {\n\
                         N member;\n\
                     };\n\
                 }\n\
             }\n",
        );
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let view = ClassViewKey::of_file(db, file);
        let fim = vlie_resolve::file_import_map(db, sf);
        let func = vlie_hir::file_functions(db, sf)
            .iter()
            .copied()
            .find(|f| f.inner_class(db).is_none())
            .expect("Use.f");
        let bwsm = vlie_hir::function_body(db, func);
        let n_idx = bwsm
            .body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == "N")
            .expect("local member N") as u32;
        let n_tid = vlie_hir::local_class_type_id(db, &bwsm.body, func, n_idx).expect("N tid");
        let anon_tid = vlie_hir::anonymous_class_type_id(db, func, 0);
        let found =
            body_class_signature_name(db, view, &fim, anon_tid, SignatureScope::Members, "N");
        assert!(
            matches!(found, Some(SignatureTypeName::Class(tid)) if tid == n_tid),
            "same-package qualified anonymous creation must see package-private local member N, got {found:?}"
        );
    }

    #[test]
    fn hierarchy_resolved_handles_intersections() {
        use vlie_types::Nullability;

        let (mut db, _) = TestDb::single_java(
            "interface A {}\n\
             interface B {}\n\
             interface Bad extends Missing {}\n",
        );
        db.seal_workspace();
        let db = db.db();
        let applied = |name| {
            Type::new(
                db,
                TypeKind::Applied {
                    base: vlie_def::resolve_type_id(db, "", name).expect("class"),
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        let a = applied("A");
        let b = applied("B");
        let bad = applied("Bad");

        let ok = Type::new(
            db,
            TypeKind::Intersection(Box::new([a, b])),
            Nullability::NotNull,
        );
        assert!(hierarchy_resolved(db, ClassViewKey::POOL, ok));

        let unresolved = Type::new(
            db,
            TypeKind::Intersection(Box::new([a, bad])),
            Nullability::NotNull,
        );
        assert!(!hierarchy_resolved(db, ClassViewKey::POOL, unresolved));

        let with_error = Type::new(
            db,
            TypeKind::Intersection(Box::new([a, Type::new_error(db)])),
            Nullability::NotNull,
        );
        assert!(!hierarchy_resolved(db, ClassViewKey::POOL, with_error));
    }

    #[test]
    fn stated_supertype_arg_applies_to_contravariant_and_skips_primitives() {
        use vlie_def::SupertypeTypeArg;
        use vlie_types::{Nullability, PrimitiveType};

        let (mut db, _) = TestDb::single_java("class Item {}");
        db.seal_workspace();
        let db = db.db();
        let item_tid = vlie_def::resolve_type_id(db, "", "Item").expect("Item");
        let item_unknown = Type::new(
            db,
            TypeKind::Applied {
                base: item_tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let item_nullable = Type::new(
            db,
            TypeKind::Applied {
                base: item_tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Nullable,
        );
        let item_not_null = Type::new(
            db,
            TypeKind::Applied {
                base: item_tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );

        let contra = [TypeArg::Contravariant(item_unknown)];
        let stated_nullable = SupertypeTypeArg::Stated {
            nullable: true,
            ty: std::sync::Arc::new(SupertypeTypeArg::OwnTypeParam(0)),
        };
        let stated_not_null = SupertypeTypeArg::Stated {
            nullable: false,
            ty: std::sync::Arc::new(SupertypeTypeArg::OwnTypeParam(0)),
        };
        assert_eq!(
            type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &contra, &stated_nullable),
            TypeArg::Contravariant(item_nullable),
        );
        assert_eq!(
            type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &contra, &stated_not_null),
            TypeArg::Contravariant(item_not_null),
        );

        let int_ty = Type::new_primitive(db, PrimitiveType::Int);
        let unit_ty = Type::new_unit(db);
        assert_eq!(
            type_arg_from_supertype_arg(
                db,
                ClassViewKey::POOL,
                None,
                &[TypeArg::Invariant(int_ty)],
                &stated_nullable,
            ),
            TypeArg::Invariant(int_ty),
        );
        assert_eq!(
            type_arg_from_supertype_arg(
                db,
                ClassViewKey::POOL,
                None,
                &[TypeArg::Invariant(unit_ty)],
                &stated_nullable,
            ),
            TypeArg::Invariant(unit_ty),
        );
    }

    #[test]
    fn diamond_supertypes_are_deduplicated() {
        use vlie_types::Nullability;

        let (mut db, _) = TestDb::single_java(
            "interface Root<T> {}\n\
             interface Left<T> extends Root<T> {}\n\
             interface Right<T> extends Root<T> {}\n\
             class Diamond<T> implements Left<T>, Right<T> {}\n\
             class Item {}\n",
        );
        db.seal_workspace();
        let db = db.db();
        let diamond_tid = vlie_def::resolve_type_id(db, "", "Diamond").expect("Diamond");
        let root_tid = vlie_def::resolve_type_id(db, "", "Root").expect("Root");
        let item_ty = Type::new(
            db,
            TypeKind::Applied {
                base: vlie_def::resolve_type_id(db, "", "Item").expect("Item"),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let diamond_ty = Type::new(
            db,
            TypeKind::Applied {
                base: diamond_tid,
                args: Box::new([TypeArg::Invariant(item_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let supertypes = parameterized_supertypes(db, ClassViewKey::POOL, diamond_ty);
        let root_count = supertypes
            .iter()
            .filter(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == root_tid))
            .count();
        assert_eq!(
            root_count, 1,
            "diamond Root<Item> must appear once: {supertypes:?}"
        );
    }
}
