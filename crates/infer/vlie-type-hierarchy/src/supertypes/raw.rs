// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rawness checks, supertype views, erasure, and parameterized supertypes.

use super::*;

/// The enclosing instance class of a member class, including members of
/// Java body classes. A class declared directly in a block is not a member
/// (JLS 4.8), so its lexical enclosing class supplies no raw member type.
pub(crate) fn enclosing_member_instance_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Option<TypeId<'db>> {
    if let DeclOrigin::Local { file, .. } = class.origin_ref(db)
        && db
            .lookup_file(*file)
            .is_some_and(|sf| sf.language(db) == vlie_core::Language::Java)
    {
        let (func, index) = vlie_hir_queries::declaring_body(db, class)?;
        let body = &vlie_hir_queries::function_body(db, func).body;
        let info = body.local_classes.get(index as usize)?;
        if !vlie_hir_queries::is_inner_body_class(db, class) {
            return None;
        }
        if let Some(parent) = info.parent_local_index {
            return vlie_hir_queries::local_class_type_id(db, body, func, parent);
        }
        return info
            .parent_anonymous_index
            .map(|parent| vlie_hir_queries::anonymous_class_type_id(db, func, parent));
    }
    vlie_declaration_index::enclosing_instance_class_in(db, view, class)
}

/// Whether `class` is generic in the sense raw types read it (JLS 4.8): it
/// declares type parameters, or it is an inner class of a class that does,
/// so its instances depend on the enclosing class's arguments too.
pub fn is_generic_class<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, class: TypeId<'db>) -> bool {
    std::iter::successors(Some(class), |c| {
        enclosing_member_instance_class(db, view, *c)
    })
    .any(|c| !vlie_hir_queries::class_type_params(db, view, c).is_empty())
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
    if args.is_empty() && !vlie_hir_queries::class_type_params(db, view, *base).is_empty() {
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
        if args.is_empty() && !vlie_hir_queries::class_type_params(db, view, *base).is_empty() {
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
pub enum SupertypeView<'db> {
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
pub fn supertype_view<'db>(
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
                .is_some_and(|sf| sf.language(db) == vlie_core::Language::Java),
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
    ) && !vlie_declaration_index::is_kotlin_builtin(class.fqn_ref(db))
    {
        return None;
    }
    let decl = type_decl_in(db, view, class);
    let java_raw_clauses = matches!(
        class.origin_ref(db),
        DeclOrigin::Source(_) | DeclOrigin::Bytecode
    ) && names_java_raw_types(db, class);
    vlie_name_resolution::direct_supertypes_in(db, view, class)
        .iter()
        .find_map(|sup| {
            let next: Option<Box<[TypeArg<'db>]>> = args.and_then(|args| {
                let clause = decl.supertype_type_args(db, sup);
                if java_raw_clauses
                    && clause.is_empty()
                    && !vlie_hir_queries::class_type_params(db, view, sup).is_empty()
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
/// (see [`vlie_hir_queries::class_type_params`]).
pub(super) fn own_type_param_count<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> usize {
    vlie_hir_queries::class_type_params(db, view, class).len()
}

/// The class whose body immediately contains the declaration of `class`
/// (JLS 8.1.3, 6.3): a member class's declaring class, a member class of a
/// local or anonymous class that class, and for a local or anonymous class
/// in a method body the class declaring that method, which may be local or
/// anonymous itself.
pub fn lexically_enclosing_class<'db>(db: &'db dyn Db, class: TypeId<'db>) -> Option<TypeId<'db>> {
    if !vlie_hir_queries::is_local_or_anonymous(db, class) {
        return vlie_declaration_index::enclosing_class_type_id(db, class);
    }
    let (func, index) = vlie_hir_queries::declaring_body(db, class)?;
    if matches!(class.origin(db), DeclOrigin::Local { .. }) {
        let body = &vlie_hir_queries::function_body(db, func).body;
        let info = body.local_classes.get(index as usize)?;
        if let Some(parent) = info.parent_local_index {
            return vlie_hir_queries::local_class_type_id(db, body, func, parent);
        }
        if let Some(anon_index) = info.parent_anonymous_index {
            return Some(vlie_hir_queries::anonymous_class_type_id(
                db, func, anon_index,
            ));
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
pub fn object_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
) -> Type<'db> {
    match vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang", "Object") {
        Some(tid) => Type::new(
            db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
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
pub fn type_arg_from_supertype_arg<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: Option<TypeId<'db>>,
    current_args: &[TypeArg<'db>],
    arg: &vlie_declaration_types::SupertypeTypeArg<'db>,
) -> TypeArg<'db> {
    match arg {
        // A type without arguments has none to forward, so where rawness
        // doesn't erase them the supertypes' arguments are unknown rather
        // than `?`: a `LinkedHashMap` so built is a `Map` of unknown
        // arguments, which a `Map<String, Object>` takes by unchecked
        // conversion.
        vlie_declaration_types::SupertypeTypeArg::OwnTypeParam(idx) => current_args
            .get(*idx as usize)
            .cloned()
            .unwrap_or_else(|| TypeArg::Invariant(Type::new_error(db))),
        vlie_declaration_types::SupertypeTypeArg::Concrete(tid, nested, written_enclosing) => {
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
                            crate::type_resolve::enclosing_type_of(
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
                None => crate::type_resolve::enclosing_type_of(db, view, *tid, None, Some(class))
                    .map(|o| {
                        vlie_type_views::owner_subst::substitute_owner_type_params(
                            db,
                            class,
                            o,
                            &crate::type_resolve::type_args_as_types(db, class, current_args),
                            None,
                        )
                    }),
            });
            let ty = Type::new(
                db,
                TypeKind::Applied {
                    base: *tid,
                    args,
                    outer,
                },
                vlie_type_model::Nullability::Unknown,
            );
            TypeArg::Invariant(
                vlie_type_views::platform_reading::canonicalize_type_in_view(db, view, ty),
            )
        }
        // Left as the enclosing class's parameter, which reading the
        // supertype through the subclass's enclosing type then replaces.
        vlie_declaration_types::SupertypeTypeArg::EnclosingTypeParam { owner, index } => {
            TypeArg::Invariant(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: *owner,
                    index: *index,
                },
                vlie_type_model::Nullability::NotNull,
            ))
        }
        vlie_declaration_types::SupertypeTypeArg::Array(element) => {
            let element = match element.as_ref() {
                vlie_declaration_types::SupertypeTypeArg::Primitive(p) => {
                    crate::type_resolve::primitive_type(db, *p)
                }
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
                vlie_type_model::Nullability::Unknown,
            );
            TypeArg::Invariant(
                vlie_type_views::platform_reading::canonicalize_type_in_view(db, view, ty),
            )
        }
        vlie_declaration_types::SupertypeTypeArg::Extends(bound)
        | vlie_declaration_types::SupertypeTypeArg::Super(bound) => {
            // An unknown bound leaves the argument unknown, and a bound that is
            // itself a wildcard says nothing beyond `?`.
            let bound_ty = match type_arg_from_supertype_arg(db, view, class, current_args, bound) {
                TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Error) => {
                    return TypeArg::Invariant(t);
                }
                TypeArg::Invariant(t) => t,
                _ => return TypeArg::Star,
            };
            if matches!(arg, vlie_declaration_types::SupertypeTypeArg::Extends(_)) {
                TypeArg::Covariant(bound_ty)
            } else {
                TypeArg::Contravariant(bound_ty)
            }
        }
        vlie_declaration_types::SupertypeTypeArg::Stated { nullable, ty } => {
            // A type parameter's argument keeps its own nullness unless the
            // clause adds `null` to it.
            let stated = |t: Type<'db>| match t.kind(db) {
                TypeKind::Error
                | TypeKind::Primitive(_)
                | TypeKind::Unit
                | TypeKind::IntegerLiteral(_) => t,
                kind if *nullable => {
                    Type::new(db, kind.clone(), vlie_type_model::Nullability::Nullable)
                }
                kind => Type::new(db, kind.clone(), vlie_type_model::Nullability::NotNull),
            };
            match type_arg_from_supertype_arg(db, view, class, current_args, ty) {
                TypeArg::Invariant(t) => TypeArg::Invariant(stated(t)),
                TypeArg::Covariant(t) => TypeArg::Covariant(stated(t)),
                TypeArg::Contravariant(t) => TypeArg::Contravariant(stated(t)),
                other => other,
            }
        }
        vlie_declaration_types::SupertypeTypeArg::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            let resolve_part = |part: &vlie_declaration_types::SupertypeTypeArg<'db>| {
                match type_arg_from_supertype_arg(db, view, class, current_args, part) {
                    TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => t,
                    TypeArg::Star => Type::new_error(db),
                }
            };
            let receiver_ty = receiver.as_deref().map(resolve_part);
            let param_tys: Box<[Type<'db>]> = params.iter().map(resolve_part).collect();
            let ret_ty = resolve_part(ret);
            if view.source_view() != vlie_declaration_index::SourceView::Declared {
                let arity =
                    usize::from(receiver_ty.is_some()) + param_tys.len() + usize::from(*suspend);
                let fn_name = format!("Function{arity}");
                if let Some(fn_tid) = vlie_declaration_index::resolve_type_id_in_view(
                    db,
                    view,
                    "kotlin.jvm.functions",
                    &fn_name,
                ) {
                    let mut jvm_args: Vec<TypeArg<'db>> = receiver_ty
                        .into_iter()
                        .chain(param_tys.iter().copied())
                        .map(TypeArg::Contravariant)
                        .collect();
                    if *suspend {
                        let cont = vlie_declaration_index::resolve_type_id_in_view(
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
                                vlie_type_model::Nullability::Unknown,
                            )
                        })
                        .unwrap_or_else(|| Type::new_error(db));
                        let object = vlie_declaration_index::resolve_type_id_in_view(
                            db,
                            view,
                            "java.lang",
                            "Object",
                        )
                        .map(|obj_tid| {
                            Type::new(
                                db,
                                TypeKind::Applied {
                                    base: obj_tid,
                                    args: Box::new([]),
                                    outer: None,
                                },
                                vlie_type_model::Nullability::Unknown,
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
                        vlie_type_model::Nullability::Unknown,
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
                vlie_type_model::Nullability::Unknown,
            ))
        }
        vlie_declaration_types::SupertypeTypeArg::Wildcard => TypeArg::Star,
        // A type the provider couldn't resolve is one unknown type, which every
        // argument check accepts, unlike a `?`, which meets no invariant
        // argument (JLS 4.10.2). A primitive is never a type argument itself,
        // only an array's element, which the arm above reads.
        vlie_declaration_types::SupertypeTypeArg::Primitive(_)
        | vlie_declaration_types::SupertypeTypeArg::Unresolved => {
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
                vlie_type_model::Nullability::Unknown,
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
pub(super) fn build_applied_with_substitution<'db>(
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
    let super_generic = !vlie_hir_queries::class_type_params(db, view, super_type_id).is_empty();
    let make_raw = || {
        let ty = Type::new(
            db,
            TypeKind::Applied {
                base: super_type_id,
                args: Box::new([]),
                outer: erased_enclosing(db, view, super_type_id),
            },
            vlie_type_model::Nullability::NotNull,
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
        vlie_hir_queries::class_type_params(db, view, super_type_id)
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
            crate::type_resolve::enclosing_type_of(
                db,
                view,
                super_type_id,
                None,
                Some(current_base),
            )
        })
        .map(|o| {
            vlie_type_views::owner_subst::substitute_owner_type_params(
                db,
                current_base,
                o,
                &crate::type_resolve::type_args_as_types(db, current_base, current_args),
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
    let ty = Type::new(db, kind, vlie_type_model::Nullability::NotNull);
    Some((
        crate::type_resolve::substitute_enclosing(db, current_outer, ty),
        false,
    ))
}

/// Whether `view` reads every supertype of a raw type as erased (JLS 4.8), one
/// it reaches through a class without type parameters included, as javac's
/// `Types.supertype` does (`hasErasedSupertypes`). Kotlin has no raw type: to
/// it, a Java `Fixed extends Scale<String>` is a `Scale<String!>` below any
/// raw subclass.
pub(super) fn erases_raw_supertypes(view: ClassViewKey<'_>) -> bool {
    !vlie_type_views::kotlin_view::is_kotlin(view)
}

/// Whether `class`'s clauses name Java types, where a generic class named
/// without arguments is raw (JLS 4.8): a Java source or a class file. A
/// Kotlin type has no raw form.
fn names_java_raw_types(db: &dyn Db, class: TypeId<'_>) -> bool {
    match class.origin_ref(db) {
        DeclOrigin::Source(file) => db
            .lookup_file(*file)
            .is_some_and(|sf| sf.language(db) == vlie_core::Language::Java),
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
pub fn erased_enclosing<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Option<Type<'db>> {
    let enclosing = enclosing_member_instance_class(db, view, class)?;
    let outer = erased_enclosing(db, view, enclosing);
    if outer.is_none() && vlie_hir_queries::class_type_params(db, view, enclosing).is_empty() {
        return None;
    }
    Some(Type::new(
        db,
        TypeKind::Applied {
            base: enclosing,
            args: Box::new([]),
            outer,
        },
        vlie_type_model::Nullability::NotNull,
    ))
}

/// The erasure of the class `class` (JLS 4.6): the class without arguments,
/// with its enclosing type erased too (see [`erased_enclosing`]).
pub fn erased_class_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    nullability: vlie_type_model::Nullability,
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
    let enclosing = enclosing_member_instance_class(db, view, sup)?;
    let file = match class.origin(db) {
        DeclOrigin::Source(file) => file,
        DeclOrigin::Bytecode => {
            let levels = type_decl_in(db, view, class).supertype_enclosing_type_args(db, sup);
            if levels.is_empty() {
                return None;
            }
            let own: Vec<TypeArg<'db>> = (0..vlie_hir_queries::class_type_params(db, view, class)
                .len())
                .filter_map(|index| {
                    let index = u16::try_from(index).ok()?;
                    Some(TypeArg::Invariant(Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner: class,
                            index,
                        },
                        vlie_type_model::Nullability::NotNull,
                    )))
                })
                .collect();
            return Some(signature_outer(db, view, enclosing, &levels, &own));
        }
        _ => return None,
    };
    let sup_name = sup.fqn(db).class_path.last()?.clone();
    let sf = db.lookup_file(file)?;
    let tree = vlie_declaration_index::declarations_in(db, view, sf);
    let item = vlie_declaration_index::class_item_for_fqn(tree, &class.fqn(db))?;
    item.superclass
        .iter()
        .chain(item.interfaces.iter())
        .filter(|r| {
            matches!(r.unannotated(), vlie_item_tree::TypeRef::Named { qualifier, name, .. }
                if !qualifier.is_empty() && name.as_str() == sup_name.as_str())
        })
        .find_map(|r| {
            let fim = vlie_name_resolution::file_import_map(db, sf);
            let ty = crate::type_resolve::resolve_type_ref_with_owner(db, &fim, r, Some(class));
            let ty = vlie_type_views::platform_reading::canonicalize_type_in_view(db, view, ty);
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
/// `crate::type_resolve::enclosing_type_of` gives a non-generic enclosing class.
fn signature_outer<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    levels: &[Arc<[vlie_declaration_types::SupertypeTypeArg<'db>]>],
    own: &[TypeArg<'db>],
) -> Option<Type<'db>> {
    let (args, rest) = levels.split_first()?;
    let outer = enclosing_member_instance_class(db, view, class)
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
        vlie_type_model::Nullability::NotNull,
    ))
}
