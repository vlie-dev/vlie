// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure resolution of written and classfile `TypeRef`s to interned `Type`s.

use vlie_name_resolution::FileImportMap;
use vlie_salsa::Db;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

pub use vlie_type_views::owner_subst::{rename_owner_type_params, substitute_owner_type_params};
pub use vlie_type_views::platform_reading::canonicalize_type_in_view;

/// Enclosing type of.
pub fn enclosing_type_of<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    tid: vlie_salsa::TypeId<'db>,
    qualifier: Option<Type<'db>>,
    lexical: Option<vlie_salsa::TypeId<'db>>,
) -> Option<Type<'db>> {
    let enclosing = vlie_declaration_index::enclosing_instance_class_in(db, view, tid)?;
    if let Some(qualifier) = qualifier {
        return enclosing_type_through(db, view, tid, enclosing, qualifier);
    }
    // When computing `tid`'s own enclosing instance type from inside `tid`
    // (`lexical == Some(tid)`), the enclosing instance is `tid`'s lexically
    // enclosing class `enclosing`, not a superclass instantiation of the same
    // class (`class InverseBidiMap extends AbstractBidiMapTest<V, K>` inside
    // `AbstractBidiMapTest<K, V>`, JLS 8.1.3).
    let scope_start = if lexical == Some(tid) {
        Some(enclosing)
    } else {
        lexical
    };
    let outer = enclosing_type_of(db, view, enclosing, None, scope_start);
    let args = scope_start
        .map(|lexical| enclosing_args_seen_from(db, view, lexical, enclosing))
        .unwrap_or_default();
    if args.is_empty()
        && !vlie_declaration_index::type_decl_in(db, view, enclosing)
            .type_params(db)
            .is_empty()
    {
        return crate::supertypes::erased_enclosing(db, view, tid);
    }
    if args.is_empty() && outer.is_none() {
        return None;
    }
    Some(Type::new(
        db,
        TypeKind::Applied {
            base: enclosing,
            args,
            outer,
        },
        Nullability::NotNull,
    ))
}

/// The type `qualifier` has as `enclosing`, the class declaring the inner
/// class a qualified name or a qualified creation reaches through it (JLS
/// 6.5.5.2, 15.9.2): `qualifier` itself when its class is `enclosing`, or
/// the supertype of `qualifier` that is `enclosing`, since the qualifier's
/// class can inherit the member class. The result is the erasure of
/// `inner`'s enclosing type when `qualifier` is raw or reaches `enclosing`
/// through a raw supertype (JLS 4.8), and `None` when it carries no
/// arguments and no enclosing type.
fn enclosing_type_through<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    inner: vlie_salsa::TypeId<'db>,
    enclosing: vlie_salsa::TypeId<'db>,
    qualifier: Type<'db>,
) -> Option<Type<'db>> {
    let TypeKind::Applied { base, args, .. } = qualifier.kind(db) else {
        return None;
    };
    if crate::supertypes::is_raw_class_type(db, view, qualifier) {
        return crate::supertypes::erased_enclosing(db, view, inner);
    }
    let seen = if *base == enclosing {
        qualifier
    } else {
        let seen_as = crate::supertypes::supertype_view(db, view, *base, args, enclosing)?;
        let crate::supertypes::SupertypeView::Args(args) = seen_as else {
            return crate::supertypes::erased_enclosing(db, view, inner);
        };
        // An inner supertype's own enclosing type comes from the clause that
        // names it, which the parameterized supertype chain reads.
        let outer = vlie_declaration_index::enclosing_instance_class_in(db, view, enclosing)
            .and_then(|_| {
                crate::supertypes::parameterized_supertypes(db, view, qualifier)
                    .iter()
                    .find(|sup| {
                        matches!(sup.kind(db), TypeKind::Applied { base, .. } if *base == enclosing)
                    })
                    .copied()
            })
            .and_then(|sup| match sup.kind(db) {
                TypeKind::Applied { outer, .. } => *outer,
                _ => None,
            });
        Type::new(
            db,
            TypeKind::Applied {
                base: enclosing,
                args,
                outer,
            },
            Nullability::NotNull,
        )
    };
    match seen.kind(db) {
        TypeKind::Applied { args, outer, .. } if args.is_empty() && outer.is_none() => None,
        _ => Some(seen),
    }
}

/// The qualifier of `type_ref` as a type reference of its own, `Out<String>`
/// for `Out<String>.Inner`, when `type_ref` resolved to `tid` and `tid` is an
/// inner class whose enclosing type that qualifier gives. Each resolver
/// resolves it in its own scope, so the qualifier's head is a simple name
/// from the same scope as the whole reference's.
fn written_qualifier<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    tid: vlie_salsa::TypeId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
) -> Option<vlie_item_tree::TypeRef> {
    vlie_declaration_index::enclosing_instance_class_in(db, view, tid)?;
    type_ref.qualifier_type_ref()
}

/// The enclosing type `type_ref`, resolved to the class `tid` in a scope
/// whose innermost class is `lexical`, gives `tid`: the one its written
/// qualifier gives, which `resolve` resolves as a type in that scope, or the
/// one the scope gives the simple name. A qualifier that resolves to no
/// class, as a package does, gives none.
pub fn enclosing_type_of_ref<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    tid: vlie_salsa::TypeId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    lexical: Option<vlie_salsa::TypeId<'db>>,
    resolve: &dyn Fn(&vlie_item_tree::TypeRef) -> Type<'db>,
) -> Option<Type<'db>> {
    match written_qualifier(db, view, tid, type_ref) {
        Some(qualifier) => {
            let qualifier = resolve(&qualifier);
            matches!(qualifier.kind(db), TypeKind::Applied { .. })
                .then(|| enclosing_type_of(db, view, tid, Some(qualifier), lexical))
                .flatten()
        }
        None => {
            // JLS 4.8: a generic inner class named raw (without its own type
            // arguments) is a raw type whose enclosing type is erased too
            // (`Outer.Inner`, not `Outer<E>.Inner`).
            let is_raw_generic = matches!(
                type_ref.unannotated(),
                vlie_item_tree::TypeRef::Named { type_args, .. } if type_args.is_empty()
            ) && !vlie_declaration_index::type_decl_in(db, view, tid)
                .type_params(db)
                .is_empty();
            if is_raw_generic {
                crate::supertypes::erased_enclosing(db, view, tid)
            } else {
                enclosing_type_of(db, view, tid, None, lexical)
            }
        }
    }
}

/// `ty`, a member's type read through a receiver whose enclosing type is
/// `outer`, with each enclosing class's type parameters replaced by the
/// arguments its level of `outer` gives it: on `Outer<String>.Inner<Integer>`,
/// `Outer`'s `T` becomes `String`. The receiver's own class's parameters are
/// left to the caller, which substitutes them from the receiver's `args`.
pub fn substitute_enclosing<'db>(
    db: &'db dyn Db,
    outer: Option<Type<'db>>,
    ty: Type<'db>,
) -> Type<'db> {
    let mut ty = ty;
    let mut level = outer;
    while let Some(enclosing) = level {
        let TypeKind::Applied { base, args, outer } = enclosing.kind(db) else {
            break;
        };
        if !args.is_empty() {
            let solved = type_args_as_types(db, *base, args);
            ty = substitute_owner_type_params(db, *base, ty, &solved, None);
        }
        level = *outer;
    }
    ty
}

/// `args`, which parameterize `owner`, as the types a substitution puts in
/// place of `owner`'s parameters: an exact or `? extends` argument its type.
/// A `? super` or unbounded argument leaves the parameter itself, which
/// assignment then neither confirms nor refutes, because the type javac would
/// capture there has no name here and `Object` would refute what javac
/// accepts.
pub fn type_args_as_types<'db>(
    db: &'db dyn Db,
    owner: vlie_salsa::TypeId<'db>,
    args: &[TypeArg<'db>],
) -> Vec<Type<'db>> {
    args.iter()
        .enumerate()
        .map(|(index, a)| match a {
            TypeArg::Invariant(t) | TypeArg::Covariant(t) => *t,
            TypeArg::Contravariant(_) | TypeArg::Star => Type::new(
                db,
                TypeKind::TypeParam {
                    owner,
                    index: index as u16,
                },
                Nullability::NotNull,
            ),
        })
        .collect()
}

fn class_type_variable<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: Option<vlie_salsa::TypeId<'db>>,
    name: &str,
    nullable: Nullability,
) -> Type<'db> {
    let Some(class) = class else {
        return Type::new_error(db);
    };
    if let Some(index) = vlie_hir_queries::class_type_params(db, view, class)
        .iter()
        .position(|tp| tp.name.as_str() == name)
    {
        return Type::new(
            db,
            TypeKind::TypeParam {
                owner: class,
                index: index as u16,
            },
            nullable,
        );
    }
    enclosing_class_type_param(db, view, class, name, nullable)
        .unwrap_or_else(|| Type::new_error(db))
}

pub fn enclosing_class_type_param<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: vlie_salsa::TypeId<'db>,
    name: &str,
    nullable: Nullability,
) -> Option<Type<'db>> {
    // Source Kotlin names cannot capture parameters across a non-inner
    // class. Class-file signatures already encode explicit type variables.
    let parameters = match class.origin(db) {
        vlie_salsa::DeclOrigin::Source(file) => {
            vlie_declaration_index::TypeParameterScope::for_file(db, file)
        }
        _ => vlie_declaration_index::TypeParameterScope::All,
    };
    let mut parameters = parameters.outside(db, view, class);
    let enclosing = std::iter::successors(
        vlie_declaration_index::enclosing_class_type_id_in(db, view, class),
        |c| vlie_declaration_index::enclosing_class_type_id_in(db, view, *c),
    );
    for enclosing in enclosing {
        if !parameters.includes() {
            break;
        }
        if let Some(index) = vlie_hir_queries::class_type_params(db, view, enclosing)
            .iter()
            .position(|tp| tp.name.as_str() == name)
        {
            return Some(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: enclosing,
                    index: index as u16,
                },
                nullable,
            ));
        }
        parameters = parameters.outside(db, view, enclosing);
    }
    None
}

/// The arguments of `enclosing` as an unqualified name of one of its member
/// classes, written in `lexical`, sees them: from the innermost class around
/// `lexical`, itself included, that is `enclosing`, which gives its own type
/// parameters, or that inherits from `enclosing`, which gives the arguments
/// its clauses do. A raw clause on the way, or no such class, gives none.
fn enclosing_args_seen_from<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    lexical: vlie_salsa::TypeId<'db>,
    enclosing: vlie_salsa::TypeId<'db>,
) -> Box<[TypeArg<'db>]> {
    let own_params = |class: vlie_salsa::TypeId<'db>| -> Box<[TypeArg<'db>]> {
        (0..vlie_hir_queries::class_type_params(db, view, class).len() as u16)
            .map(|index| {
                TypeArg::Invariant(Type::new(
                    db,
                    TypeKind::TypeParam {
                        owner: class,
                        index,
                    },
                    Nullability::NotNull,
                ))
            })
            .collect()
    };
    for class in std::iter::successors(Some(lexical), |c| {
        crate::supertypes::lexically_enclosing_class(db, *c)
    }) {
        if class == enclosing {
            return own_params(class);
        }
        match crate::supertypes::supertype_view(db, view, class, &own_params(class), enclosing) {
            Some(crate::supertypes::SupertypeView::Args(args)) => return args,
            Some(crate::supertypes::SupertypeView::Raw) => return Box::default(),
            None => {}
        }
    }
    Box::default()
}

/// Resolve a `TypeRef` to a `Type`, covering primitives, named types, nullable, arrays, etc.
/// The type of a primitive keyword, as Java declares it. Kotlin source has
/// none, so a Kotlin reader of one reads a Java declaration, whose types
/// [`canonicalize_type_in_view`] gives it.
pub fn primitive_type<'db>(db: &'db dyn Db, primitive: vlie_item_tree::PrimitiveType) -> Type<'db> {
    use vlie_item_tree::PrimitiveType as DefPrim;
    let p = match primitive {
        DefPrim::Boolean => PrimitiveType::Boolean,
        DefPrim::Byte => PrimitiveType::Byte,
        DefPrim::Short => PrimitiveType::Short,
        DefPrim::Int => PrimitiveType::Int,
        DefPrim::Long => PrimitiveType::Long,
        DefPrim::Float => PrimitiveType::Float,
        DefPrim::Double => PrimitiveType::Double,
        DefPrim::Char => PrimitiveType::Char,
        DefPrim::Void => return Type::new_unit(db),
    };
    Type::new_primitive(db, p)
}

/// The class view of the compilation whose file `file_import_map` is: a type
/// reference resolved through a file's imports reads its library classes as
/// that file's compilation does (ADR-0620).
fn view_of_import_map<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
) -> vlie_declaration_index::ClassViewKey<'db> {
    vlie_declaration_index::ClassViewKey::of_file(db, file_import_map.file)
}

/// The type `base<args>`, a member of `outer`. `kotlin.Nothing` is the bottom
/// type, which has no members and is below every other.
pub fn class_type<'db>(
    db: &'db dyn Db,
    base: vlie_salsa::TypeId<'db>,
    args: Box<[TypeArg<'db>]>,
    outer: Option<Type<'db>>,
    nullability: Nullability,
) -> Type<'db> {
    let kind = if base.is(db, vlie_salsa::WellKnownType::KotlinNothing) {
        TypeKind::Never
    } else {
        TypeKind::Applied { base, args, outer }
    };
    Type::new(db, kind, nullability)
}

/// Whether the class named in a written type in `file` is known to be
/// inaccessible through JPMS. The declaration's identity is still available
/// to name resolution and diagnostics; type attribution uses an error type.
pub fn written_class_inaccessible<'db>(
    db: &'db dyn Db,
    file: vlie_salsa::FileId,
    class: vlie_salsa::TypeId<'db>,
) -> bool {
    db.lookup_file(file)
        .is_some_and(|source| vlie_jpms::class_module_access(db, source, class).inaccessible())
}

const MAX_TYPE_REF_DEPTH: usize = 512;

#[derive(Clone, Copy)]
struct AliasExpansionGuard {
    remaining_nodes: usize,
    remaining_depth: usize,
    type_depth: usize,
    alias_expanded: bool,
    check_module_access: bool,
}

impl AliasExpansionGuard {
    fn new() -> Self {
        Self {
            remaining_nodes: vlie_declarations_kotlin::MAX_ALIAS_EXPANSION_NODES,
            remaining_depth: vlie_declarations_kotlin::MAX_ALIAS_EXPANSION_DEPTH,
            type_depth: 0,
            alias_expanded: false,
            check_module_access: true,
        }
    }
}

struct NodeDepthGuard<'a>(&'a std::cell::Cell<AliasExpansionGuard>);

impl Drop for NodeDepthGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.0.get();
        state.type_depth -= 1;
        self.0.set(state);
    }
}

fn guard_enter_node(cell: &std::cell::Cell<AliasExpansionGuard>) -> Option<NodeDepthGuard<'_>> {
    let mut state = cell.get();
    if state.type_depth >= MAX_TYPE_REF_DEPTH {
        return None;
    }
    if state.alias_expanded {
        let next = state.remaining_nodes.checked_sub(1)?;
        state.remaining_nodes = next;
    }
    state.type_depth += 1;
    cell.set(state);
    Some(NodeDepthGuard(cell))
}

fn wildcard_object_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
) -> Type<'db> {
    let base = vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang", "Object")
        .unwrap_or_else(|| {
            vlie_salsa::TypeId::new(
                db,
                vlie_salsa::DeclOrigin::Error,
                vlie_salsa::FqName::from_segments("java.lang", &["Object"]),
            )
        });
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    )
}

fn guard_enter_alias(cell: &std::cell::Cell<AliasExpansionGuard>) -> bool {
    let mut state = cell.get();
    state.alias_expanded = true;
    let (Some(nodes), Some(depth)) = (
        state.remaining_nodes.checked_sub(1),
        state.remaining_depth.checked_sub(1),
    ) else {
        cell.set(state);
        return false;
    };
    state.remaining_nodes = nodes;
    state.remaining_depth = depth;
    cell.set(state);
    true
}

fn guard_leave_alias(cell: &std::cell::Cell<AliasExpansionGuard>) {
    let mut state = cell.get();
    state.remaining_depth += 1;
    cell.set(state);
}

/// Resolve type ref impl.
pub fn resolve_type_ref_impl<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
) -> Type<'db> {
    let guard = std::cell::Cell::new(AliasExpansionGuard::new());
    resolve_type_ref_impl_bounded(db, file_import_map, type_ref, &guard)
}

fn resolve_type_ref_impl_bounded<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    guard: &std::cell::Cell<AliasExpansionGuard>,
) -> Type<'db> {
    use vlie_item_tree::TypeRef;
    let Some(_depth_guard) = guard_enter_node(guard) else {
        return Type::new_error(db);
    };
    match type_ref {
        TypeRef::Primitive(p) => primitive_type(db, *p),
        TypeRef::Named {
            nullable,
            type_args,
            ..
        } => {
            if let Some(aliased) =
                vlie_declarations_kotlin::expand_type_alias(db, file_import_map.file, type_ref)
            {
                if !guard_enter_alias(guard) {
                    return Type::new_error(db);
                }
                let resolved = resolve_type_ref_impl_bounded(db, file_import_map, &aliased, guard);
                guard_leave_alias(guard);
                return resolved;
            }
            let type_id =
                vlie_name_resolution::resolve_type_ref_to_id(db, file_import_map, type_ref);
            match type_id {
                Some(tid) => {
                    if guard.get().check_module_access
                        && written_class_inaccessible(db, file_import_map.file, tid)
                    {
                        return Type::new_error(db);
                    }
                    let resolve_arg =
                        |a: &TypeRef| resolve_type_arg_bounded(db, file_import_map, a, guard);
                    let args: Box<[TypeArg<'db>]> = type_args.iter().map(resolve_arg).collect();
                    let view = view_of_import_map(db, file_import_map);
                    let outer = enclosing_type_of_ref(db, view, tid, type_ref, None, &|q| {
                        resolve_type_ref_impl_bounded(db, file_import_map, q, guard)
                    });
                    class_type(db, tid, args, outer, *nullable)
                }
                None => Type::new_error(db),
            }
        }
        TypeRef::Array { element, nullable } => {
            let elem_ty = resolve_type_ref_impl_bounded(db, file_import_map, element, guard);
            Type::new(db, TypeKind::Array(elem_ty), *nullable)
        }
        TypeRef::Annotated { inner, .. } => {
            resolve_type_ref_impl_bounded(db, file_import_map, inner, guard)
        }
        TypeRef::DefinitelyNonNull(inner) => {
            let ty = resolve_type_ref_impl_bounded(db, file_import_map, inner, guard);
            crate::kotlin_nullability::definitely_non_null(
                db,
                view_of_import_map(db, file_import_map),
                ty,
            )
        }
        TypeRef::Function {
            context,
            params,
            ret,
            suspend,
            receiver,
            nullable,
        } => {
            let receiver_ty = receiver
                .as_deref()
                .map(|r| resolve_type_ref_impl_bounded(db, file_import_map, r, guard));
            let params_ty: Box<[Type<'db>]> = context
                .iter()
                .chain(params.iter())
                .map(|p| resolve_type_ref_impl_bounded(db, file_import_map, p, guard))
                .collect();
            let ret_ty = resolve_type_ref_impl_bounded(db, file_import_map, ret, guard);
            Type::new(
                db,
                TypeKind::Function {
                    receiver: receiver_ty,
                    params: params_ty,
                    ret: ret_ty,
                    suspend: *suspend,
                },
                *nullable,
            )
        }
        TypeRef::Wildcard { bound } => match bound {
            Some((vlie_item_tree::WildcardBound::Extends, t)) => {
                resolve_type_ref_impl_bounded(db, file_import_map, t, guard)
            }
            None | Some((vlie_item_tree::WildcardBound::Super, _)) => {
                wildcard_object_type(db, view_of_import_map(db, file_import_map))
            }
        },
        TypeRef::Intersection(parts) => {
            let tys: Box<[Type<'db>]> = parts
                .iter()
                .map(|p| resolve_type_ref_impl_bounded(db, file_import_map, p, guard))
                .collect();
            // An unannotated Java intersection bound (`T extends A & B`) has no
            // explicit nullability of its own, matching every other
            // unannotated-reference arm here (e.g. `Named`'s `*nullable`).
            // Hardcoding `NotNull` made an ordinary platform-typed argument
            // (`Unknown`) fail nullability-compatibility checking before its
            // members were ever compared against the bound, producing false
            // "does not conform to declared bounds" diagnostics (J10003).
            Type::new(db, TypeKind::Intersection(tys), Nullability::Unknown)
        }
        // A class file's type variable names a type parameter, and this
        // resolution has no type-parameter scope to find it in.
        TypeRef::TypeVariable { .. } | TypeRef::Error => Type::new_error(db),
    }
}

/// Resolve a `TypeRef` to a `Type`, additionally trying one of `owner`'s own
/// nested types (declared directly, or *inherited* from a superclass — JLS
/// §6.5.5) for any bare (unqualified) `Named` reference ordinary import-based
/// resolution can't find.
///
/// `resolve_type_ref_impl` itself carries no notion of "the enclosing class"
/// at all, so it never attempts this — including recursively, for a nested
/// type used as a *type argument* (`List<Worker>`'s `Worker`, not just a bare
/// `Worker`). A handful of declaration-position callers (`resolve_param_type_ref`,
/// `resolve_member_type_ref`, the `walk::resolve` local-var/catch/cast/new-expr
/// helpers) previously reimplemented this fallback for a `TypeRef`'s own outer
/// name only, missing the identical gap one level down whenever the nested
/// type appeared as a type argument instead — `List<Worker> threads` resolved
/// to `List<Error>` even after those fixes landed.
pub fn resolve_type_ref_with_owner<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    owner: Option<vlie_salsa::TypeId<'db>>,
) -> Type<'db> {
    let guard = std::cell::Cell::new(AliasExpansionGuard::new());
    resolve_type_ref_with_owner_bounded(db, file_import_map, type_ref, owner, &guard)
}

/// Read a member type using its declaration's imports. An external source
/// member or a class-file member has a compiled signature in the reader;
/// names in it retain their identities even when the reader cannot name them.
pub fn resolve_type_ref_with_owner_for_reader<'db>(
    db: &'db dyn Db,
    imports: &FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    owner: Option<vlie_salsa::TypeId<'db>>,
    reader: vlie_salsa::FileId,
) -> Type<'db> {
    let guard = std::cell::Cell::new(AliasExpansionGuard {
        check_module_access: member_is_written_in_reader(db, imports, owner, reader),
        ..AliasExpansionGuard::new()
    });
    resolve_type_ref_with_owner_bounded(db, imports, type_ref, owner, &guard)
}

fn member_is_written_in_reader<'db>(
    db: &'db dyn Db,
    imports: &FileImportMap<'db>,
    owner: Option<vlie_salsa::TypeId<'db>>,
    reader: vlie_salsa::FileId,
) -> bool {
    if imports.language != vlie_core::Language::Java {
        return false;
    }
    let Some(
        vlie_salsa::DeclOrigin::Source(file)
        | vlie_salsa::DeclOrigin::Local { file, .. }
        | vlie_salsa::DeclOrigin::Anonymous { file, .. },
    ) = owner.map(|owner| owner.origin(db))
    else {
        return false;
    };
    let (Some(reader), Some(declaration)) = (db.lookup_file(reader), db.lookup_file(file)) else {
        return false;
    };
    vlie_jpms::same_type_module(db, reader, declaration)
}

fn resolve_type_ref_with_owner_bounded<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    owner: Option<vlie_salsa::TypeId<'db>>,
    guard: &std::cell::Cell<AliasExpansionGuard>,
) -> Type<'db> {
    use vlie_item_tree::TypeRef;
    let Some(_depth_guard) = guard_enter_node(guard) else {
        return Type::new_error(db);
    };
    let view = view_of_import_map(db, file_import_map);
    match type_ref {
        TypeRef::Primitive(p) => primitive_type(db, *p),
        TypeRef::Named {
            qualifier,
            name,
            nullable,
            type_args,
            ..
        } => {
            // A bare reference to `owner`'s own declared type parameter (`E` in
            // `E get()` or `void set(E v)`, read from inside the declaring
            // class itself, with no concrete receiver in scope to substitute
            // it) has no entry in the workspace type index — ordinary
            // resolution below would read it as `Error`, which then silently
            // breaks return-type propagation and overload-candidate matching
            // for every bare self-call a generic class makes to its own
            // generic members. Representing it as `TypeParam { owner, index }`
            // using the class's own real `TypeId` (rather than a synthetic
            // per-call placeholder) is self-consistent within the class body
            // and is exactly the shape `type_param_bounds`/`display_type_param`
            // already expect when introspecting a type parameter's owner.
            if qualifier.is_empty()
                && type_args.is_empty()
                && let Some(o) = owner
                && let Some(index) = vlie_hir_queries::class_type_params(db, view, o)
                    .iter()
                    .position(|tp| tp.name.as_str() == name.as_str())
            {
                return Type::new(
                    db,
                    TypeKind::TypeParam {
                        owner: o,
                        index: index as u16,
                    },
                    *nullable,
                );
            }
            // JLS §6.5.5/§6.4.1: a member type declared or inherited by the
            // enclosing class `owner` shadows a same-package top-level type
            // (and a single-type import) of the same simple name — so the
            // nested-type lookup must run *before* ordinary import/package
            // resolution, not only as a fallback when that finds nothing.
            // Checking `owner` first here (previously last) is what fixes,
            // e.g., a bare `Item` inside `Queue`'s own body resolving to an
            // unrelated same-package top-level `interface Item` instead of
            // `Queue`'s own nested `class Item` when both exist.
            if let Some(o) = owner
                && let Some(aliased) = expand_member_alias(db, file_import_map, o, type_ref)
            {
                if !guard_enter_alias(guard) {
                    return Type::new_error(db);
                }
                let resolved = resolve_type_ref_with_owner_bounded(
                    db,
                    file_import_map,
                    &aliased,
                    owner,
                    guard,
                );
                guard_leave_alias(guard);
                return resolved;
            }
            let nested = qualifier
                .is_empty()
                .then_some(owner)
                .flatten()
                .and_then(|o| resolve_nested_in_lexical_scope(db, view, o, name.as_str()));
            if nested.is_none()
                && qualifier.is_empty()
                && type_args.is_empty()
                && let Some(o) = owner
                && let Some(tp) = enclosing_class_type_param(db, view, o, name.as_str(), *nullable)
            {
                return tp;
            }
            if nested.is_none()
                && let Some(aliased) =
                    vlie_declarations_kotlin::expand_type_alias(db, file_import_map.file, type_ref)
            {
                if !guard_enter_alias(guard) {
                    return Type::new_error(db);
                }
                let resolved = resolve_type_ref_with_owner_bounded(
                    db,
                    file_import_map,
                    &aliased,
                    owner,
                    guard,
                );
                guard_leave_alias(guard);
                return resolved;
            }
            let type_id = nested
                .or_else(|| {
                    vlie_name_resolution::resolve_type_ref_to_id(db, file_import_map, type_ref)
                })
                .or_else(|| {
                    owner.and_then(|o| {
                        resolve_qualified_in_lexical_scope(
                            db,
                            file_import_map,
                            view,
                            o,
                            type_ref,
                            qualifier,
                            name,
                        )
                    })
                });
            match type_id {
                Some(tid) => {
                    if guard.get().check_module_access
                        && written_class_inaccessible(db, file_import_map.file, tid)
                    {
                        return Type::new_error(db);
                    }
                    let resolve_arg = |a: &TypeRef| {
                        resolve_type_arg_with_owner_bounded(db, file_import_map, a, owner, guard)
                    };
                    let args: Box<[TypeArg<'db>]> = type_args.iter().map(resolve_arg).collect();
                    let outer = enclosing_type_of_ref(db, view, tid, type_ref, owner, &|q| {
                        resolve_type_ref_with_owner_bounded(db, file_import_map, q, owner, guard)
                    });
                    class_type(db, tid, args, outer, *nullable)
                }
                None => Type::new_error(db),
            }
        }
        TypeRef::Array { element, nullable } => {
            let elem_ty =
                resolve_type_ref_with_owner_bounded(db, file_import_map, element, owner, guard);
            Type::new(db, TypeKind::Array(elem_ty), *nullable)
        }
        TypeRef::Annotated { inner, .. } => {
            resolve_type_ref_with_owner_bounded(db, file_import_map, inner, owner, guard)
        }
        TypeRef::DefinitelyNonNull(inner) => {
            let ty = resolve_type_ref_with_owner_bounded(db, file_import_map, inner, owner, guard);
            crate::kotlin_nullability::definitely_non_null(
                db,
                view_of_import_map(db, file_import_map),
                ty,
            )
        }
        TypeRef::Function {
            context,
            params,
            ret,
            suspend,
            receiver,
            nullable,
        } => {
            let receiver_ty = receiver
                .as_deref()
                .map(|r| resolve_type_ref_with_owner_bounded(db, file_import_map, r, owner, guard));
            let params_ty: Box<[Type<'db>]> = context
                .iter()
                .chain(params.iter())
                .map(|p| resolve_type_ref_with_owner_bounded(db, file_import_map, p, owner, guard))
                .collect();
            let ret_ty =
                resolve_type_ref_with_owner_bounded(db, file_import_map, ret, owner, guard);
            Type::new(
                db,
                TypeKind::Function {
                    receiver: receiver_ty,
                    params: params_ty,
                    ret: ret_ty,
                    suspend: *suspend,
                },
                *nullable,
            )
        }
        TypeRef::Wildcard { bound } => match bound {
            Some((vlie_item_tree::WildcardBound::Extends, t)) => {
                resolve_type_ref_with_owner_bounded(db, file_import_map, t, owner, guard)
            }
            None | Some((vlie_item_tree::WildcardBound::Super, _)) => {
                wildcard_object_type(db, view)
            }
        },
        TypeRef::Intersection(parts) => {
            let tys: Box<[Type<'db>]> = parts
                .iter()
                .map(|p| resolve_type_ref_with_owner_bounded(db, file_import_map, p, owner, guard))
                .collect();
            Type::new(db, TypeKind::Intersection(tys), Nullability::Unknown)
        }
        TypeRef::TypeVariable { name, nullable } => {
            class_type_variable(db, view, owner, name.as_str(), *nullable)
        }
        TypeRef::Error => Type::new_error(db),
    }
}

/// Like `resolve_type_arg` but resolving each sub-`TypeRef` via
/// `resolve_type_ref_with_owner_bounded` instead of `resolve_type_ref_impl_bounded`.
fn resolve_type_arg_with_owner_bounded<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    owner: Option<vlie_salsa::TypeId<'db>>,
    guard: &std::cell::Cell<AliasExpansionGuard>,
) -> TypeArg<'db> {
    use vlie_item_tree::{TypeRef, WildcardBound};
    match type_ref.unannotated() {
        TypeRef::Wildcard { bound: None } => TypeArg::Star,
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, t)),
        } => TypeArg::Covariant(resolve_type_ref_with_owner_bounded(
            db,
            file_import_map,
            t,
            owner,
            guard,
        )),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, t)),
        } => TypeArg::Contravariant(resolve_type_ref_with_owner_bounded(
            db,
            file_import_map,
            t,
            owner,
            guard,
        )),
        other => TypeArg::Invariant(resolve_type_ref_with_owner_bounded(
            db,
            file_import_map,
            other,
            owner,
            guard,
        )),
    }
}

/// A second, independently-tagged type-param name set consulted alongside a
/// call's primary `type_param_names` — the enclosing generic class's own type
/// parameters (e.g. `RingBuffer<E>`'s `E`), keyed to their own `owner` so a
/// nested reference to *both* a class-level and a method-level type param in
/// the same type (`EventTranslatorTwoArg<E, A, B>` inside `<A, B> void
/// publishEvent(EventTranslatorTwoArg<E, A, B> translator, ...)`) resolves
/// each name to the right placeholder instead of the class-level one falling
/// through to `Error`.
pub type EnclosingTypeParams<'a, 'db> = Option<(&'a [(&'a str, u16)], vlie_salsa::TypeId<'db>)>;

/// An extra, innermost naming scope consulted before imports and enclosing
/// classes: a bare simple name that a function body declares.
///
/// Local classes live in a function body's `local_classes` list, which the
/// ordinary import/lexical resolution path cannot see — so without this a
/// local class's own `extends`/`implements` clause could not name a sibling
/// local class at all (`class TM extends GM {}` inside one method body).
/// JLS §6.5.5.1 makes the innermost scope win, hence "before".
pub type LocalTypeLookup<'a, 'db> = Option<&'a dyn Fn(&str) -> Option<BodyTypeName<'db>>>;

/// What a simple type name written in a function body names in the body's
/// own scope (JLS 6.3): a local class declared there, or a type variable of
/// the method declaring the body, which a local class's `extends` clause
/// reads (`class Loc extends Out<B> {}` inside `<B> void m()`).
#[derive(Copy, Clone, Debug)]
pub enum BodyTypeName<'db> {
    /// A lexical declaration was found, but recovery could not identify it.
    /// Its name still shadows declarations in outer scopes.
    Unresolved,
    /// A local class.
    Class(vlie_salsa::TypeId<'db>),
    /// A type variable: the `index`-th type parameter of `owner`.
    TypeVariable {
        /// The type parameter's owner, as its `TypeKind::TypeParam` carries.
        owner: vlie_salsa::TypeId<'db>,
        /// The type parameter's position in its owner's list.
        index: u16,
    },
}

/// The type `type_ref` stands for when it names a typealias of `owner` or of
/// a class around it, as `owner`'s own code sees them.
fn expand_member_alias<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    owner: vlie_salsa::TypeId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
) -> Option<vlie_item_tree::TypeRef> {
    if !file_import_map.language.is_kotlin() {
        return None;
    }
    let enclosing: Vec<_> = std::iter::successors(Some(owner), |&class| {
        crate::supertypes::lexically_enclosing_class(db, class)
    })
    .collect();
    vlie_declarations_kotlin::expand_enclosing_type_alias(
        db,
        file_import_map.file,
        &enclosing,
        type_ref,
    )
}

/// A simple type name resolved in `owner`'s own lexical scope: `owner`'s
/// nested types first, then each lexically enclosing class's, working
/// outward (JLS §6.5.5/§6.4.1).
///
/// A *sibling* nested type is otherwise unreachable — `RightProjection`
/// named bare from inside `Either.RightProjection`, where it is declared on
/// the enclosing `Either` — because a lookup that only descends into `owner`
/// never sees it and ordinary import resolution can never see a nested type
/// that was never imported. `Either.RightProjection.flatMap`'s
/// `Function<? super R, ? extends RightProjection<L, ? extends U>>` then
/// resolved to `Function<? super R, ? extends Error>`, leaving the method's
/// own `U` with nothing to bind against.
fn resolve_nested_in_lexical_scope<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: vlie_salsa::TypeId<'db>,
    name: &str,
) -> Option<vlie_salsa::TypeId<'db>> {
    let mut current = Some(owner);
    while let Some(o) = current {
        // A local or anonymous class's member types live in its declaring
        // body, which `vlie_def` can't read.
        if let Some(tid) = vlie_hir_queries::local_or_anon_member_type(db, o, name) {
            return Some(tid);
        }
        if let Some(tid) = vlie_name_resolution::resolve_nested_type_in(db, view, o, name).type_id()
        {
            return Some(tid);
        }
        // Strictly shrinks the class path each step, so this terminates.
        let fqn = o.fqn(db);
        current = (fqn.class_path.len() > 1).then(|| {
            vlie_salsa::TypeId::new(
                db,
                o.origin(db),
                vlie_salsa::FqName::new(
                    fqn.package.clone(),
                    fqn.class_path[..fqn.class_path.len() - 1].into(),
                ),
            )
        });
    }
    None
}

/// Resolve an `Outer.Inner`-shaped name whose *qualifier* is itself reachable
/// only through the enclosing-class chain (JLS §6.5.5).
///
/// `ImmutableAccount.Builder`, written as the return type of a method declared
/// inside `ImmutableAccount` — itself a nested class of the test class — names
/// a sibling nested type through a qualifier that is neither imported nor a
/// top-level type of the file's package, so ordinary import/package resolution
/// cannot see it at any step and the whole reference collapses to `Error`.
/// Every call chained onto that method (`builder().id(1L).build()`) then loses
/// its receiver.
///
/// Applied only after ordinary resolution has already failed, so an
/// `a.b.Named` that a package prefix or an import already resolves keeps
/// exactly the type it had.
fn resolve_qualified_in_lexical_scope<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: vlie_salsa::TypeId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    qualifier: &[vlie_item_tree::Name],
    name: &vlie_item_tree::Name,
) -> Option<vlie_salsa::TypeId<'db>> {
    let head = qualifier.first()?;
    // A head the lexical scope declares shadows every other type of its name
    // (JLS 6.4.1), so a segment missing below it leaves the name unresolved.
    if let Some(current) = resolve_nested_in_lexical_scope(db, view, owner, head.as_str()) {
        return member_type_path(db, view, current, qualifier[1..].iter().chain([name]));
    }
    let class_path = &owner.fqn(db).class_path;
    if !class_path.is_empty() {
        return vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
            db,
            file_import_map,
            type_ref,
            class_path,
        );
    }
    None
}

/// The member type `segments` name in turn below `start`, each declared or
/// inherited by the one before it; `None` at the first segment no type
/// has.
fn member_type_path<'a, 'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    start: vlie_salsa::TypeId<'db>,
    segments: impl Iterator<Item = &'a vlie_item_tree::Name>,
) -> Option<vlie_salsa::TypeId<'db>> {
    let mut current = start;
    for seg in segments {
        current = crate::supertypes::nested_type_in(db, view, current, seg.as_str())?;
    }
    Some(current)
}

/// [`resolve_type_ref_with_type_params_scoped`] with no local-class scope —
/// the common case, for every caller that is not resolving a declaration
/// written inside a function body.
pub fn resolve_type_ref_with_type_params<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    type_param_names: &[(&str, u16)],
    owner: vlie_salsa::TypeId<'db>,
    enclosing: EnclosingTypeParams<'_, 'db>,
) -> Type<'db> {
    resolve_type_ref_with_type_params_scoped(
        db,
        file_import_map,
        type_ref,
        type_param_names,
        owner,
        enclosing,
        None,
    )
}

/// Resolve type ref with type params scoped.
pub fn resolve_type_ref_with_type_params_scoped<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    type_param_names: &[(&str, u16)],
    owner: vlie_salsa::TypeId<'db>,
    enclosing: EnclosingTypeParams<'_, 'db>,
    local_lookup: LocalTypeLookup<'_, 'db>,
) -> Type<'db> {
    resolve_type_ref_with_optional_type_params_scoped(
        db,
        file_import_map,
        type_ref,
        Some((type_param_names, owner)),
        enclosing,
        local_lookup,
    )
}

/// Resolve `type_ref` with optional own type parameters (`own`), a body-local
/// scope (`local_lookup`), and an enclosing scope (`enclosing`), preserving
/// the JLS 6.4.1 precedence `own > local_lookup > enclosing`.
pub fn resolve_type_ref_with_optional_type_params_scoped<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    own: EnclosingTypeParams<'_, 'db>,
    enclosing: EnclosingTypeParams<'_, 'db>,
    local_lookup: LocalTypeLookup<'_, 'db>,
) -> Type<'db> {
    let alias_guard = std::cell::Cell::new(AliasExpansionGuard::new());
    resolve_signature_type_ref(
        db,
        SignatureTypeScope {
            view: view_of_import_map(db, file_import_map),
            imports: Some(file_import_map),
            local_lookup,
            alias_guard: &alias_guard,
        },
        type_ref,
        own,
        enclosing,
    )
}

/// Read a generic method's signature in its declaration scope, with module
/// access enforced only for declarations written in the reader's own module.
pub fn resolve_type_ref_with_type_params_for_reader<'db>(
    db: &'db dyn Db,
    imports: &FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    type_param_names: &[(&str, u16)],
    owner: vlie_salsa::TypeId<'db>,
    enclosing: EnclosingTypeParams<'_, 'db>,
    reader: vlie_salsa::FileId,
) -> Type<'db> {
    let declaring_class = enclosing.map(|(_, class)| class).or(Some(owner));
    let view = view_of_import_map(db, imports);
    let body_class = declaring_class.filter(|class| {
        matches!(
            class.origin_ref(db),
            vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. }
        )
    });
    let lookup = |name: &str| {
        crate::supertypes::body_class_signature_name(
            db,
            view,
            imports,
            body_class?,
            crate::supertypes::SignatureScope::Members,
            name,
        )
        .map(crate::supertypes::SignatureTypeName::body_type_name)
    };
    let local_lookup: LocalTypeLookup<'_, 'db> = body_class.map(|_| &lookup as _);
    let alias_guard = std::cell::Cell::new(AliasExpansionGuard {
        check_module_access: member_is_written_in_reader(db, imports, declaring_class, reader),
        ..AliasExpansionGuard::new()
    });
    resolve_signature_type_ref(
        db,
        SignatureTypeScope {
            view,
            imports: Some(imports),
            local_lookup,
            alias_guard: &alias_guard,
        },
        type_ref,
        Some((type_param_names, owner)),
        enclosing,
    )
}

/// Resolve a class-file signature in the reading class view. Its class names
/// are qualified and do not depend on a source file's imports.
pub fn resolve_classfile_type_ref<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    type_param_names: &[(&str, u16)],
    owner: vlie_salsa::TypeId<'db>,
    enclosing: EnclosingTypeParams<'_, 'db>,
) -> Type<'db> {
    let alias_guard = std::cell::Cell::new(AliasExpansionGuard::new());
    resolve_signature_type_ref(
        db,
        SignatureTypeScope {
            view,
            imports: None,
            local_lookup: None,
            alias_guard: &alias_guard,
        },
        type_ref,
        Some((type_param_names, owner)),
        enclosing,
    )
}

#[derive(Clone, Copy)]
struct SignatureTypeScope<'a, 'db> {
    view: vlie_declaration_index::ClassViewKey<'db>,
    imports: Option<&'a FileImportMap<'db>>,
    local_lookup: LocalTypeLookup<'a, 'db>,
    alias_guard: &'a std::cell::Cell<AliasExpansionGuard>,
}

/// Resolve the fully qualified name of a bytecode signature. Its qualifier
/// can contain both the package and enclosing classes.
fn qualified_signature_type_id<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    qualifier: &[vlie_item_tree::Name],
    name: &vlie_item_tree::Name,
) -> Option<vlie_salsa::TypeId<'db>> {
    let parts: Vec<_> = qualifier.iter().chain([name]).collect();
    for split in (0..parts.len()).rev() {
        let package = parts[..split]
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let Some(class) = vlie_declaration_index::resolve_type_id_in_view(
            db,
            view,
            &package,
            parts[split].as_str(),
        ) else {
            continue;
        };
        if let Some(resolved) =
            member_type_path(db, view, class, parts[split + 1..].iter().copied())
        {
            return Some(resolved);
        }
    }
    if view.source_view() == vlie_declaration_index::SourceView::Declared
        && let Some(tid) =
            vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, name.as_str())
    {
        let package = qualifier
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(".");
        if tid.fqn_ref(db).package.as_str() == package {
            return Some(tid);
        }
    }
    None
}

fn resolve_signature_type_ref<'db>(
    db: &'db dyn Db,
    scope: SignatureTypeScope<'_, 'db>,
    type_ref: &vlie_item_tree::TypeRef,
    own: EnclosingTypeParams<'_, 'db>,
    enclosing: EnclosingTypeParams<'_, 'db>,
) -> Type<'db> {
    use vlie_item_tree::TypeRef;
    let Some(_depth_guard) = guard_enter_node(scope.alias_guard) else {
        return Type::new_error(db);
    };
    let view = scope.view;
    let local_lookup = scope.local_lookup;
    let resolve = |r: &TypeRef| resolve_signature_type_ref(db, scope, r, own, enclosing);
    let is_class_owner = |o: vlie_salsa::TypeId<'db>| {
        matches!(
            o.origin_ref(db),
            vlie_salsa::DeclOrigin::Source(_)
                | vlie_salsa::DeclOrigin::Bytecode
                | vlie_salsa::DeclOrigin::Local { .. }
                | vlie_salsa::DeclOrigin::Anonymous { .. }
        )
    };
    // Nested types and member aliases belong to `enclosing`, not `own`: a
    // class header (`class Graph<N extends Node> { static class Node {} }`,
    // JLS 6.3) passes `Graph` as `own` and must not see `Graph.Node`.
    let lexical = enclosing.map(|(_, o)| o).filter(|&o| is_class_owner(o));
    // Enclosing class type-parameter lookup walks outward from `own` when
    // `own` is a class (respecting static/non-inner boundaries on `own`), or
    // from `lexical` for a member/method/synthetic scope.
    let tp_scope_owner = own
        .map(|(_, o)| o)
        .filter(|&o| is_class_owner(o))
        .or(lexical);
    match type_ref {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } => {
            let body_name = qualifier
                .is_empty()
                .then(|| local_lookup.and_then(|f| f(name.as_str())))
                .flatten();
            if qualifier.is_empty() && type_args.is_empty() {
                if let Some((type_param_names, owner)) = own
                    && let Some((_, index)) =
                        type_param_names.iter().find(|(n, _)| *n == name.as_str())
                {
                    return Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner,
                            index: *index,
                        },
                        *nullable,
                    );
                }
                // The declaring method's or inner class's type variable shadows
                // the enclosing class's of the same name (JLS 6.4.1).
                match body_name {
                    Some(BodyTypeName::TypeVariable { owner, index }) => {
                        return Type::new(db, TypeKind::TypeParam { owner, index }, *nullable);
                    }
                    Some(BodyTypeName::Unresolved) => return Type::new_error(db),
                    _ => {}
                }
                if let Some((enclosing_names, enclosing_owner)) = enclosing
                    && let Some((_, index)) =
                        enclosing_names.iter().find(|(n, _)| *n == name.as_str())
                {
                    return Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner: enclosing_owner,
                            index: *index,
                        },
                        *nullable,
                    );
                }
            }
            if matches!(body_name, Some(BodyTypeName::Unresolved)) {
                return Type::new_error(db);
            }
            // A nested type of the enclosing class (`OfEntries` referenced
            // bare from a method inside `Maps.OfEntries<K, V, M>`, JLS
            // §6.5.5/§6.4.1) shadows a same-package top-level type of the
            // same simple name and isn't found by ordinary import/package
            // resolution at all otherwise — mirrors
            // `resolve_type_ref_with_owner`'s own nested-type-first check.
            // A local class declared in the enclosing body is the innermost
            // naming scope there is (JLS §6.5.5.1), so it is consulted before
            // the enclosing class's nested types and before imports.
            let type_id = if let Some(file_import_map) = scope.imports {
                let local_hit = match body_name {
                    Some(BodyTypeName::Class(tid)) => Some(tid),
                    _ => None,
                };
                if local_hit.is_none()
                    && let Some(owner_for_alias) = lexical
                    && let Some(aliased) =
                        expand_member_alias(db, file_import_map, owner_for_alias, type_ref)
                {
                    if !guard_enter_alias(scope.alias_guard) {
                        return Type::new_error(db);
                    }
                    let resolved = resolve(&aliased);
                    guard_leave_alias(scope.alias_guard);
                    return resolved;
                }
                let nested = local_hit.or_else(|| {
                    qualifier
                        .is_empty()
                        .then_some(lexical)
                        .flatten()
                        .and_then(|o| resolve_nested_in_lexical_scope(db, view, o, name.as_str()))
                });
                if nested.is_none()
                    && qualifier.is_empty()
                    && type_args.is_empty()
                    && let Some(owner_for_tp) = tp_scope_owner
                    && let Some(tp) =
                        enclosing_class_type_param(db, view, owner_for_tp, name.as_str(), *nullable)
                {
                    return tp;
                }
                if nested.is_none()
                    && let Some(aliased) = vlie_declarations_kotlin::expand_type_alias(
                        db,
                        file_import_map.file,
                        type_ref,
                    )
                {
                    if !guard_enter_alias(scope.alias_guard) {
                        return Type::new_error(db);
                    }
                    let resolved = resolve(&aliased);
                    guard_leave_alias(scope.alias_guard);
                    return resolved;
                }
                if let Some(head) = qualifier.first()
                    && matches!(
                        local_lookup.and_then(|f| f(head.as_str())),
                        Some(BodyTypeName::Unresolved)
                    )
                {
                    return Type::new_error(db);
                }
                let qualified_local = (!qualifier.is_empty())
                    .then(|| {
                        let head = qualifier.first()?;
                        match local_lookup?(head.as_str())? {
                            BodyTypeName::Class(start) => member_type_path(
                                db,
                                view,
                                start,
                                qualifier[1..].iter().chain([name]),
                            ),
                            BodyTypeName::TypeVariable { .. } | BodyTypeName::Unresolved => None,
                        }
                    })
                    .flatten();
                nested.or(qualified_local).or_else(|| {
                    vlie_name_resolution::resolve_type_ref_to_id(db, file_import_map, type_ref)
                        .or_else(|| {
                            lexical.and_then(|o| {
                                resolve_qualified_in_lexical_scope(
                                    db,
                                    file_import_map,
                                    view,
                                    o,
                                    type_ref,
                                    qualifier,
                                    name,
                                )
                            })
                        })
                })
            } else {
                if qualifier.is_empty()
                    && type_args.is_empty()
                    && let Some(owner_for_tp) = tp_scope_owner
                    && let Some(tp) =
                        enclosing_class_type_param(db, view, owner_for_tp, name.as_str(), *nullable)
                {
                    return tp;
                }
                qualified_signature_type_id(db, view, qualifier, name)
            };
            match type_id {
                Some(tid) => {
                    if scope.alias_guard.get().check_module_access
                        && scope.imports.is_some_and(|imports| {
                            written_class_inaccessible(db, imports.file, tid)
                        })
                    {
                        return Type::new_error(db);
                    }
                    let resolve_arg = |a: &TypeRef| resolve_signature_type_arg(a, &resolve);
                    let args: Box<[TypeArg<'db>]> = type_args.iter().map(resolve_arg).collect();
                    let outer = enclosing_type_of_ref(db, view, tid, type_ref, lexical, &resolve);
                    class_type(db, tid, args, outer, *nullable)
                }
                None => Type::new_error(db),
            }
        }
        TypeRef::Array { element, nullable } => {
            let elem_ty = resolve(element);
            Type::new(db, TypeKind::Array(elem_ty), *nullable)
        }
        TypeRef::Annotated { inner, .. } => resolve(inner),
        TypeRef::DefinitelyNonNull(inner) => {
            let ty = resolve(inner);
            crate::kotlin_nullability::definitely_non_null(db, view, ty)
        }
        TypeRef::Function {
            context,
            params,
            ret,
            suspend,
            receiver,
            nullable,
        } => {
            let receiver_ty = receiver.as_deref().map(&resolve);
            let params_ty: Box<[Type<'db>]> =
                context.iter().chain(params.iter()).map(&resolve).collect();
            let ret_ty = resolve(ret);
            Type::new(
                db,
                TypeKind::Function {
                    receiver: receiver_ty,
                    params: params_ty,
                    ret: ret_ty,
                    suspend: *suspend,
                },
                *nullable,
            )
        }
        // The member's type parameters shadow the class's (JLS 6.4.1).
        TypeRef::TypeVariable { name, nullable } => {
            if let Some((type_param_names, owner)) = own
                && let Some((_, index)) = type_param_names.iter().find(|(n, _)| *n == name.as_str())
            {
                return Type::new(
                    db,
                    TypeKind::TypeParam {
                        owner,
                        index: *index,
                    },
                    *nullable,
                );
            }
            match local_lookup.and_then(|f| f(name.as_str())) {
                Some(BodyTypeName::TypeVariable { owner, index }) => {
                    return Type::new(db, TypeKind::TypeParam { owner, index }, *nullable);
                }
                Some(BodyTypeName::Unresolved) => return Type::new_error(db),
                _ => {}
            }
            if let Some((names, enclosing_owner)) = enclosing
                && let Some((_, index)) = names.iter().find(|(n, _)| *n == name.as_str())
            {
                return Type::new(
                    db,
                    TypeKind::TypeParam {
                        owner: enclosing_owner,
                        index: *index,
                    },
                    *nullable,
                );
            }
            class_type_variable(db, view, tp_scope_owner, name.as_str(), *nullable)
        }
        // Each type of an intersection sees the same type parameters, so
        // `N extends Node & Generic<N>` names `N` in its second bound.
        TypeRef::Intersection(parts) => {
            let tys: Box<[Type<'db>]> = parts.iter().map(&resolve).collect();
            Type::new(db, TypeKind::Intersection(tys), Nullability::Unknown)
        }
        TypeRef::Primitive(p) => primitive_type(db, *p),
        TypeRef::Wildcard { bound } => match bound {
            Some((vlie_item_tree::WildcardBound::Extends, t)) => resolve(t),
            None | Some((vlie_item_tree::WildcardBound::Super, _)) => {
                wildcard_object_type(db, view)
            }
        },
        TypeRef::Error => Type::new_error(db),
    }
}

/// Map a `TypeRef` used as a type argument to a `TypeArg`, preserving wildcard variance.
///
/// `List<?>` → `Star`, `List<? extends T>` → `Covariant(T)`, `List<? super T>` →
/// `Contravariant(T)`. Kotlin `out T` / `in T` type arguments (lowered as
/// `Wildcard { Extends }` / `Wildcard { Super }`) are handled the same way.
fn resolve_type_arg_bounded<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    guard: &std::cell::Cell<AliasExpansionGuard>,
) -> TypeArg<'db> {
    use vlie_item_tree::{TypeRef, WildcardBound};
    match type_ref.unannotated() {
        TypeRef::Wildcard { bound: None } => TypeArg::Star,
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, t)),
        } => TypeArg::Covariant(resolve_type_ref_impl_bounded(db, file_import_map, t, guard)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, t)),
        } => TypeArg::Contravariant(resolve_type_ref_impl_bounded(db, file_import_map, t, guard)),
        other => TypeArg::Invariant(resolve_type_ref_impl_bounded(
            db,
            file_import_map,
            other,
            guard,
        )),
    }
}

/// Preserve wildcard variance while resolving a signature's type arguments.
pub fn resolve_signature_type_arg<'db>(
    type_ref: &vlie_item_tree::TypeRef,
    resolve: &impl Fn(&vlie_item_tree::TypeRef) -> Type<'db>,
) -> TypeArg<'db> {
    use vlie_item_tree::{TypeRef, WildcardBound};
    match type_ref.unannotated() {
        TypeRef::Wildcard { bound: None } => TypeArg::Star,
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, t)),
        } => TypeArg::Covariant(resolve(t)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, t)),
        } => TypeArg::Contravariant(resolve(t)),
        other => TypeArg::Invariant(resolve(other)),
    }
}
