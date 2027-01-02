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

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::{ClassViewKey, type_decl_in};
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Type, TypeArg, TypeKind};

use crate::type_resolve::BodyTypeName;

/// [`supertypes_in_view`]'s value at the start of a cycle it heads.
fn supertypes_in_view_cycle_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&Arc<[Type<'db>]>>,
    _ty: Type<'db>,
    _view: ClassViewKey<'db>,
) -> Arc<[Type<'db>]> {
    vlie_inference_interface::counters::record_cycle_seed();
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
/// `ClassViewKey::for_walk` preserves the Kotlin source view. Within that
/// view, compilations share a walk when they select the same library copies
/// for every class whose copies differ in the hierarchy. If resolving a
/// name depends on the compilation's own modules, each compilation gets
/// its own walk.
pub fn parameterized_supertypes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Arc<[Type<'db>]> {
    use vlie_declaration_index::ViewDependence;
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
    let view = vlie_declaration_index::class_view_for_walk(db, view, dependence);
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
    _previous: Option<&vlie_declaration_index::ViewDependence<'db>>,
    _tid: TypeId<'db>,
) -> vlie_declaration_index::ViewDependence<'db> {
    vlie_declaration_index::ViewDependence::None
}

/// What the supertypes of `class` depend on in the class view reading
/// them: what `class`'s own declaration and that of every class it inherits
/// from depend on ([`vlie_declaration_index::own_view_dependence`]), the classes the
/// pool's first copies name and those every other copy of a class whose
/// copies differ names. A walk that meets no such class reads the same in
/// every view.
#[salsa::tracked(returns(copy), cycle_initial = view_matters_cycle_initial)]
pub fn view_matters<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
) -> vlie_declaration_index::ViewDependence<'db> {
    let own = vlie_declaration_index::own_view_dependence(db, class);
    if own == vlie_declaration_index::ViewDependence::Compilation {
        return own;
    }
    let mut supertypes = direct_supertypes(db, ClassViewKey::POOL, class);
    if matches!(own, vlie_declaration_index::ViewDependence::Copies(_)) {
        for sup in vlie_declaration_index::later_copy_supertypes(db, class) {
            if !supertypes.contains(&sup) {
                supertypes.push(sup);
            }
        }
    }
    supertypes.extend(vlie_name_resolution::kotlin_side(
        db,
        ClassViewKey::POOL,
        class,
    ));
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
    vlie_inference_interface::counters::record_parameterized_supertypes();
    vlie_runtime::alloc_stats::measure_allocs(vlie_runtime::alloc_stats::Phase::Supertypes, || {
        if matches!(ty.kind(db), TypeKind::Intersection(_)) {
            let mut seen = FxHashSet::default();
            let mut result = Vec::new();
            for part in crate::declared_bounds::applied_bound_parts_in_view(db, view, ty) {
                let part = if part.nullability(db) == vlie_type_model::Nullability::NotNull {
                    part
                } else {
                    Type::new(
                        db,
                        part.kind(db).clone(),
                        vlie_type_model::Nullability::NotNull,
                    )
                };
                let part =
                    vlie_type_views::platform_reading::canonicalize_type_in_view(db, view, part);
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
pub fn hierarchy_resolved<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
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
pub fn comparison_hierarchy_resolved<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    let mut expanded = FxHashSet::default();
    let mut resolved_seen = FxHashSet::default();
    vlie_type_views::kotlin_view::type_graph_all(db, ty, |ty, pending| match ty.kind(db) {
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

/// Directsupertypes.
pub struct DirectSupertypes<'db> {
    pub ids: Vec<TypeId<'db>>,
    pub complete: bool,
}

/// Keep recovery edges available to lookup while preserving whether each
/// written supertype resolved for checks that depend on the whole hierarchy.
pub fn resolve_direct_supertypes<'db>(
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
    let as_read = |sup: TypeId<'db>| vlie_declaration_index::canonical_in_view(db, view, sup);
    if vlie_hir_queries::is_local_or_anonymous(db, tid) {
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
                    .then(|| vlie_hir_queries::declaring_body(db, tid))
                    .flatten()
            && let Some(info) = vlie_hir_queries::function_body(db, func)
                .body
                .anonymous_classes
                .get(anon_index as usize)
            && info.diamond
        {
            let superclass = vlie_name_resolution::resolved_superclass(db, tid);
            let interfaces = vlie_name_resolution::resolved_interfaces(db, tid);
            let base_has_params = superclass
                .into_iter()
                .chain(interfaces.iter().copied())
                .any(|sup| own_type_param_count(db, view, sup) > 0);
            let resolved_complete = vlie_name_resolution::resolved_supertypes_complete(db, tid);
            let settled = if resolved_complete && base_has_params {
                vlie_inference_interface::body_inference_hooks::anonymous_supertype(
                    db, func, anon_index,
                )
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
        let superclass = vlie_name_resolution::resolved_superclass(db, tid);
        let interfaces = vlie_name_resolution::resolved_interfaces(db, tid);
        let ids = superclass
            .into_iter()
            .chain(interfaces.iter().copied())
            .map(as_read)
            .collect();
        return DirectSupertypes {
            ids,
            complete: need_complete && vlie_name_resolution::resolved_supertypes_complete(db, tid),
        };
    }
    let supertypes = vlie_name_resolution::direct_supertypes_in(db, view, tid);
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
            let ty = vlie_type_views::platform_reading::canonicalize_type_in_view(db, view, ty);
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
    if let Some(kotlin) = vlie_name_resolution::kotlin_side(db, view, current_base)
        && out.visited.insert((current_base, kotlin))
    {
        out.push(Type::new(
            db,
            TypeKind::Applied {
                base: kotlin,
                args: current_args.into(),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        ));
        collect_supertypes(db, view, out, kotlin, current_args, None, current_raw);
    }

    let vlie_declaration_index::DirectSupertypes {
        superclass,
        interfaces,
        ..
    } = vlie_name_resolution::direct_supertypes_in(db, view, current_base);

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
/// Local and anonymous classes route through `vlie-name-resolution`'s tracked
/// hierarchy queries (`resolved_nested_types`), with a qualified Java
/// anonymous creation (`outer.new Inner() {}`) inheriting member types from
/// its inferred supertype.
pub fn nested_type_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    if vlie_hir_queries::declaring_body(db, class).is_none() {
        return vlie_name_resolution::resolve_nested_type_in(db, view, class, name).type_id();
    }
    crate::qualified_anonymous::body_nested_candidates(db, view, class, name)
        .first()
        .copied()
}

/// The member type `name` that `class` itself declares, not one it inherits:
/// the one member type that shadows a type variable of `class` of the same
/// name (javac's `Resolve.findType` takes `findImmediateMemberType` before the
/// type variable and `findInheritedMemberType` after it).
pub fn declared_nested_type_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    if vlie_hir_queries::is_local_or_anonymous(db, class) {
        return vlie_hir_queries::local_or_anon_member_type(db, class, name);
    }
    vlie_declaration_index::declared_nested_type_id_in(db, view, class, name)
}

/// The anonymous or local class whose member `func` is, as a type.
pub(super) fn inner_class_of<'db>(
    db: &'db dyn Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
) -> Option<TypeId<'db>> {
    let class = func.inner_class(db)?;
    let declaring = vlie_hir_queries::declaring_function(db, func);
    match class {
        vlie_hir_queries::InnerClass::Anonymous(anon_index) => Some(
            vlie_hir_queries::anonymous_class_type_id(db, declaring, anon_index),
        ),
        vlie_hir_queries::InnerClass::Local(local_index) => {
            let body = &vlie_hir_queries::function_body(db, declaring).body;
            vlie_hir_queries::local_class_type_id(db, body, declaring, local_index)
        }
    }
}

pub(super) fn enclosing_class_tid<'db>(
    db: &'db dyn Db,
    file: vlie_salsa::FileId,
    top_level: u32,
    nesting: &[u32],
) -> Option<TypeId<'db>> {
    let sf = db.lookup_file(file)?;
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let loc = vlie_declaration_types::ItemLoc {
        top_level,
        nesting: nesting.into(),
    };
    vlie_declaration_index::navigate_class_item(tree, &loc)?;
    Some(TypeId::new(
        db,
        DeclOrigin::Source(file),
        vlie_declaration_index::compute_fqn(file, tree, &loc),
    ))
}

/// The superclass of the local class `tid`, applied to `args`, or of the
/// anonymous class `tid`, which no `DeclProvider` serves, or `None` for any
/// other class.
pub fn body_class_superclass<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    args: &[TypeArg<'db>],
) -> Option<Type<'db>> {
    let body = local_supertypes(db, tid, args).or_else(|| anonymous_supertypes(db, tid))?;
    body.superclass
}

pub(super) struct BodySupertypes<'db> {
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
        return vlie_hir_queries::local_class_item(db, class).is_some_and(|c| {
            matches!(
                c.kind,
                vlie_item_tree::ClassKind::Interface | vlie_item_tree::ClassKind::AnnotationDecl
            )
        });
    }
    matches!(
        type_decl_in(db, view, class).kind(db),
        vlie_declaration_types::DeclKind::Interface
            | vlie_declaration_types::DeclKind::AnnotationDecl
            | vlie_declaration_types::DeclKind::FunInterface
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
    fim: &vlie_name_resolution::FileImportMap<'db>,
    clause: &vlie_item_tree::TypeRef,
    target: TypeId<'db>,
    params: &[(&str, u16)],
    owner: TypeId<'db>,
    enclosing: crate::type_resolve::EnclosingTypeParams<'_, 'db>,
    local_lookup: crate::type_resolve::LocalTypeLookup<'_, 'db>,
) -> Type<'db> {
    let view = ClassViewKey::of_file(db, fim.file);
    let (type_args, nullable) = match clause.unannotated() {
        vlie_item_tree::TypeRef::Named {
            type_args,
            nullable,
            ..
        } => (&type_args[..], *nullable),
        _ => (&[][..], vlie_type_model::Nullability::NotNull),
    };
    let resolve = |r: &vlie_item_tree::TypeRef| {
        crate::type_resolve::resolve_type_ref_with_type_params_scoped(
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
        .map(|arg| crate::type_resolve::resolve_signature_type_arg(arg, &resolve))
        .collect();
    let lexical = enclosing.map(|(_, o)| o).unwrap_or(owner);
    let outer = crate::type_resolve::enclosing_type_of_ref(
        db,
        view,
        target,
        clause,
        Some(lexical),
        &resolve,
    );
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

/// Pair each supertype `TypeId` from `vlie-name-resolution`'s hierarchy queries with
/// its parameterized `Type` from resolved written clauses when available.
/// When a written clause matches `edge`'s simple name but failed base lookup
/// in the inference layer, attach its resolved type arguments and qualifier
/// directly to `edge` instead of manufacturing a raw type.
fn applied_for_edge<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    edge: TypeId<'db>,
    written: &[(&vlie_item_tree::TypeRef, Type<'db>)],
    resolve_clause_for_base: &dyn Fn(&vlie_item_tree::TypeRef, TypeId<'db>) -> Type<'db>,
) -> Type<'db> {
    let target = vlie_declaration_index::canonical_in_view(db, view, edge);
    if let Some((_, ty)) = written.iter().find(|(_, ty)| match ty.kind(db) {
        TypeKind::Applied { base, .. } => {
            vlie_declaration_index::canonical_in_view(db, view, *base) == target
        }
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
                vlie_item_tree::TypeRef::Named { name, .. } if Some(name.as_str()) == target_name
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
        vlie_type_model::Nullability::NotNull,
    )
}

/// The type a supertype clause of a local or anonymous class names. A Kotlin
/// class that implements a function type implements its function class.
fn resolve_supertype_clause<'db>(
    db: &'db dyn Db,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    clause: &vlie_item_tree::TypeRef,
    params: &[(&str, u16)],
    owner: TypeId<'db>,
    enclosing: crate::type_resolve::EnclosingTypeParams<'_, 'db>,
    local_lookup: crate::type_resolve::LocalTypeLookup<'_, 'db>,
) -> Type<'db> {
    let ty = crate::type_resolve::resolve_type_ref_with_type_params_scoped(
        db,
        fim,
        clause,
        params,
        owner,
        enclosing,
        local_lookup,
    );
    let view = ClassViewKey::of_file(db, fim.file);
    vlie_type_views::function_class::function_class(db, view, ty).unwrap_or(ty)
}

/// The superclass of a local or anonymous class whose declaration names
/// none: `Object` in Java (JLS 8.1.4) and `Any` in Kotlin.
fn implicit_superclass<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Type<'db> {
    if vlie_type_views::kotlin_view::is_kotlin(view) {
        vlie_type_views::kotlin_view::top_class(db, view)
    } else {
        object_type(db, view)
    }
}

/// The supertypes of a `DeclOrigin::Local` type, resolved in the class's own
/// header scope (`header_scope_name`) and anchored on `vlie-name-resolution`'s tracked
/// hierarchy queries (except when lexically enclosed by a Java qualified
/// anonymous creation, whose inherited member types depend on inference).
///
/// `current_args` are the type arguments the *subtype* supplied for this
/// local class's own type parameters, threaded down by
/// [`collect_supertypes`].
/// Substitute `owner`'s type parameters in `ty` with `current_args`,
/// preserving wildcard variance (`Covariant`, `Contravariant`, `Star`) in
/// type-argument positions and occurrence nullability, iteratively over the
/// type DAG without a fixed nesting depth limit.
fn substitute_owner_type_args<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    current_args: &[TypeArg<'db>],
) -> Type<'db> {
    if current_args.is_empty() || !ty.has_type_param(db) {
        return ty;
    }
    let mut mapped: FxHashMap<Type<'db>, Type<'db>> = FxHashMap::default();
    let mut stack: Vec<(Type<'db>, bool)> = vec![(ty, false)];
    let is_owner_param = |t: Type<'db>| -> Option<u16> {
        match t.kind(db) {
            TypeKind::TypeParam {
                owner: tp_owner,
                index,
            } if *tp_owner == owner && !t.is_capture_placeholder_of(db, owner) => Some(*index),
            _ => None,
        }
    };
    while let Some((cur, expanded)) = stack.pop() {
        if mapped.contains_key(&cur) {
            continue;
        }
        // O(1) bitflag prune: a node with no descendant type parameter can
        // never change under substitution (no repeated subtree walks).
        if !cur.has_type_param(db) {
            mapped.insert(cur, cur);
            continue;
        }
        if !expanded {
            stack.push((cur, true));
            let mut push = |child: Type<'db>| {
                if !mapped.contains_key(&child) {
                    stack.push((child, false));
                }
            };
            if let Some(ew) = cur.warning_enhancement(db) {
                push(ew.ty);
            }
            match cur.kind(db) {
                TypeKind::Applied { args, outer, .. } => {
                    for arg in args.iter() {
                        if let Some(inner) = arg.inner()
                            && is_owner_param(inner).is_none()
                        {
                            push(inner);
                        }
                    }
                    if let Some(o) = outer {
                        push(*o);
                    }
                }
                TypeKind::Array(elem) => push(*elem),
                TypeKind::Intersection(parts) => {
                    for &p in parts.iter() {
                        push(p);
                    }
                }
                TypeKind::Function {
                    receiver,
                    params,
                    ret,
                    ..
                } => {
                    if let Some(r) = receiver {
                        push(*r);
                    }
                    for &p in params.iter() {
                        push(p);
                    }
                    push(*ret);
                }
                TypeKind::Flexible { lower, upper } => {
                    push(*lower);
                    push(*upper);
                }
                captured @ TypeKind::Captured { .. } => {
                    for bound in captured.capture_bounds() {
                        if !bound.is_capture_placeholder_of(db, owner) {
                            push(bound);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let get = |t: Type<'db>| mapped.get(&t).copied().unwrap_or(t);
        let nullability = cur.nullability(db);
        let warning = cur
            .warning_enhancement(db)
            .map(|ew| vlie_type_model::WarningEnhancement {
                ty: get(ew.ty),
                origin: ew.origin,
            });
        let result = match cur.kind(db) {
            TypeKind::TypeParam { .. } => match is_owner_param(cur) {
                Some(index) => {
                    let leaf = match current_args.get(index as usize) {
                        Some(TypeArg::Invariant(t) | TypeArg::Covariant(t)) => {
                            apply_occurrence_nullability(db, *t, nullability)
                        }
                        Some(TypeArg::Contravariant(_) | TypeArg::Star) => {
                            apply_occurrence_nullability(db, object_type(db, view), nullability)
                        }
                        None => cur,
                    };
                    match warning {
                        Some(ew) => leaf.with_warning_enhancement(db, ew.ty, ew.origin),
                        None => leaf,
                    }
                }
                None => match warning {
                    Some(ew) => cur.with_warning_enhancement(db, ew.ty, ew.origin),
                    None => cur,
                },
            },
            TypeKind::Applied { base, args, outer } => {
                let new_args: Box<[TypeArg<'db>]> = args
                    .iter()
                    .map(|arg| match arg {
                        TypeArg::Invariant(t) => match is_owner_param(*t) {
                            Some(index) => {
                                let occ = t.nullability(db);
                                match current_args.get(index as usize) {
                                    Some(TypeArg::Invariant(inner)) => TypeArg::Invariant(
                                        apply_occurrence_nullability(db, *inner, occ),
                                    ),
                                    Some(TypeArg::Covariant(inner)) => TypeArg::Covariant(
                                        apply_occurrence_nullability(db, *inner, occ),
                                    ),
                                    Some(TypeArg::Contravariant(inner)) => TypeArg::Contravariant(
                                        apply_occurrence_nullability(db, *inner, occ),
                                    ),
                                    Some(TypeArg::Star) => TypeArg::Star,
                                    None => TypeArg::Invariant(*t),
                                }
                            }
                            None => TypeArg::Invariant(get(*t)),
                        },
                        TypeArg::Covariant(t) => match is_owner_param(*t) {
                            Some(index) => {
                                let occ = t.nullability(db);
                                match current_args.get(index as usize) {
                                    Some(TypeArg::Invariant(inner) | TypeArg::Covariant(inner)) => {
                                        TypeArg::Covariant(apply_occurrence_nullability(
                                            db, *inner, occ,
                                        ))
                                    }
                                    Some(TypeArg::Contravariant(_) | TypeArg::Star) => {
                                        TypeArg::Star
                                    }
                                    None => TypeArg::Covariant(*t),
                                }
                            }
                            None => TypeArg::Covariant(get(*t)),
                        },
                        TypeArg::Contravariant(t) => match is_owner_param(*t) {
                            Some(index) => {
                                let occ = t.nullability(db);
                                match current_args.get(index as usize) {
                                    Some(
                                        TypeArg::Invariant(inner) | TypeArg::Contravariant(inner),
                                    ) => TypeArg::Contravariant(apply_occurrence_nullability(
                                        db, *inner, occ,
                                    )),
                                    Some(TypeArg::Covariant(_) | TypeArg::Star) => TypeArg::Star,
                                    None => TypeArg::Contravariant(*t),
                                }
                            }
                            None => TypeArg::Contravariant(get(*t)),
                        },
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect();
                Type::new_with_warning(
                    db,
                    TypeKind::Applied {
                        base: *base,
                        args: new_args,
                        outer: outer.map(get),
                    },
                    nullability,
                    warning,
                )
            }
            TypeKind::Array(elem) => {
                Type::new_with_warning(db, TypeKind::Array(get(*elem)), nullability, warning)
            }
            TypeKind::Intersection(parts) => Type::new_with_warning(
                db,
                TypeKind::Intersection(parts.iter().map(|&p| get(p)).collect()),
                nullability,
                warning,
            ),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => Type::new_with_warning(
                db,
                TypeKind::Function {
                    receiver: receiver.map(get),
                    params: params.iter().map(|&p| get(p)).collect(),
                    ret: get(*ret),
                    suspend: *suspend,
                },
                nullability,
                warning,
            ),
            TypeKind::Flexible { lower, upper } => Type::new_with_warning(
                db,
                TypeKind::Flexible {
                    lower: get(*lower),
                    upper: get(*upper),
                },
                nullability,
                warning,
            ),
            captured @ TypeKind::Captured { .. } => {
                let kind = captured.map_capture_bounds(|bound| {
                    if bound.is_capture_placeholder_of(db, owner) {
                        bound
                    } else {
                        get(bound)
                    }
                });
                Type::new_with_warning(db, kind, nullability, warning)
            }
            _ => cur,
        };
        mapped.insert(cur, result);
    }
    mapped.get(&ty).copied().unwrap_or(ty)
}

fn apply_occurrence_nullability<'db>(
    db: &'db dyn Db,
    replacement: Type<'db>,
    occurrence: vlie_type_model::Nullability,
) -> Type<'db> {
    use vlie_type_model::Nullability;
    match occurrence {
        Nullability::Nullable => replacement.or_null(db),
        Nullability::Unknown
            if replacement.nullability(db) != Nullability::Nullable
                || matches!(replacement.kind(db), TypeKind::InferVar { .. }) =>
        {
            replacement.with_platform_occurrence(db)
        }
        _ => replacement,
    }
}

pub(super) fn local_supertypes<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    current_args: &[TypeArg<'db>],
) -> Option<BodySupertypes<'db>> {
    if !matches!(tid.origin(db), DeclOrigin::Local { .. }) {
        return None;
    }
    let (func, local_index) = vlie_hir_queries::declaring_body(db, tid)?;
    let file = func.file(db);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file);
    let sf = db.lookup_file(file)?;
    let bwsm = vlie_hir_queries::function_body(db, func);
    let info = bwsm.body.local_classes.get(local_index as usize)?;
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let enclosing = lexically_enclosing_class(db, tid);
    let own_params: Vec<(&str, u16)> = info
        .type_params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
        .collect();
    let local_lookup = |name: &str| -> Option<BodyTypeName<'db>> {
        header_scope_name(db, view, &fim, tid, name).map(SignatureTypeName::body_type_name)
    };
    let enclosing_ctx = enclosing.map(|e| (&[][..], e));
    let resolve = |tr: &vlie_item_tree::TypeRef| -> Type<'db> {
        let resolved = resolve_supertype_clause(
            db,
            &fim,
            tr,
            &own_params,
            tid,
            enclosing_ctx,
            Some(&local_lookup),
        );
        substitute_owner_type_args(db, view, tid, resolved, current_args)
    };
    let resolve_for_base = |tr: &vlie_item_tree::TypeRef, target: TypeId<'db>| -> Type<'db> {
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
        substitute_owner_type_args(db, view, tid, resolved, current_args)
    };
    let enum_supertype = |sup: TypeId<'db>| {
        let self_ty = Type::new(
            db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        );
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_declaration_index::canonical_in_view(db, view, sup),
                args: Box::new([TypeArg::Invariant(self_ty)]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        )
    };
    let written_super = info.superclass.as_ref().map(|tr| (tr, resolve(tr)));
    let written_ifaces: Vec<(&vlie_item_tree::TypeRef, Type<'db>)> =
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
                vlie_item_tree::ClassKind::Enum => {
                    vlie_declaration_index::resolve_type_id_from(db, file, "java.lang", "Enum")
                        .map(enum_supertype)
                }
                vlie_item_tree::ClassKind::Record => {
                    vlie_declaration_index::resolve_type_id_from(db, file, "java.lang", "Record")
                        .map(|rec| {
                            Type::new(
                                db,
                                TypeKind::Applied {
                                    base: vlie_declaration_index::canonical_in_view(db, view, rec),
                                    args: Box::new([]),
                                    outer: None,
                                },
                                vlie_type_model::Nullability::NotNull,
                            )
                        })
                }
                vlie_item_tree::ClassKind::Interface if info.interfaces.is_empty() => {
                    Some(implicit_superclass(db, view))
                }
                vlie_item_tree::ClassKind::Interface
                | vlie_item_tree::ClassKind::AnnotationDecl => None,
                _ => Some(implicit_superclass(db, view)),
            }
        });
        if info.kind == vlie_item_tree::ClassKind::AnnotationDecl
            && let Some(ann) = vlie_declaration_index::resolve_type_id_from(
                db,
                file,
                "java.lang.annotation",
                "Annotation",
            )
        {
            iface_tys.push(Type::new(
                db,
                TypeKind::Applied {
                    base: vlie_declaration_index::canonical_in_view(db, view, ann),
                    args: Box::new([]),
                    outer: None,
                },
                vlie_type_model::Nullability::NotNull,
            ));
        }
        return Some(BodySupertypes {
            superclass,
            interfaces: iface_tys,
            complete,
        });
    }
    let written: Vec<(&vlie_item_tree::TypeRef, Type<'db>)> =
        written_super.into_iter().chain(written_ifaces).collect();
    let resolved_super = vlie_name_resolution::resolved_superclass(db, tid);
    let resolved_ifaces = vlie_name_resolution::resolved_interfaces(db, tid);
    // JLS 8.9: a local enum implicitly extends `Enum<E>` parameterized by itself.
    let superclass = resolved_super.map(|sup| {
        if info.kind == vlie_item_tree::ClassKind::Enum && info.superclass.is_none() {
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
        complete: vlie_name_resolution::resolved_supertypes_complete(db, tid),
    })
}

/// Whether `tid` is an anonymous class whose creation writes its base type's
/// arguments as a diamond, `new Box<>() {}`.
pub fn is_diamond_anonymous<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    if !matches!(tid.origin(db), DeclOrigin::Anonymous { .. }) {
        return false;
    }
    vlie_hir_queries::declaring_body(db, tid).is_some_and(|(func, anon_index)| {
        vlie_hir_queries::function_body(db, func)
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
pub fn unsettled_diamond<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    base: TypeId<'db>,
    outer: Option<Type<'db>>,
    nullability: vlie_type_model::Nullability,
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
                vlie_type_model::TypeFlags::HAS_ERROR | vlie_type_model::TypeFlags::HAS_INFER_VAR,
            ))
}

/// Where a type in a signature of a local or anonymous class is written,
/// which decides the scopes its simple names are read in (JLS 6.3, 8.1.4).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SignatureScope {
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
    pub(crate) fn of(place: vlie_hir_queries::BodyClassSignaturePlace) -> Self {
        match place {
            vlie_hir_queries::BodyClassSignaturePlace::TypeParameterBound
            | vlie_hir_queries::BodyClassSignaturePlace::SupertypeClause => SignatureScope::Header,
            vlie_hir_queries::BodyClassSignaturePlace::Member => SignatureScope::Members,
        }
    }
}

/// What a simple type name in a signature of a local or anonymous class
/// names, as [`body_class_signature_name`] reads it.
#[derive(Copy, Clone, Debug)]
pub enum SignatureTypeName<'db> {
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
    pub fn body_type_name(self) -> BodyTypeName<'db> {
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
pub fn body_class_signature_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    class: TypeId<'db>,
    scope: SignatureScope,
    name: &str,
) -> Option<SignatureTypeName<'db>> {
    let scoped = body_class_lexical_name(db, view, fim, class, scope, name);
    scoped.or_else(|| {
        let bare = vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new(name));
        let tid = vlie_name_resolution::resolve_type_ref_to_id(db, fim, &bare)?;
        (!matches!(tid.origin_ref(db), DeclOrigin::Error)).then_some(SignatureTypeName::Class(tid))
    })
}

/// A name in a body class's lexical signature scope. Import and alias
/// expansion belong to the written-type resolver when this lookup misses.
pub fn body_class_lexical_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    class: TypeId<'db>,
    scope: SignatureScope,
    name: &str,
) -> Option<SignatureTypeName<'db>> {
    match scope {
        SignatureScope::Header => header_scope_name(db, view, fim, class, name),
        SignatureScope::Members => members_scope_name(db, view, fim, class, name),
    }
}

/// Resolve a type in a member signature of a local or anonymous class,
/// including the class's lexical type declarations and type parameters.
pub fn resolve_body_class_member_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    class: TypeId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
) -> Type<'db> {
    resolve_body_class_member_type_with_params(db, view, fim, class, type_ref, None)
}

/// Resolve a body-class member signature with the member's own type
/// parameters in scope ahead of the class's lexical scope.
pub fn resolve_body_class_member_type_with_params<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    class: TypeId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    own: crate::type_resolve::EnclosingTypeParams<'_, 'db>,
) -> Type<'db> {
    resolve_body_class_type_with_params(
        db,
        view,
        fim,
        class,
        type_ref,
        own,
        SignatureScope::Members,
    )
}

/// Resolve a written type in the selected signature scope of a body class,
/// keeping its lexical enclosing instance separate from the member's own
/// type parameters.
pub fn resolve_body_class_type_with_params<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    class: TypeId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    own: crate::type_resolve::EnclosingTypeParams<'_, 'db>,
    scope: SignatureScope,
) -> Type<'db> {
    let lookup = |name: &str| {
        body_class_lexical_name(db, view, fim, class, scope, name)
            .map(SignatureTypeName::body_type_name)
    };
    let lexical = match scope {
        SignatureScope::Header => lexically_enclosing_class(db, class),
        SignatureScope::Members => Some(class),
    };
    // A classifier found by lexical lookup still needs the enclosing
    // instance's arguments (JLS 8.1.3, 6.5.5.1).
    crate::type_resolve::resolve_type_ref_with_optional_type_params_scoped(
        db,
        fim,
        type_ref,
        own,
        lexical.map(|class| (&[][..], class)),
        Some(&lookup),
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
    fim: &vlie_name_resolution::FileImportMap<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<SignatureTypeName<'db>> {
    if matches!(class.origin_ref(db), DeclOrigin::Local { .. })
        && class.fqn(db).class_path.last().map(|n| n.as_str()) == Some(name)
    {
        return Some(SignatureTypeName::Class(class));
    }
    let own = vlie_hir_queries::class_type_params(db, view, class);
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
    fim: &vlie_name_resolution::FileImportMap<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<SignatureTypeName<'db>> {
    let mut current = Some(class);
    let mut parameters = vlie_declaration_index::TypeParameterScope::for_file(db, fim.file);
    while let Some(c) = current.filter(|c| vlie_hir_queries::is_local_or_anonymous(db, *c)) {
        if matches!(c.origin(db), DeclOrigin::Local { .. })
            && c.fqn(db).class_path.last().map(|n| n.as_str()) == Some(name)
        {
            return Some(SignatureTypeName::Class(c));
        }
        let own = vlie_hir_queries::class_type_params(db, view, c);
        if parameters.includes()
            && let Some(index) = type_param_index(own.iter().map(|tp| tp.name.as_str()), name)
        {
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
        let declaring = vlie_hir_queries::declaring_body(db, c).map(|(func, _)| func);
        let leaves_body = next.is_none_or(|n| {
            vlie_hir_queries::declaring_body(db, n).map(|(func, _)| func) != declaring
        });
        if leaves_body
            && let Some(func) = declaring
            && let Some((params, owner)) = crate::declared_bounds::function_type_params(db, func)
            && let Some(index) = type_param_index(params.iter().map(|tp| tp.name.as_str()), name)
        {
            return Some(SignatureTypeName::TypeVariable { owner, index });
        }
        parameters = parameters.outside(db, view, c);
        current = next;
    }
    std::iter::successors(current, |c| {
        vlie_declaration_index::enclosing_class_type_id_in(db, view, *c)
    })
    .find_map(|c| {
        let includes = parameters.includes();
        parameters = parameters.outside(db, view, c);
        let own = vlie_hir_queries::class_type_params(db, view, c);
        if includes
            && let Some(index) = type_param_index(own.iter().map(|tp| tp.name.as_str()), name)
        {
            return Some(match declared_nested_type_in(db, view, c, name) {
                Some(tid) => SignatureTypeName::Class(tid),
                None => SignatureTypeName::TypeVariable { owner: c, index },
            });
        }
        if let Some(tid) = declared_nested_type_in(db, view, c, name) {
            return Some(SignatureTypeName::Class(tid));
        }
        // A member type the named class inherits from two supertypes is
        // ambiguous there (JLS 8.5), while `nested_type_in` returns `None`
        // for ambiguous lookups.
        let inherited = vlie_name_resolution::inherited_nested_types_in(db, view, c, name);
        match inherited.as_slice() {
            [(tid, _)] => Some(SignatureTypeName::Class(*tid)),
            [(tid, _), _, ..] => Some(SignatureTypeName::Ambiguous(*tid)),
            [] => None,
        }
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
    let (creator, index) = vlie_hir_queries::declaring_body(db, class)?;
    let bwsm = vlie_hir_queries::function_body(db, creator);
    let at = declaration_start(db, class, &bwsm.body, index)?;
    local_class_in_body(db, creator, &bwsm.body, name, Some(at))
}

/// Where the local or anonymous class `class`, at `index` among the classes
/// of its kind that `body` declares, is declared.
fn declaration_start<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    body: &vlie_hir_queries::Body<'db>,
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
pub fn body_declaration_position<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
) -> Option<rowan::TextSize> {
    let (func, index) = declared_in_body(db, class)?;
    let bwsm = vlie_hir_queries::function_body(db, func);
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
pub fn body_scope_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    func: vlie_hir_queries::FunctionLoc<'db>,
    body: &vlie_hir_queries::Body<'db>,
    parameters: vlie_declaration_index::TypeParameterScope,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<crate::type_resolve::BodyTypeName<'db>> {
    use crate::type_resolve::BodyTypeName;
    let local = local_class_in_body(db, func, body, name, at);
    if !body.anonymous_classes.is_empty()
        && let Some(at) = at
        && let Some(file) = db.lookup_file(func.file(db))
        && file.language(db).is_kotlin()
    {
        let imports = vlie_name_resolution::file_import_map(db, file);
        if let Some((range, class)) = vlie_name_resolution::kotlin_supertype_argument_classifiers(
            db, &imports, func, body, name, at,
        )
        .into_iter()
        .next()
        {
            let local_inside = local
                .and_then(|local| vlie_hir_queries::declaring_body(db, local))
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
    let mut parameters = parameters;
    let mut class = inner_class_of(db, func);
    while let Some(current) = class.filter(|c| vlie_hir_queries::is_local_or_anonymous(db, *c)) {
        let own = vlie_hir_queries::class_type_params(db, view, current);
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
            let declaring_body = vlie_hir_queries::function_body(db, declaring);
            let declared = declaration_start(db, current, &declaring_body.body, index);
            if let Some(found) =
                local_class_in_body(db, declaring, &declaring_body.body, name, declared)
            {
                return Some(BodyTypeName::Class(found));
            }
        }
        parameters = if parameters == vlie_declaration_index::TypeParameterScope::Captured
            && matches!(current.origin_ref(db), DeclOrigin::Local { .. })
            && declared_in_body(db, current).is_none()
            && vlie_hir_queries::local_class_item(db, current).is_some_and(|cls| {
                let is_kotlin = match current.origin_ref(db) {
                    DeclOrigin::Local { file, .. } => db
                        .lookup_file(*file)
                        .is_some_and(|sf| sf.language(db).is_kotlin()),
                    _ => false,
                };
                if is_kotlin {
                    !cls.modifiers.contains(vlie_item_tree::Modifiers::INNER)
                } else {
                    cls.kind != vlie_item_tree::ClassKind::Class
                        || cls.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
                }
            }) {
            parameters.without_capture()
        } else {
            parameters.outside(db, view, current)
        };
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
    func: vlie_hir_queries::FunctionLoc<'db>,
    body: &vlie_hir_queries::Body<'db>,
    name: &str,
    at: rowan::TextSize,
) -> Option<TypeId<'db>> {
    let parameters = vlie_declaration_index::TypeParameterScope::Hidden;
    match body_scope_name(db, view, func, body, parameters, name, Some(at))? {
        crate::type_resolve::BodyTypeName::Class(class) => Some(class),
        crate::type_resolve::BodyTypeName::TypeVariable { .. } => None,
    }
}

/// The body that declares the local or anonymous class `class` as one of
/// its statements or expressions, with the class's index there, or `None`
/// for a member type of another local or anonymous class, whose scope is
/// that class's body.
fn declared_in_body<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
) -> Option<(vlie_hir_queries::FunctionLoc<'db>, u32)> {
    let (func, index) = vlie_hir_queries::declaring_body(db, class)?;
    if matches!(class.origin(db), DeclOrigin::Local { .. }) {
        let body = vlie_hir_queries::function_body(db, func);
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
    func: vlie_hir_queries::FunctionLoc<'db>,
    body: &vlie_hir_queries::Body<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    // Only a class declared directly in the body is nameable here: JLS
    // §8.1.3 scopes a *member* type of a local class to that class's own
    // body, and member types share this list (see
    // `LocalClassInfo::parent_local_index`), as is a member type of an
    // anonymous class (`parent_anonymous_index`).
    let named = |lc: &vlie_hir_queries::LocalClassInfo| {
        lc.parent_local_index.is_none()
            && lc.parent_anonymous_index.is_none()
            && lc.name.as_str() == name
    };
    let Some(at) = at else {
        let local_index = body.local_classes.iter().position(named)?;
        return vlie_hir_queries::local_class_type_id(db, body, func, local_index as u32);
    };
    let sites = vlie_hir_queries::body_sites(db, func);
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
    vlie_hir_queries::local_class_type_id(db, body, func, found)
}

/// The class an anonymous class's creation names and extends, whose
/// constructor the creation's arguments select (JLS 15.9.3, 15.9.5), or
/// `None` when the creation names an interface, whose anonymous class takes
/// no arguments, or names nothing that resolved. A creation naming `Object`
/// itself reads as one that resolved to nothing, so it is `None` too.
pub fn anonymous_class_superclass<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<Type<'db>> {
    // The creation reads its clause as written: the diamond's arguments are
    // what its own inference is about to infer.
    let BodySupertypes {
        superclass,
        interfaces,
        ..
    } = anonymous_clause_supertypes(db, tid, false)?;
    let superclass = superclass?;
    let view = vlie_hir_queries::declaring_body(db, tid)
        .map_or(vlie_declaration_index::ClassViewKey::POOL, |(func, _)| {
            vlie_declaration_index::ClassViewKey::of_file(db, func.file(db))
        });
    (interfaces.is_empty() && superclass != object_type(db, view)).then_some(superclass)
}

/// The interface an anonymous class's creation names and implements, as
/// written, or `None` when the creation names a class.
pub fn anonymous_class_interface<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<Type<'db>> {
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
pub fn anonymous_declaration_supertype<'db>(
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
pub(super) fn anonymous_supertypes<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
) -> Option<BodySupertypes<'db>> {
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
    let (func, anon_index) = vlie_hir_queries::declaring_body(db, tid)?;
    let file = func.file(db);
    // The clause is read as its declaring file's compilation reads it.
    let view = ClassViewKey::of_file(db, file);
    let sf = db.lookup_file(file)?;
    let bwsm = vlie_hir_queries::function_body(db, func);
    let info = bwsm.body.anonymous_classes.get(anon_index as usize)?;
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let enclosing = lexically_enclosing_class(db, tid);
    let enclosing_ctx = enclosing.map(|e| (&[][..], e));
    let owner = enclosing.unwrap_or(tid);
    let local_lookup = |name: &str| -> Option<BodyTypeName<'db>> {
        header_scope_name(db, view, &fim, tid, name).map(SignatureTypeName::body_type_name)
    };
    let resolve_for_base = |tr: &vlie_item_tree::TypeRef, target: TypeId<'db>| -> Type<'db> {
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
            .then(|| {
                vlie_inference_interface::body_inference_hooks::anonymous_supertype(
                    db, func, anon_index,
                )
            })
            .flatten()
            .filter(|t| matches!(t.kind(db), TypeKind::Applied { .. }));
        let complete = recorded.is_some_and(|ty| !info.diamond || is_settled_diamond(db, view, ty));
        return Some(BodySupertypes {
            superclass: recorded.or_else(|| Some(implicit_superclass(db, view))),
            interfaces: Vec::new(),
            complete,
        });
    }
    let resolved_super = vlie_name_resolution::resolved_superclass(db, tid);
    let resolved_ifaces = vlie_name_resolution::resolved_interfaces(db, tid);
    if info.is_enum_constant_body() {
        return Some(BodySupertypes {
            superclass: resolved_super
                .map(|sup| applied_for_edge(db, view, sup, &[], &resolve_for_base)),
            interfaces: Vec::new(),
            complete: vlie_name_resolution::resolved_supertypes_complete(db, tid),
        });
    }
    let has_written_base = !(fim.language.is_kotlin()
        && matches!(info.base_type, vlie_item_tree::TypeRef::Error)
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
                    .then(|| {
                        vlie_inference_interface::body_inference_hooks::anonymous_supertype(
                            db, func, anon_index,
                        )
                    })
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
    let other_resolved: Vec<(&vlie_item_tree::TypeRef, Type<'db>)> = info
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
    let mut written: Vec<(&vlie_item_tree::TypeRef, Type<'db>)> = base_ty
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
            .then(|| vlie_inference_interface::body_inference_hooks::anonymous_supertype(db, func, anon_index))
            .flatten()
            .filter(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == edge));
        written.push((
            &info.base_type,
            recorded.unwrap_or_else(|| {
                unsettled_diamond(db, view, edge, None, vlie_type_model::Nullability::NotNull)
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
        complete: vlie_name_resolution::resolved_supertypes_complete(db, tid),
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
        .is_some_and(|sf| sf.language(db) == vlie_core::Language::Java);
    let view = ClassViewKey::of_file(db, file);
    Some(
        body.types()
            .map(|ty| {
                let ty = if ty.nullability(db) == vlie_type_model::Nullability::NotNull {
                    ty
                } else {
                    ty.with_top_nullability(db, vlie_type_model::Nullability::NotNull)
                };
                let raw = names_raw
                    && matches!(ty.kind(db), TypeKind::Applied { base, args, .. }
                        if args.is_empty() && own_type_param_count(db, view, *base) > 0);
                (ty, raw)
            })
            .collect(),
    )
}

pub mod raw;
pub use raw::*;
