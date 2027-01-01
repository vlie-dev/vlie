// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lexical type-scope resolution for class headers, local and anonymous class
//! headers, and expressions inside bodies.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declaration_index::{ClassViewKey, TypeParameterScope, TypeScope};
use vlie_hir_queries::{FunctionLoc, declaring_body, function_body, local_class_type_id};
use vlie_item_tree::{Name as WrittenName, TypeRef};
use vlie_salsa::{Db, DeclOrigin, TypeId};

use crate::import_map::FileImportMap;
use crate::type_imports::{
    HeaderScope, TypeImports, class_named_in_file_with_args, resolved_alias_loc_class,
};

use super::nested::{declared_member, inherited_nested_types_in, resolve_nested_type_in};
use super::supertypes::body_supertype_type_refs;
use super::{source_file, view_of};

/// Resolve a written type reference inside the lexical header scope of a local
/// or anonymous class `owner`, honoring own type parameters, local classes,
/// enclosing method/class type parameters (shadowing), enclosing classes, and
/// file imports.
pub(crate) fn body_resolve_type_ref<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let (func, _) = declaring_body(db, owner)?;
    let file = source_file(db, owner)?;
    let scope = HeaderScope::of(db, file)?;
    let enclosing = body_scopes(db, func, owner);
    let (_, own_params) = body_supertype_type_refs(db, owner);
    class_in_body(db, &scope, owner, &enclosing, &own_params, ty)
}

/// Type parameters declared on the enclosing function/constructor and
/// enclosing classes of a local or anonymous class `owner` (innermost first),
/// as `(name, bounds)` pairs, so erasing supertype arguments erases shadowed
/// type variables to their declared bounds instead of leaving raw identifier
/// names.
pub(crate) fn body_enclosing_type_params(
    db: &dyn Db,
    owner: TypeId<'_>,
) -> Vec<(SmolStr, Box<[TypeRef]>)> {
    let mut out = Vec::new();
    let Some((func, _)) = declaring_body(db, owner) else {
        return out;
    };
    let push_tp = |out: &mut Vec<(SmolStr, Box<[TypeRef]>)>, name: &str, bounds: &[TypeRef]| {
        out.push((SmolStr::new(name), bounds.into()));
    };
    if func.inner_class(db).is_some() {
        if let Some((class, member_index)) = vlie_hir_queries::inner_method_member(db, func)
            && let Some(members) = vlie_hir_queries::local_or_anon_members(db, class)
        {
            match members.get(member_index as usize) {
                Some(vlie_item_tree::MemberItem::Method(f)) => {
                    for tp in &f.type_params {
                        push_tp(&mut out, tp.name.as_str(), &tp.bounds);
                    }
                }
                Some(vlie_item_tree::MemberItem::Constructor(c)) => {
                    for tp in &c.type_params {
                        push_tp(&mut out, tp.name.as_str(), &tp.bounds);
                    }
                }
                _ => {}
            }
        }
    } else if let Some(file) = db.lookup_file(func.file(db))
        && let Some(method) = func.declaration(db, vlie_item_tree::queries::item_tree(db, file))
    {
        for tp in &method.type_params {
            push_tp(&mut out, tp.name.as_str(), &tp.bounds);
        }
    }
    let view = view_of(db, owner);
    for enclosing in body_scopes(db, func, owner) {
        if matches!(enclosing.origin(db), DeclOrigin::Local { .. }) {
            if let Some(cls) = vlie_hir_queries::local_class_item(db, enclosing) {
                for tp in &cls.type_params {
                    push_tp(&mut out, tp.name.as_str(), &tp.bounds);
                }
            }
        } else {
            let decl = vlie_declaration_index::type_decl_in(db, view, enclosing);
            for tp in decl.type_params(db).iter() {
                push_tp(&mut out, tp.name.as_str(), &tp.bounds);
            }
        }
    }
    out
}

/// Walk enclosing body-class parents from `owner` with a cycle guard so
/// malformed `parent_local_index` / `inner_class_type_id` chains terminate.
pub(crate) fn collect_body_scope_chain<'db>(
    owner: TypeId<'db>,
    mut parent_of: impl FnMut(TypeId<'db>) -> Option<TypeId<'db>>,
) -> Vec<TypeId<'db>> {
    let mut scopes = Vec::new();
    let mut visited = FxHashSet::from_iter([owner]);
    let mut current = owner;
    while let Some(parent) = parent_of(current) {
        if !visited.insert(parent) {
            break;
        }
        scopes.push(parent);
        current = parent;
    }
    scopes
}

/// Enclosing classes, innermost first, including the member classes of
/// local or anonymous classes along the declaring function's chain.
pub(crate) fn body_scopes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    owner: TypeId<'db>,
) -> Vec<TypeId<'db>> {
    let mut scopes = collect_body_scope_chain(owner, |current| {
        let (creator, index) = declaring_body(db, current)?;
        let body = &function_body(db, creator).body;
        let parent = if matches!(current.origin(db), DeclOrigin::Local { .. }) {
            body.local_classes.get(index as usize).and_then(|info| {
                info.parent_local_index
                    .and_then(|i| local_class_type_id(db, body, creator, i))
                    .or_else(|| {
                        info.parent_anonymous_index
                            .map(|i| vlie_hir_queries::anonymous_class_type_id(db, creator, i))
                    })
            })
        } else {
            None
        };
        parent.or_else(|| vlie_hir_queries::inner_class_type_id(db, creator))
    });
    scopes.extend(crate::enclosing_type_ids(db, func));
    scopes
}

/// The body scope where a class is a statement or expression, rather
/// than a member of another body class. Its position also determines which
/// local declarations are captured by its own members.
fn declaring_body_scope<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
) -> Option<(FunctionLoc<'db>, Option<rowan::TextSize>)> {
    let (func, index) = declaring_body(db, owner)?;
    let body = &function_body(db, func).body;
    match owner.origin(db) {
        DeclOrigin::Local { .. } => {
            let info = body.local_classes.get(index as usize)?;
            if info.parent_local_index.is_some() || info.parent_anonymous_index.is_some() {
                return None;
            }
            Some((func, Some(info.declaration_site.start_in_body())))
        }
        DeclOrigin::Anonymous { .. } => {
            let info = body.anonymous_classes.get(index as usize)?;
            Some((
                func,
                info.declaration_site
                    .as_ref()
                    .map(|site| site.start_in_body()),
            ))
        }
        _ => None,
    }
}

/// What a scope makes of a simple type name: the class it binds it to, or
/// nothing it can be, a type parameter or an ambiguous name, which hides the
/// name from the scopes further out all the same.
enum ScopeName<'db> {
    Class(TypeId<'db>),
    Shadowed,
    Missing,
}

/// What `head` names among the local classes of `func`'s body in scope at
/// `at` and, when `parameters` includes them, `func`'s type parameters.
fn body_scope_name<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    at: Option<rowan::TextSize>,
    parameters: TypeParameterScope,
    head: &str,
) -> ScopeName<'db> {
    let body = &function_body(db, func).body;
    // JLS 6.3: only the local class declarations whose block encloses the
    // use and whose declaration starts before it are in scope.
    let local = body
        .local_classes
        .iter()
        .enumerate()
        .filter(|(_, info)| {
            info.parent_local_index.is_none()
                && info.parent_anonymous_index.is_none()
                && info.name.as_str() == head
        })
        .filter_map(|(i, _)| {
            let scope = vlie_hir_queries::body_sites(db, func).local_class_scope_in_body(i)?;
            at.is_none_or(|at| {
                scope.declared_in_body().start() <= at
                    && scope.block_in_body().contains_inclusive(at)
            })
            .then_some((i, scope.declared_in_body().start()))
        })
        .max_by_key(|(_, start)| *start)
        .and_then(|(i, _)| u32::try_from(i).ok())
        .and_then(|i| local_class_type_id(db, body, func, i));
    if let Some(local) = local {
        return ScopeName::Class(local);
    }
    if !parameters.includes() {
        return ScopeName::Missing;
    }
    if func.inner_class(db).is_some() {
        if let Some((class, member_index)) = vlie_hir_queries::inner_method_member(db, func)
            && let Some(members) = vlie_hir_queries::local_or_anon_members(db, class)
            && let Some(params) = match members.get(member_index as usize) {
                Some(vlie_item_tree::MemberItem::Method(f)) => Some(&f.type_params),
                Some(vlie_item_tree::MemberItem::Constructor(c)) => Some(&c.type_params),
                Some(vlie_item_tree::MemberItem::Property(p)) => Some(&p.type_params),
                _ => None,
            }
            && params.iter().any(|tp| tp.name.as_str() == head)
        {
            return ScopeName::Shadowed;
        }
    } else if let Some(file) = db.lookup_file(func.file(db)) {
        let tree = vlie_item_tree::queries::item_tree(db, file);
        if func
            .declaration(db, tree)
            .is_some_and(|method| method.type_params.iter().any(|tp| tp.name.as_str() == head))
            || func
                .property_item(db, tree)
                .is_some_and(|prop| prop.type_params.iter().any(|tp| tp.name.as_str() == head))
        {
            return ScopeName::Shadowed;
        }
    }
    ScopeName::Missing
}

/// What `head` names among the member types and type parameters of `class`,
/// whose code the importing file holds.
#[expect(
    clippy::too_many_arguments,
    reason = "internal scope-walk helper threading alias arguments and depth"
)]
fn class_scope_name<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    class: TypeId<'db>,
    parameters: TypeParameterScope,
    head: &str,
    head_args: &[TypeRef],
    header: Option<TypeId<'db>>,
    depth: usize,
    resolve_arg: &dyn Fn(&TypeRef, usize) -> Option<TypeId<'db>>,
) -> ScopeName<'db> {
    // A Kotlin class's code sees the typealiases it declares and inherits
    // beside its nested classes.
    if imports.language().is_kotlin() {
        let written = TypeRef::named([], WrittenName::new(head));
        let enclosing = [class];
        let scope = TypeScope {
            header,
            type_parameters: parameters,
            ..TypeScope::in_classes(db, imports.file(), &enclosing)
        };
        if let Some(loc) =
            vlie_declarations_kotlin::enclosing_type_alias_in_scope(db, scope, &written)
        {
            return resolved_alias_loc_class(db, imports, loc, head_args, depth + 1, resolve_arg)
                .map_or(ScopeName::Shadowed, ScopeName::Class);
        }
    }
    let view = imports.view(db);
    if let Some(member) = declared_member(db, view, class, head) {
        return ScopeName::Class(member);
    }
    if parameters.includes()
        && vlie_hir_queries::class_type_params(db, view, class)
            .iter()
            .any(|tp| tp.name.as_str() == head)
    {
        return ScopeName::Shadowed;
    }
    if imports.language().is_kotlin()
        && let Some(companion) =
            vlie_declarations_kotlin::companion_classifier_scope(db, view, class, header)
        && let Some(member) = declared_member(db, view, companion, head)
    {
        return ScopeName::Class(member);
    }
    match inherited_nested_types_in(db, view, class, head).as_slice() {
        [(member, _)] => ScopeName::Class(*member),
        [] => ScopeName::Missing,
        _ => ScopeName::Shadowed,
    }
}

/// The class `ty` names inside the classes of `written`, the answer
/// `vlie-declaration-index` reads through [`vlie_declaration_index::DeclarationResolver`].
pub(super) fn class_named<'db>(
    db: &'db dyn Db,
    written: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let scope = HeaderScope::of(db, written.file)?;
    class_in_scopes(db, &scope, written, ty)
}

/// The class `ty` names in `scope`'s file inside the `enclosing` classes,
/// innermost first. JLS 6.3, 8.1.4: a class's own member types are not in
/// scope in its header, so a clause passes the classes around its own.
pub(super) fn class_in_scopes<'db>(
    db: &'db dyn Db,
    scope: &HeaderScope,
    written: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    class_in_scopes_bounded(db, scope, written, ty, 0)
}

fn class_in_scopes_bounded<'db>(
    db: &'db dyn Db,
    scope: &HeaderScope,
    written: TypeScope<'_, 'db>,
    ty: &TypeRef,
    depth: usize,
) -> Option<TypeId<'db>> {
    if depth > vlie_declarations_kotlin::MAX_ALIAS_EXPANSION_DEPTH {
        return None;
    }
    let imports = TypeImports::Header(scope);
    let view = imports.view(db);
    let resolve_arg = |arg: &TypeRef, next_depth: usize| {
        class_in_scopes_bounded(db, scope, written, arg, next_depth)
    };
    let head_args = simple_type_args(ty);
    resolve_from_head(
        db,
        imports,
        written,
        ty,
        depth,
        |head| {
            first_binding(
                written
                    .type_parameters
                    .at_head(ty)
                    .classes(db, view, written.enclosing)
                    .map(|(class, parameters)| {
                        class_scope_name(
                            db,
                            imports,
                            class,
                            parameters,
                            head,
                            head_args,
                            written.header,
                            depth,
                            &resolve_arg,
                        )
                    }),
            )
        },
        || class_named_in_file_with_args(db, imports, ty, depth, &resolve_arg),
        &resolve_arg,
    )
}

/// The name in the body that declares `class` at its declaration site.
fn declaring_body_scope_name<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    parameters: TypeParameterScope,
    head: &str,
) -> ScopeName<'db> {
    declaring_body_scope(db, class).map_or(ScopeName::Missing, |(func, at)| {
        body_scope_name(db, func, at, parameters, head)
    })
}

/// Whether the body-local or anonymous class `class` captures outer class
/// type parameters. In Kotlin, a nested class inside a local or anonymous
/// class captures outer parameters only when declared `inner`.
fn body_class_captures_outer(db: &dyn Db, class: TypeId<'_>, is_kotlin: bool) -> bool {
    if !vlie_hir_queries::is_inner_body_class(db, class) {
        return false;
    }
    if is_kotlin
        && matches!(class.origin(db), DeclOrigin::Local { .. })
        && let Some((func, index)) = declaring_body(db, class)
    {
        let body = &function_body(db, func).body;
        if let Some(info) = body.local_classes.get(index as usize)
            && (info.parent_local_index.is_some() || info.parent_anonymous_index.is_some())
        {
            return vlie_hir_queries::local_class_item(db, class)
                .is_some_and(|item| item.modifiers.contains(vlie_item_tree::Modifiers::INNER));
        }
    }
    true
}

/// The name within enclosing classes, including the captured local type
/// declarations in the bodies that create those classes. `innermost` is the
/// type parameter scope the name is written in.
#[expect(
    clippy::too_many_arguments,
    reason = "internal body-scope walk threading alias arguments and depth"
)]
fn body_class_scope_name<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    enclosing: &[TypeId<'db>],
    innermost: TypeParameterScope,
    head: &str,
    head_args: &[TypeRef],
    header: Option<TypeId<'db>>,
    depth: usize,
    resolve_arg: &dyn Fn(&TypeRef, usize) -> Option<TypeId<'db>>,
) -> ScopeName<'db> {
    let mut parameters = innermost;
    let view = imports.view(db);
    let is_kotlin = imports.language().is_kotlin();
    for &class in enclosing {
        match class_scope_name(
            db,
            imports,
            class,
            parameters,
            head,
            head_args,
            header,
            depth,
            resolve_arg,
        ) {
            ScopeName::Missing => {}
            found => return found,
        }
        match declaring_body_scope_name(db, class, innermost, head) {
            ScopeName::Missing => {}
            found => return found,
        }
        parameters = if matches!(
            class.origin(db),
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
        ) {
            if body_class_captures_outer(db, class, is_kotlin) {
                parameters
            } else {
                parameters.without_capture()
            }
        } else {
            parameters.outside(db, view, class)
        };
    }
    ScopeName::Missing
}

/// The class `ty` names in the clause of the local or anonymous class
/// `owner`, inside the classes `enclosing`.
pub(super) fn class_in_body<'db>(
    db: &'db dyn Db,
    scope: &HeaderScope,
    owner: TypeId<'db>,
    enclosing: &[TypeId<'db>],
    own_params: &[vlie_item_tree::TypeParam],
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    class_in_body_bounded(db, scope, owner, enclosing, own_params, ty, 0)
}

fn class_in_body_bounded<'db>(
    db: &'db dyn Db,
    scope: &HeaderScope,
    owner: TypeId<'db>,
    enclosing: &[TypeId<'db>],
    own_params: &[vlie_item_tree::TypeParam],
    ty: &TypeRef,
    depth: usize,
) -> Option<TypeId<'db>> {
    if depth > vlie_declarations_kotlin::MAX_ALIAS_EXPANSION_DEPTH {
        return None;
    }
    let imports = TypeImports::Header(scope);
    let own_names: Vec<&str> = own_params.iter().map(|tp| tp.name.as_str()).collect();
    let written = TypeScope {
        header: Some(owner),
        own_parameters: &own_names,
        ..TypeScope::in_classes(db, scope.file(), enclosing)
    };
    let parameters = written.type_parameters.at_head(ty);
    let resolve_arg = |arg: &TypeRef, next_depth: usize| {
        class_in_body_bounded(db, scope, owner, enclosing, own_params, arg, next_depth)
    };
    let head_args = simple_type_args(ty);
    resolve_from_head(
        db,
        imports,
        written,
        ty,
        depth,
        |head| match declaring_body_scope_name(db, owner, parameters, head) {
            ScopeName::Missing => body_class_scope_name(
                db,
                imports,
                enclosing,
                parameters,
                head,
                head_args,
                Some(owner),
                depth,
                &resolve_arg,
            ),
            found => found,
        },
        || class_named_in_file_with_args(db, imports, ty, depth, &resolve_arg),
        &resolve_arg,
    )
}

/// The class `ty` names at an expression in `func`'s body. A type name in
/// an expression sees the local declarations at its position, the class's
/// own members, then the scopes around its class, before file imports.
pub fn class_in_expression<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    at: Option<rowan::TextSize>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    class_in_expression_bounded(db, fim, func, at, ty, 0)
}

fn class_in_expression_bounded<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    at: Option<rowan::TextSize>,
    ty: &TypeRef,
    depth: usize,
) -> Option<TypeId<'db>> {
    if depth > vlie_declarations_kotlin::MAX_ALIAS_EXPANSION_DEPTH {
        return None;
    }
    let imports = TypeImports::Map(fim);
    let enclosing = match vlie_hir_queries::inner_class_type_id(db, func) {
        Some(owner) => {
            let mut scopes = vec![owner];
            scopes.extend(body_scopes(db, func, owner));
            scopes
        }
        None => crate::enclosing_type_ids(db, func),
    };
    let source_start = enclosing
        .iter()
        .position(|class| matches!(class.origin(db), DeclOrigin::Source(_)))
        .unwrap_or(enclosing.len());
    let (body_classes, source_classes) = enclosing.split_at(source_start);
    let source_path: &[SmolStr] = source_classes
        .first()
        .map_or(&[], |class| class.fqn_ref(db).class_path.as_ref());
    let is_kotlin = fim.language.is_kotlin();
    let mut remaining_params = TypeParameterScope::for_file(db, fim.file);
    for &class in body_classes {
        if !body_class_captures_outer(db, class, is_kotlin) {
            remaining_params = remaining_params.without_capture();
        }
    }
    let written = TypeScope::in_classes(db, fim.file, &enclosing);
    let parameters = written.type_parameters.at_head(ty);
    let resolve_arg = |arg: &TypeRef, next_depth: usize| {
        class_in_expression_bounded(db, fim, func, at, arg, next_depth)
    };
    let head_args = simple_type_args(ty);
    resolve_from_head(
        db,
        imports,
        written,
        ty,
        depth,
        |head| match body_scope_name(db, func, at, parameters, head) {
            ScopeName::Missing => body_class_scope_name(
                db,
                imports,
                body_classes,
                parameters,
                head,
                head_args,
                None,
                depth,
                &resolve_arg,
            ),
            found => found,
        },
        // The source-class lookup also follows a Java name through the
        // bounds of a type variable, as in `T.Nested`, preserving any capture
        // boundary cleared by non-`inner` local nested classes above.
        || {
            crate::receivers::resolve_type_ref_to_id_in_class_scope_with_params(
                db,
                fim,
                ty,
                source_path,
                remaining_params,
            )
        },
        &resolve_arg,
    )
}

fn simple_type_args(ty: &TypeRef) -> &[TypeRef] {
    match ty.unannotated() {
        TypeRef::Named {
            qualifier,
            type_args,
            ..
        } if qualifier.is_empty() => type_args.as_ref(),
        _ => &[],
    }
}

fn first_binding<'db>(mut scopes: impl Iterator<Item = ScopeName<'db>>) -> ScopeName<'db> {
    scopes
        .find(|name| !matches!(name, ScopeName::Missing))
        .unwrap_or(ScopeName::Missing)
}

/// The class `ty` names when `in_classes` tells what its first name is in
/// the classes and bodies around it. The rest of a qualified name follows
/// the member types of the first (JLS 6.5.5.2). The caller resolves a name
/// no inner scope binds through the remaining classes or file imports.
#[expect(
    clippy::too_many_arguments,
    reason = "internal head-resolution combinator threading alias expansion state"
)]
fn resolve_from_head<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    written: TypeScope<'_, 'db>,
    ty: &TypeRef,
    depth: usize,
    in_classes: impl Fn(&str) -> ScopeName<'db>,
    fallback: impl FnOnce() -> Option<TypeId<'db>>,
    resolve_arg: &dyn Fn(&TypeRef, usize) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    if written.shadows_head(ty) {
        return None;
    }
    let Some(head) = type_head(ty) else {
        return fallback();
    };
    let found = match in_classes(head) {
        ScopeName::Class(start) => {
            let view = imports.view(db);
            follow_tail(db, view, start, ty)
        }
        ScopeName::Shadowed => None,
        ScopeName::Missing => fallback(),
    };
    // `Outer.Alias` names no class, and denotes the one the alias stands for.
    let qualified = matches!(
        ty.unannotated(),
        TypeRef::Named { qualifier, .. } if !qualifier.is_empty()
    );
    if found.is_none() && qualified && imports.language().is_kotlin() {
        let loc = vlie_declarations_kotlin::enclosing_type_alias_in_scope(db, written, ty)?;
        let use_args = match ty.unannotated() {
            TypeRef::Named { type_args, .. } => type_args.as_ref(),
            _ => &[],
        };
        return resolved_alias_loc_class(db, imports, loc, use_args, depth + 1, resolve_arg);
    }
    found
}

fn type_head(ty: &TypeRef) -> Option<&str> {
    match ty.unannotated() {
        TypeRef::Named {
            qualifier, name, ..
        } => Some(qualifier.first().unwrap_or(name).as_str()),
        _ => None,
    }
}

fn follow_tail<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    start: TypeId<'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    let Some((_, rest)) = qualifier.split_first() else {
        return Some(start);
    };
    rest.iter().chain([name]).try_fold(start, |owner, segment| {
        resolve_nested_type_in(db, view, owner, segment.as_str()).type_id()
    })
}
