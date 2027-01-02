// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declared bounds of a source or class-file type variable, with
//! their own type arguments: `T extends Iterable<Foo>`'s bound is
//! `Iterable<Foo>`, not raw `Iterable` (JLS 4.4).

use vlie_extension_declarations::extensions::source_declarations;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Type, TypeKind};

use crate::type_resolve::resolve_type_ref_with_type_params;

/// The class and interface types among the declared bounds of the type
/// variable `owner`'s `index`-th, resolved with their arguments, for a type
/// variable of a source or class-file declaration. A Kotlin function bound
/// contributes its parameterized function class. A bound naming another
/// type variable is left out. `None` when the declaration can't be read,
/// so the caller falls back to the bare bound classes.
pub fn declared_bound_types<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Option<Vec<Type<'db>>> {
    declared_bounds_as_written(db, view, owner, index).map(|bounds| {
        bounds
            .into_iter()
            .flat_map(|ty| applied_bound_parts_in_view(db, view, ty))
            .collect()
    })
}

/// The leftmost declared bound of the type variable `owner`'s `index`-th,
/// as written, whatever it names: `<U extends T>`'s is the type variable
/// `T`, and `<V extends Comparable<V> & Cloneable>`'s is `Comparable<V>`.
/// Erasure maps a type variable to the erasure of this bound (JLS 4.6).
/// `None` for an owner [`declared_bound_types`] can't read, or a variable
/// declared with no bound.
pub fn leftmost_declared_bound<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Option<Type<'db>> {
    let first = *declared_bounds_as_written(db, view, owner, index)?.first()?;
    match first.kind(db) {
        TypeKind::Intersection(parts) => parts.first().copied(),
        _ => Some(first),
    }
}

/// Resolved upper bounds of a source or binary type parameter, retaining
/// type-variable bounds for a caller walking the hierarchy.
pub fn type_parameter_upper_bounds<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Vec<Type<'db>> {
    if let Some(bounds) = declared_bounds_as_written(db, view, owner, index) {
        return bounds;
    }
    let mut bounds: Vec<_> = type_param_bound_classes(db, view, owner, index)
        .iter()
        .map(|&base| {
            Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::new([]),
                    outer: None,
                },
                vlie_type_model::Nullability::NotNull,
            )
        })
        .collect();
    bounds.extend(
        type_param_bound_siblings(db, view, owner, index)
            .iter()
            .map(|&index| {
                Type::new(
                    db,
                    TypeKind::TypeParam { owner, index },
                    vlie_type_model::Nullability::NotNull,
                )
            }),
    );
    bounds
}

/// Each declared bound of the type variable `owner`'s `index`-th, resolved
/// with its arguments and kept as declared: a type variable bound stays a
/// type variable, and `A & B` stays one intersection when written as such.
/// `None` when the type parameter's declaration can't be found.
pub fn declared_bounds_as_written<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Option<Vec<Type<'db>>> {
    let mut bounds = match owner.origin(db) {
        DeclOrigin::MethodTypeParams {
            file,
            top_level,
            nesting,
            member_index,
        }
        | DeclOrigin::TypeAliasTypeParams {
            file,
            top_level,
            nesting,
            member_index,
        } => {
            let loc = vlie_declaration_types::ItemLoc { top_level, nesting };
            method_type_param_bound_types(db, owner, file, &loc, member_index, index)
        }
        DeclOrigin::Source(file) => class_type_param_bound_types(db, owner, file, index),
        DeclOrigin::Bytecode | DeclOrigin::BytecodeMethodTypeParams { .. } => {
            bytecode_type_param_bound_types(db, view, owner, index)
        }
        DeclOrigin::Local { file, .. } => {
            local_class_type_param_bound_types(db, owner, file, index)
        }
        DeclOrigin::InnerMethodTypeParams { .. } => {
            inner_method_type_param_bound_types(db, owner, index)
        }
        DeclOrigin::LocalFunctionTypeParams { .. } => local_function_bound_types(db, owner, index),
        _ => None,
    }?;
    for bound in &mut bounds {
        *bound = vlie_type_views::platform_reading::canonicalize_type_in_view(db, view, *bound);
    }
    Some(bounds)
}

/// Read the class-file signature in the caller's class view. Method bounds
/// can refer to either their own variables or those of the declaring class;
/// both sets come from the copy that declares the method.
/// Most-specific inference (JLS 18.5.4) treats the first candidate's
/// variables as rigid, so their parameterized upper bounds must remain
/// available even when both candidates come from class files.
fn bytecode_type_param_bound_types<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Option<Vec<Type<'db>>> {
    let declaration = vlie_declaration_index::type_decl_in(db, view, owner);
    let params = declaration.type_params(db);
    let tp = params.get(usize::from(index))?;
    let names: Vec<_> = params
        .iter()
        .enumerate()
        .map(|(i, tp)| (tp.name.as_str(), i as u16))
        .collect();
    let class = declaration.bytecode_method_class_type_params(db);
    let class_names: Vec<_> = class
        .iter()
        .flat_map(|(_, params)| params.iter().enumerate())
        .map(|(i, tp)| (tp.name.as_str(), i as u16))
        .collect();
    let enclosing = class
        .as_ref()
        .map(|(owner, _)| (class_names.as_slice(), *owner));
    Some(
        tp.bounds
            .iter()
            .map(|bound| {
                crate::type_resolve::resolve_classfile_type_ref(
                    db, view, bound, &names, owner, enclosing,
                )
            })
            .collect(),
    )
}

/// The file declaring the type variables `origin` owns, `None` for a class
/// file's.
fn declaring_file(origin: &DeclOrigin) -> Option<vlie_salsa::FileId> {
    match origin {
        DeclOrigin::Source(file)
        | DeclOrigin::MethodTypeParams { file, .. }
        | DeclOrigin::TypeAliasTypeParams { file, .. }
        | DeclOrigin::LocalFunctionTypeParams { file, .. }
        | DeclOrigin::Local { file, .. }
        | DeclOrigin::Anonymous { file, .. } => Some(*file),
        DeclOrigin::InnerMethodTypeParams { class_origin, .. } => declaring_file(class_origin),
        DeclOrigin::Bytecode
        | DeclOrigin::BytecodeMethodTypeParams { .. }
        | DeclOrigin::Schema { .. }
        | DeclOrigin::Error => None,
    }
}

/// Whether javac attributes the declared `bounds` of a type variable `owner`
/// owns as erroneous (JLS 4.4): in Java, a bound after the first that names
/// a class, which J14009 reports, makes the variable's whole bound an error
/// type, which bounds no inference variable. `<Z extends A & B>` with two
/// classes then infers `Z` from its arguments alone, and a mismatch shows
/// where the result is used, as javac reports it. A Kotlin variable's bounds
/// stand.
pub fn bound_is_erroneous<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    bounds: &[Type<'db>],
) -> bool {
    is_declared_in_java_source(db, owner)
        && bounds
            .iter()
            .flat_map(|bound| match bound.kind(db) {
                TypeKind::Intersection(parts) => parts.to_vec(),
                _ => vec![*bound],
            })
            .skip(1)
            .any(|part| match part.kind(db) {
                TypeKind::Applied { base, .. } => matches!(
                    vlie_declaration_index::type_decl_in(db, view, *base).kind(db),
                    vlie_declaration_types::DeclKind::Class
                        | vlie_declaration_types::DeclKind::ValueClass
                        | vlie_declaration_types::DeclKind::Enum
                        | vlie_declaration_types::DeclKind::Record
                ),
                TypeKind::TypeParam { .. } => true,
                _ => false,
            })
}

/// Whether the bound of the type variable `owner`'s `index`-th leads back into
/// itself through its siblings, as `<A extends B, B extends A>` has it. javac
/// reports it at the declaration (`Check.checkNonCyclic`, JLS 4.4) and gives
/// the variable an error type for its bound. A Kotlin variable's bounds
/// stand.
pub fn bound_is_cyclic<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> bool {
    if !is_declared_in_java_source(db, owner) {
        return false;
    }
    // Iterative DFS over sibling type-parameter bounds (JLS 4.4). Follow
    // every sibling bound rather than only the first so malformed multi-bound
    // declarations (`<A extends B & C, B extends Runnable, C extends A>`) are
    // caught as cyclic too.
    let mut visited = rustc_hash::FxHashSet::default();
    let mut stack: Vec<u16> = type_param_bound_siblings(db, view, owner, index)
        .iter()
        .copied()
        .collect();
    while let Some(next) = stack.pop() {
        if next == index {
            return true;
        }
        if visited.insert(next) {
            stack.extend(
                type_param_bound_siblings(db, view, owner, next)
                    .iter()
                    .copied(),
            );
        }
    }
    false
}

/// Whether a Java source file declares the type variables `owner` owns.
fn is_declared_in_java_source<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> bool {
    declaring_file(&owner.origin(db))
        .and_then(|file| db.lookup_file(file))
        .is_some_and(|sf| sf.language(db) == vlie_salsa::Language::Java)
}

/// The declared bounds of the `index`-th type parameter of a method of a
/// local or anonymous class, whose owner is `owner` (ADR-0651), read in the
/// scopes the walker reads the method's signature in: its own type
/// parameters, then the scopes around the class and the file's imports
/// (`supertypes::body_class_signature_name`). `<T
/// extends JCTree> T copy(T t)` in a `new TreeCopier<Void>() { ... }` has
/// `JCTree` as `T`'s bound, and spring's `<T extends Bar>` on an anonymous
/// `ConverterFactory`'s method the enclosing class's member `Bar` beside a
/// class `Bar` of the package.
fn inner_method_type_param_bound_types<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
) -> Option<Vec<Type<'db>>> {
    let type_params = vlie_hir_queries::inner_method_type_params(db, owner)?;
    let tp = type_params.get(index as usize)?;
    let names: Vec<(&str, u16)> = type_params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.as_str(), idx)))
        .collect();
    let (class, _) = vlie_hir_queries::inner_method_owner_class(db, owner)?;
    let (declaring, _) = vlie_hir_queries::declaring_body(db, class)?;
    let sf = db.lookup_file(declaring.file(db))?;
    let fim = vlie_name_resolution::import_map::file_import_map(db, sf);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, fim.file);
    Some(
        tp.bounds
            .iter()
            .map(|b| {
                crate::supertypes::resolve_body_class_member_type_with_params(
                    db,
                    view,
                    &fim,
                    class,
                    b,
                    Some((&names, owner)),
                )
            })
            .collect(),
    )
}

/// The type parameters the method, constructor, or property `func` declares
/// and their owner, whether the item tree declares its class or a body does.
/// `None` for a body that declares no type parameters.
pub fn function_type_params<'db>(
    db: &'db dyn Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
) -> Option<(Box<[vlie_item_tree::TypeParam]>, TypeId<'db>)> {
    use vlie_item_tree::{Item, MemberItem};
    let file = func.file(db);
    if func.inner_step(db).is_some() {
        let (class, member_index) = vlie_hir_queries::inner_method_member(db, func)?;
        let type_params = if let Some(member) = vlie_hir_queries::inner_member_item(db, func) {
            match member {
                MemberItem::Method(m) => m.type_params,
                MemberItem::Constructor(c) => c.type_params,
                _ => return None,
            }
        } else {
            vlie_hir_queries::inner_property_item(db, func)?.type_params
        };
        if type_params.is_empty() {
            return None;
        }
        let owner = vlie_hir_queries::method_type_param_owner(db, file, class, member_index)?;
        return Some((type_params, owner));
    }
    let sf = db.lookup_file(file)?;
    let tree = source_declarations(db, sf);
    let loc = func.item_loc(db)?;
    let member_index = func.member(db)?;
    if loc.nesting.is_empty()
        && member_index == 0
        && let Some(item) = tree.items.get(loc.top_level as usize)
    {
        match item {
            Item::Function(f) => {
                if f.type_params.is_empty() {
                    return None;
                }
                let owner = vlie_declaration_index::source_method_type_param_owner(
                    db,
                    file,
                    loc,
                    0,
                    f.name.as_str(),
                );
                return Some((f.type_params.clone(), owner));
            }
            Item::Property(p) => {
                if p.type_params.is_empty() {
                    return None;
                }
                let owner = vlie_declaration_index::source_method_type_param_owner(
                    db,
                    file,
                    loc,
                    0,
                    p.name.as_str(),
                );
                return Some((p.type_params.clone(), owner));
            }
            _ => {}
        }
    }
    let member = vlie_declaration_index::class_member(tree, loc, member_index)?;
    let (type_params, name) = match member {
        MemberItem::Method(m) => (&m.type_params, m.name.as_str()),
        MemberItem::Constructor(c) => (&c.type_params, vlie_item_tree::CONSTRUCTOR_NAME),
        MemberItem::Property(p) => (&p.type_params, p.name.as_str()),
        _ => return None,
    };
    if type_params.is_empty() {
        return None;
    }
    let owner =
        vlie_declaration_index::source_method_type_param_owner(db, file, loc, member_index, name);
    Some((type_params.clone(), owner))
}

/// Resolves a local function's declared bounds in its actual body scope,
/// including type variables of lexically enclosing functions.
fn local_function_bound_types<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
) -> Option<Vec<Type<'db>>> {
    use crate::type_resolve::BodyTypeName;

    let (func, binding, params) = vlie_hir_queries::local_function_type_params(db, owner)?;
    let tp = params.get(usize::from(index))?;
    let names: Vec<_> = params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| u16::try_from(i).ok().map(|i| (tp.name.as_str(), i)))
        .collect();
    let file = func.file(db);
    let sf = db.lookup_file(file)?;
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file);
    let body = vlie_hir_queries::function_body(db, func);
    let site = body.source_map.binding_source(binding)?.as_ref()?;
    let enclosing = vlie_hir_queries::inner_class_type_id(db, func).or_else(|| {
        let loc = func.item_loc(db)?;
        vlie_declaration_index::navigate_class_item(source_declarations(db, sf), loc)?;
        crate::supertypes::enclosing_class_tid(db, file, loc.top_level, &loc.nesting)
    });
    let frames = body_parameter_frames(db, func, site);
    let lookup = |name: &str| {
        let scoped = crate::supertypes::body_scope_name(
            db,
            view,
            func,
            &body.body,
            vlie_declaration_index::TypeParameterScope::for_file(db, file),
            name,
            Some(site.start_in_body()),
        );
        if let Some(BodyTypeName::Class(class)) = scoped
            && vlie_hir_queries::declaring_body(db, class).is_some_and(|(body, _)| body == func)
        {
            return scoped;
        }
        frame_parameter(&frames, name)
            .or_else(|| {
                crate::supertypes::body_class_lexical_name(
                    db,
                    view,
                    &fim,
                    enclosing?,
                    crate::supertypes::SignatureScope::Members,
                    name,
                )
                .map(crate::supertypes::SignatureTypeName::body_type_name)
            })
            .or(scoped)
    };
    Some(
        tp.bounds
            .iter()
            .map(|bound| {
                crate::type_resolve::resolve_type_ref_with_type_params_scoped(
                    db,
                    &fim,
                    bound,
                    &names,
                    owner,
                    enclosing.map(|class| (&[][..], class)),
                    Some(&lookup),
                )
            })
            .collect(),
    )
}

fn body_parameter_frames<'db>(
    db: &'db dyn Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    site: &vlie_hir_queries::CstPtr,
) -> Vec<(TypeId<'db>, Box<[vlie_item_tree::TypeParam]>)> {
    let mut frames = vlie_hir_queries::local_function_type_param_frames(db, func, site);
    if let Some((params, owner)) = function_type_params(db, func) {
        frames.push((owner, params));
    }
    frames
}

fn frame_parameter<'db>(
    frames: &[(TypeId<'db>, Box<[vlie_item_tree::TypeParam]>)],
    name: &str,
) -> Option<crate::type_resolve::BodyTypeName<'db>> {
    frames.iter().find_map(|(owner, params)| {
        let index = u16::try_from(
            params
                .iter()
                .position(|param| param.name.as_str() == name)?,
        )
        .ok()?;
        Some(crate::type_resolve::BodyTypeName::TypeVariable {
            owner: *owner,
            index,
        })
    })
}

/// The type variable of the body immediately enclosing a class. A local
/// function's type variables enter scope between the class and its outer
/// function, before the enclosing indexed or inner method's variables.
pub(super) fn declaring_body_parameter<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    name: &str,
) -> Option<crate::supertypes::SignatureTypeName<'db>> {
    let (func, index) = vlie_hir_queries::declaring_body(db, class)?;
    let body = vlie_hir_queries::function_body(db, func);
    let site = match class.origin_ref(db) {
        DeclOrigin::Local { .. } => Some(
            &body
                .body
                .local_classes
                .get(index as usize)?
                .declaration_site,
        ),
        DeclOrigin::Anonymous { .. } => body
            .body
            .anonymous_classes
            .get(index as usize)?
            .declaration_site
            .as_ref(),
        _ => return None,
    };
    let frames = if let Some(site) = site {
        body_parameter_frames(db, func, site)
    } else {
        function_type_params(db, func)
            .into_iter()
            .map(|(params, owner)| (owner, params))
            .collect()
    };
    match frame_parameter(&frames, name)? {
        crate::type_resolve::BodyTypeName::TypeVariable { owner, index } => {
            Some(crate::supertypes::SignatureTypeName::TypeVariable { owner, index })
        }
        crate::type_resolve::BodyTypeName::Class(_)
        | crate::type_resolve::BodyTypeName::Unresolved => None,
    }
}

/// Resolve a local class's declared bounds in its header scope, including
/// the declaring body's lexical class and captured method type parameters.
fn local_class_type_param_bound_types<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    file: vlie_salsa::FileId,
    index: u16,
) -> Option<Vec<Type<'db>>> {
    let class_item = vlie_hir_queries::local_class_item(db, owner)?;
    let tp = class_item.type_params.get(index as usize)?;
    let names: Vec<(&str, u16)> = class_item
        .type_params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.as_str(), idx)))
        .collect();
    let sf = db.lookup_file(file)?;
    let fim = vlie_name_resolution::import_map::file_import_map(db, sf);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file);
    Some(
        tp.bounds
            .iter()
            .map(|b| {
                crate::supertypes::resolve_body_class_type_with_params(
                    db,
                    view,
                    &fim,
                    owner,
                    b,
                    Some((&names, owner)),
                    crate::supertypes::SignatureScope::Header,
                )
            })
            .collect(),
    )
}

/// The declared bounds of the `index`-th type parameter of the *class or
/// interface* `owner` itself, with their own type arguments — the
/// class/interface-level counterpart of [`method_type_param_bound_types`].
/// `T extends Iterable<Foo>`'s bound resolves here to `Iterable<Foo>`, not
/// raw `Iterable`. `None` when `owner`'s class item can't be navigated in
/// `file`'s item tree (an unexpected shape), so the caller falls back to the
/// bare-`TypeId` resolution.
///
/// Without this, member lookup through a class-level type parameter's bound
/// (a `for (Foo f : xs)` over `xs: T` where `T extends Iterable<Foo>` is
/// declared on the *class*, not the method) resolved the bound to bare
/// `Iterable` with no type argument — `Iterable<E>`'s own `iterator()` then
/// had nothing to substitute `E` with, collapsing the loop variable to an
/// unbound placeholder and breaking every member access on it. Each bound
/// is kept as written.
fn class_type_param_bound_types<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    file: vlie_salsa::FileId,
    index: u16,
) -> Option<Vec<Type<'db>>> {
    let sf = db.lookup_file(file)?;
    let tree = source_declarations(db, sf);
    let fqn = owner.fqn(db);
    let class_item = vlie_declaration_index::class_item_for_fqn(tree, &fqn)?;
    let tp = class_item.type_params.get(index as usize)?;

    let names: Vec<(&str, u16)> = class_item
        .type_params
        .iter()
        .enumerate()
        .map(|(i, tp)| (tp.name.as_str(), i as u16))
        .collect();

    let view = vlie_declaration_index::ClassViewKey::of_file(db, file);
    let enclosing_tid = vlie_declaration_index::enclosing_class_type_id_in(db, view, owner);
    let enclosing: crate::type_resolve::EnclosingTypeParams<'_, 'db> =
        enclosing_tid.map(|tid| (&[][..], tid));
    let fim = vlie_name_resolution::import_map::file_import_map(db, sf);
    Some(
        tp.bounds
            .iter()
            .map(|b| resolve_type_ref_with_type_params(db, &fim, b, &names, owner, enclosing))
            .collect(),
    )
}

/// The declared bounds of the `index`-th type parameter of the source method
/// at `loc` / `member_index` (a top-level function when `loc` names one), with
/// their own type arguments — `<U extends Seq<T>>`'s bound is `Seq<T>`, not raw
/// `Seq`. Read from the method's own declaration and resolved against its
/// declaring file's imports, so it is right for a callee in another file as
/// much as for the function being walked. Each bound is kept as written.
fn method_type_param_bound_types<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    file: vlie_salsa::FileId,
    loc: &vlie_declaration_types::ItemLoc,
    member_index: u32,
    index: u16,
) -> Option<Vec<Type<'db>>> {
    use vlie_declaration_index::navigate_class_item;
    use vlie_item_tree::{Item, MemberItem};
    let sf = db.lookup_file(file)?;
    let tree = source_declarations(db, sf);
    let (type_params, class, cls_param_names_owned) = if loc.nesting.is_empty()
        && let Some(item) = tree.items.get(loc.top_level as usize)
        && matches!(
            item,
            Item::Function(_) | Item::Property(_) | Item::TypeAlias(_)
        ) {
        let type_params = match item {
            Item::Function(f) => &f.type_params,
            Item::Property(p) => &p.type_params,
            Item::TypeAlias(alias) => &alias.type_params,
            _ => return None,
        };
        (type_params, None, Vec::new())
    } else {
        let cls = navigate_class_item(tree, loc)?;
        let type_params = match cls.members.get(member_index as usize) {
            Some(MemberItem::Method(m)) => &m.type_params,
            Some(MemberItem::Constructor(c)) => &c.type_params,
            Some(MemberItem::Property(p)) => &p.type_params,
            Some(MemberItem::TypeAlias(alias)) => &alias.type_params,
            _ => return None,
        };
        let class = TypeId::new(
            db,
            DeclOrigin::Source(file),
            vlie_declaration_index::compute_fqn(file, tree, loc),
        );
        // The declaring class's own type parameters, so a bound written in
        // terms of one (`<C extends Collection<? super T>>` on
        // `MappingIterator<T>`) resolves `T` to a real `TypeParam` node
        // rather than failing outright to `Error` — an empty enclosing name
        // list here meant `T` was never even recognized as a name, let alone
        // substitutable with the receiver's actual type argument.
        let cls_param_names_owned: Vec<(String, u16)> = cls
            .type_params
            .iter()
            .enumerate()
            .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.to_string(), idx)))
            .collect();
        (type_params, Some(class), cls_param_names_owned)
    };
    let tp = type_params.get(index as usize)?;
    let fim = vlie_name_resolution::import_map::file_import_map(db, sf);
    let names: Vec<(&str, u16)> = type_params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.as_str(), idx)))
        .collect();
    let cls_param_names: Vec<(&str, u16)> = cls_param_names_owned
        .iter()
        .map(|(s, i)| (s.as_str(), *i))
        .collect();
    Some(
        tp.bounds
            .iter()
            .map(|b| {
                resolve_type_ref_with_type_params(
                    db,
                    &fim,
                    b,
                    &names,
                    owner,
                    class.map(|c| (cls_param_names.as_slice(), c)),
                )
            })
            .collect(),
    )
}

/// Whether a body declares the type variables `owner` owns, a local class's
/// or a local or anonymous class method's, whose declarations the class
/// provider (`vlie_declaration_index::type_decl`) can't reach.
fn is_body_declared_owner(db: &dyn Db, owner: TypeId<'_>) -> bool {
    matches!(
        owner.origin(db),
        DeclOrigin::Local { .. }
            | DeclOrigin::InnerMethodTypeParams { .. }
            | DeclOrigin::LocalFunctionTypeParams { .. }
    )
}

/// The classes the declared bounds of the type variable `owner`'s
/// `index`-th name, without their type arguments, whoever declares it: the
/// reader every check of a type variable against its bounds goes through.
pub fn type_param_bound_classes<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> std::sync::Arc<[TypeId<'db>]> {
    if !is_body_declared_owner(db, owner) {
        return vlie_declaration_index::type_decl_in(db, view, owner)
            .type_param_bounds(db, index as usize);
    }
    body_declared_bound_parts(db, view, owner, index)
        .into_iter()
        .filter_map(|part| match part.kind(db) {
            TypeKind::Applied { base, .. } => Some(*base),
            TypeKind::Function { .. } => {
                vlie_type_views::function_class::function_class(db, view, part).and_then(|class| {
                    match class.kind(db) {
                        TypeKind::Applied { base, .. } => Some(*base),
                        _ => None,
                    }
                })
            }
            _ => None,
        })
        .collect()
}

/// The indexes of the type variables of `owner` itself among the declared
/// bounds of its `index`-th, `[0]` for `U` in `<T, U extends T>`: the
/// counterpart of [`type_param_bound_classes`] for a bound that is a sibling
/// variable.
pub fn type_param_bound_siblings<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> std::sync::Arc<[u16]> {
    if !is_body_declared_owner(db, owner) {
        return vlie_declaration_index::type_decl_in(db, view, owner)
            .type_param_bound_vars(db, index as usize);
    }
    body_declared_bound_parts(db, view, owner, index)
        .into_iter()
        .filter_map(|part| match part.kind(db) {
            TypeKind::TypeParam { owner: o, index } if *o == owner => Some(*index),
            _ => None,
        })
        .collect()
}

/// Each declared bound of a body-declared type variable, an intersection
/// split into its parts.
fn body_declared_bound_parts<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Vec<Type<'db>> {
    declared_bounds_as_written(db, view, owner, index)
        .unwrap_or_default()
        .into_iter()
        .flat_map(|bound| match bound.kind(db) {
            TypeKind::Intersection(parts) => parts.to_vec(),
            _ => vec![bound],
        })
        .collect()
}

/// The class and interface types a resolved bound names, also lowering a
/// Kotlin function-type bound to its nominal `FunctionN`/`SuspendFunctionN`
/// class with arguments so typed bounds stay parallel to
/// [`type_param_bound_classes`].
pub fn applied_bound_parts_in_view<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Vec<Type<'db>> {
    let as_applied = |part: Type<'db>| match part.kind(db) {
        TypeKind::Applied { .. } => Some(part),
        TypeKind::Function { .. } if vlie_type_views::kotlin_view::is_kotlin(view) => {
            vlie_type_views::function_class::function_class(db, view, part)
        }
        _ => None,
    };
    if let Some(applied) = as_applied(ty) {
        return vec![applied];
    }
    if !matches!(ty.kind(db), TypeKind::Intersection(_)) {
        return Vec::new();
    }
    let mut pending = vec![ty];
    let mut seen = rustc_hash::FxHashSet::default();
    let mut bounds = Vec::new();
    while let Some(part) = pending.pop() {
        if !seen.insert(part) {
            continue;
        }
        match part.kind(db) {
            TypeKind::Intersection(parts) => pending.extend(parts.iter().rev().copied()),
            _ => {
                if let Some(applied) = as_applied(part) {
                    bounds.push(applied);
                }
            }
        }
    }
    bounds
}
