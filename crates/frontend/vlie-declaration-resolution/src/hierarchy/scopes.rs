// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lexical type-scope resolution for class headers, local and anonymous class
//! headers, and expressions inside bodies.
//!
//! A name is searched from the scope it is written in outward: the classes
//! around it, the bodies that declare those classes, and then the file. Java
//! and Kotlin differ in what a class puts in scope and in what the rest of a
//! qualified name can select, so each language has its own walk.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declaration_index::{ClassViewKey, TypeParameterScope, TypeScope};
use vlie_declarations_kotlin::{ClassifierLookup, ClassifierScope, MAX_ALIAS_EXPANSION_DEPTH};
use vlie_hir_queries::{FunctionLoc, declaring_body, function_body, local_class_type_id};
use vlie_item_tree::{MemberItem, Name, TypeParam, TypeRef, Visibility};
use vlie_salsa::{Db, DeclOrigin, TypeId};

use crate::import_map::FileImportMap;
use crate::receivers::{
    JavaName, JavaScope, TypeVar, java_class_named, java_class_scope_name, java_member_types,
};
use crate::type_imports::{
    HeaderScope, TypeImports, kotlin_class_named, kotlin_class_named_with_args,
    resolved_alias_loc_class,
};

use super::nested::declared_member;
use super::supertypes::body_supertype_type_refs;
use super::{direct_supertypes_in, source_file, view_of};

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

/// The type parameters in scope around the local or anonymous class `owner`,
/// innermost first, as `(name, bounds)` pairs, so erasing supertype arguments
/// erases shadowed type variables to their declared bounds instead of leaving
/// raw identifier names. They are those of each class around `owner` whose
/// parameters its code sees, and of the method, constructor or property whose
/// body declares `owner` or one of those classes.
pub(crate) fn body_enclosing_type_params(
    db: &dyn Db,
    owner: TypeId<'_>,
) -> Vec<(SmolStr, Box<[TypeRef]>)> {
    let (Some((func, _)), Some(file)) = (declaring_body(db, owner), source_file(db, owner)) else {
        return Vec::new();
    };
    let of_body = |class| {
        declaring_body_scope(db, class)
            .map(|(func, _)| declared_type_params(db, func))
            .unwrap_or_default()
    };
    let view = view_of(db, owner);
    let enclosing = body_scopes(db, func, owner);
    let mut out = of_body(owner);
    for (class, parameters) in TypeParameterScope::for_file(db, file).classes(db, view, &enclosing)
    {
        if parameters.includes() {
            out.extend(
                vlie_hir_queries::class_type_params(db, view, class)
                    .iter()
                    .map(|tp| (tp.name.clone(), tp.bounds.clone())),
            );
        }
        out.extend(of_body(class));
    }
    out.into_iter()
        .map(|(name, bounds)| (SmolStr::new(name.as_str()), bounds))
        .collect()
}

/// Enclosing classes, innermost first, including the member classes of
/// local or anonymous classes along the declaring function's chain.
pub fn body_scopes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    owner: TypeId<'db>,
) -> Vec<TypeId<'db>> {
    let mut scopes: Vec<_> = std::iter::successors(enclosing_body_class(db, owner), |&class| {
        enclosing_body_class(db, class)
    })
    .collect();
    scopes.extend(crate::enclosing_type_ids(db, func));
    scopes
}

/// The local or anonymous class around the local or anonymous class `class`:
/// the one it is a member of, or else the one whose member has the body that
/// declares it.
fn enclosing_body_class<'db>(db: &'db dyn Db, class: TypeId<'db>) -> Option<TypeId<'db>> {
    let (creator, index) = declaring_body(db, class)?;
    let body = &function_body(db, creator).body;
    let member_of = if matches!(class.origin(db), DeclOrigin::Local { .. }) {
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
    member_of.or_else(|| vlie_hir_queries::inner_class_type_id(db, creator))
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

/// The type parameters, each with its bounds, of the method, constructor or
/// property whose body `func` is, none for another body.
fn declared_type_params(db: &dyn Db, func: FunctionLoc<'_>) -> Vec<(Name, Box<[TypeRef]>)> {
    let read = |params: &[TypeParam]| {
        params
            .iter()
            .map(|tp| (tp.name.clone(), tp.bounds.clone()))
            .collect()
    };
    let of_member = |member: Option<&MemberItem>| match member {
        Some(MemberItem::Method(method)) => read(&method.type_params),
        Some(MemberItem::Constructor(constructor)) => read(&constructor.type_params),
        Some(MemberItem::Property(property)) => read(&property.type_params),
        _ => Vec::new(),
    };
    if func.inner_class(db).is_some() {
        let member = vlie_hir_queries::inner_method_member(db, func).and_then(|(class, index)| {
            let members = vlie_hir_queries::local_or_anon_members(db, class)?;
            members.into_iter().nth(index as usize)
        });
        return of_member(member.as_ref());
    }
    let Some(file) = db.lookup_file(func.file(db)) else {
        return Vec::new();
    };
    let tree = vlie_item_tree::queries::item_tree(db, file);
    match (func.function_item(db, tree), func.property_item(db, tree)) {
        (Some(function), _) => read(&function.type_params),
        (None, Some(property)) => read(&property.type_params),
        (None, None) => of_member(func.class_member(db, tree)),
    }
}

/// The local class of `func`'s body that `head` names at `at`, or at any
/// place in the body without one.
fn local_class_named<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    at: Option<rowan::TextSize>,
    head: &str,
) -> Option<TypeId<'db>> {
    let body = &function_body(db, func).body;
    // JLS 6.3: only the local class declarations whose block encloses the
    // use and whose declaration starts before it are in scope.
    body.local_classes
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
        .and_then(|(i, _)| local_class_type_id(db, body, func, u32::try_from(i).ok()?))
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

/// Name lookup for plugin inputs, before any source extension output.
pub(super) fn unaugmented_class_named<'db>(
    db: &'db dyn Db,
    written: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let scope = HeaderScope::of(db, written.file)?.unaugmented();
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
    let imports = TypeImports::Header(scope);
    if written.shadows_head(ty) {
        return None;
    }
    if scope.is_kotlin() {
        return kotlin_class_named(db, imports, written, ty);
    }
    let around = JavaScope {
        header: written.header,
        params: Vec::new(),
        enclosing: written.enclosing.to_vec(),
    };
    java_class_named(db, imports, ty, &[], |head| {
        java_scope_name(db, imports.view(db), &around, head)
    })
}

/// The class `ty` names in the clause of the local or anonymous class
/// `owner`, inside the classes `enclosing`.
pub(super) fn class_in_body<'db>(
    db: &'db dyn Db,
    scope: &HeaderScope,
    owner: TypeId<'db>,
    enclosing: &[TypeId<'db>],
    own_params: &[TypeParam],
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let own_names: Vec<&str> = own_params.iter().map(|tp| tp.name.as_str()).collect();
    let written = TypeScope {
        header: Some(owner),
        own_parameters: &own_names,
        ..TypeScope::in_classes(db, scope.file(), enclosing)
    };
    if scope.is_kotlin() {
        return kotlin_class_in_body(db, scope, owner, written, ty, 0);
    }
    if written.shadows_head(ty) {
        return None;
    }
    let imports = TypeImports::Header(scope);
    let view = imports.view(db);
    java_class_named(db, imports, ty, &[], |head| {
        // An anonymous class has no header: the type it names is written in
        // an expression.
        let in_header = matches!(owner.origin(db), DeclOrigin::Local { .. });
        let of_header = in_header
            .then(|| {
                local_class_beside(db, owner, head)
                    .map(|class| JavaName::Members(smallvec::smallvec![class]))
                    .or_else(|| java_header_members(db, view, enclosing, head))
            })
            .flatten();
        of_header
            .or_else(|| {
                let (func, at) = declaring_body_scope(db, owner)?;
                java_body_name(db, func, at, enclosing, head)
            })
            .or_else(|| java_classes_name(db, view, enclosing, head))
    })
}

/// The local class `head` names that the block declaring the local class
/// `owner` declares too.
fn local_class_beside<'db>(db: &'db dyn Db, owner: TypeId<'db>, head: &str) -> Option<TypeId<'db>> {
    let (func, at) = declaring_body_scope(db, owner)?;
    let found = local_class_named(db, func, at, head)?;
    let block = |class| {
        let (_, index) = declaring_body(db, class)?;
        let sites = vlie_hir_queries::body_sites(db, func);
        Some(
            sites
                .local_class_scope_in_body(index as usize)?
                .block_in_body(),
        )
    };
    (block(found)? == block(owner)?).then_some(found)
}

/// The member types `head` names in the header of a class directly inside the
/// innermost of `enclosing`. javac's `TypeEnter.baseEnv` has those of the
/// class around a header in scope before the type variables of that class and
/// of a method around the header, unlike a body.
fn java_header_members<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    enclosing: &[TypeId<'db>],
    head: &str,
) -> Option<JavaName<'db>> {
    java_member_types(db, view, *enclosing.first()?, head)
}

/// The class `ty` names at an expression in `func`'s body, a Java one. A type
/// name in an expression sees the local declarations at its position, the
/// class's own members, then the scopes around its class, before file imports.
pub fn class_in_expression<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    at: Option<rowan::TextSize>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let imports = TypeImports::Map(fim);
    let enclosing = match vlie_hir_queries::inner_class_type_id(db, func) {
        Some(owner) => {
            let mut scopes = vec![owner];
            scopes.extend(body_scopes(db, func, owner));
            scopes
        }
        None => crate::enclosing_type_ids(db, func),
    };
    java_class_named(db, imports, ty, &[], |head| {
        java_body_name(db, func, at, &enclosing, head)
            .or_else(|| java_classes_name(db, imports.view(db), &enclosing, head))
    })
}

/// What the Java name `head` denotes in `scope`.
pub(crate) fn java_scope_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    scope: &JavaScope<'db>,
    head: &str,
) -> Option<JavaName<'db>> {
    if let Some(index) = scope.param(head) {
        return Some(JavaName::TypeVar(TypeVar {
            index,
            declared_in: scope.clone(),
        }));
    }
    let of_header = scope
        .header
        .and_then(|_| java_header_members(db, view, &scope.enclosing, head));
    of_header.or_else(|| java_classes_name(db, view, &scope.enclosing, head))
}

/// What the Java name `head` denotes at `at` among the local classes of
/// `func`'s body and the type parameters of the method or constructor it
/// belongs to, which the `enclosing` classes surround.
fn java_body_name<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    at: Option<rowan::TextSize>,
    enclosing: &[TypeId<'db>],
    head: &str,
) -> Option<JavaName<'db>> {
    if let Some(local) = local_class_named(db, func, at, head) {
        return Some(JavaName::Members(smallvec::smallvec![local]));
    }
    let params = declared_type_params(db, func);
    let index = params.iter().position(|(name, _)| name.as_str() == head)?;
    Some(JavaName::TypeVar(TypeVar {
        index,
        declared_in: JavaScope {
            header: None,
            params,
            enclosing: enclosing.to_vec(),
        },
    }))
}

/// What the Java name `head` denotes within the `enclosing` classes, innermost
/// first, and the bodies that declare those of them that are local or
/// anonymous.
fn java_classes_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    enclosing: &[TypeId<'db>],
    head: &str,
) -> Option<JavaName<'db>> {
    (0..enclosing.len()).find_map(|depth| {
        let (class, around) = enclosing[depth..].split_first()?;
        java_class_scope_name(db, view, *class, around, head).or_else(|| {
            let (func, at) = declaring_body_scope(db, *class)?;
            java_body_name(db, func, at, around, head)
        })
    })
}

/// What a scope of a Kotlin body makes of a type name that starts with a name
/// it has: the class the whole name selects, or a type parameter, which hides
/// the name from the scopes further out.
enum ScopeName<'db> {
    Class(TypeId<'db>),
    Shadowed,
    Missing,
}

/// The class the Kotlin type `ty` names in the clause of the local or
/// anonymous class `owner`. The bodies and the classes they declare are
/// searched here, outward from `owner`, and the classes of the file around
/// them with the file itself by [`kotlin_class_named_with_args`]. As there, a
/// scope whose class lacks the rest of a qualified name leaves the name to the
/// next one.
fn kotlin_class_in_body<'db>(
    db: &'db dyn Db,
    scope: &HeaderScope,
    owner: TypeId<'db>,
    written: TypeScope<'_, 'db>,
    ty: &TypeRef,
    depth: usize,
) -> Option<TypeId<'db>> {
    if depth > MAX_ALIAS_EXPANSION_DEPTH || written.shadows_head(ty) {
        return None;
    }
    let imports = TypeImports::Header(scope);
    let resolve_arg = |arg: &TypeRef, next_depth: usize| {
        kotlin_class_in_body(db, scope, owner, written, arg, next_depth)
    };
    let body_classes = written
        .enclosing
        .iter()
        .take_while(|&&class| vlie_hir_queries::is_local_or_anonymous(db, class))
        .count();
    let (body_classes, source_classes) = written.enclosing.split_at(body_classes);
    if let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = ty.unannotated()
    {
        let (head, rest) = match qualifier.split_first() {
            Some((head, rest)) => (head.as_str(), Some(rest)),
            None => (name.as_str(), None),
        };
        let parameters = written.type_parameters.at_head(ty);
        let select = |start| match rest {
            None => Some(start),
            Some(rest) => rest.iter().chain([name]).try_fold(start, |owner, segment| {
                declared_member(db, scope.view(db), owner, segment.as_str())
            }),
        };
        let alias = |loc| {
            // An alias qualifies nothing.
            if rest.is_some() {
                return ScopeName::Missing;
            }
            resolved_alias_loc_class(db, imports, loc, type_args, depth + 1, &resolve_arg)
                .map_or(ScopeName::Shadowed, ScopeName::Class)
        };
        let in_class = |class| {
            let written = TypeScope {
                type_parameters: parameters,
                ..written
            };
            kotlin_class_scope_name(db, imports, written, class, head, &select, alias)
        };
        let in_body = |class| {
            let Some((func, at)) = declaring_body_scope(db, class) else {
                return ScopeName::Missing;
            };
            if let Some(class) = local_class_named(db, func, at, head).and_then(select) {
                return ScopeName::Class(class);
            }
            let is_parameter = parameters.includes()
                && declared_type_params(db, func)
                    .iter()
                    .any(|(name, _)| name.as_str() == head);
            if is_parameter {
                ScopeName::Shadowed
            } else {
                ScopeName::Missing
            }
        };
        let layers = std::iter::once_with(|| in_body(owner)).chain(
            body_classes
                .iter()
                .flat_map(|&class| [in_class(class), in_body(class)]),
        );
        for found in layers {
            match found {
                ScopeName::Class(class) => return Some(class),
                ScopeName::Shadowed => return None,
                ScopeName::Missing => {}
            }
        }
    }
    let around = TypeScope {
        enclosing: source_classes,
        ..written
    };
    kotlin_class_named_with_args(db, imports, around, ty, depth, &resolve_arg)
}

/// What the Kotlin name `head` is among the type parameters and nested
/// classes of the local or anonymous `class` and the classifiers it inherits
/// from its superclasses. `select` gives the class that the rest of the name
/// selects from one of them, and `alias` tells what an inherited typealias is.
/// Such a class has no companion object and no typealias of its own.
fn kotlin_class_scope_name<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    written: TypeScope<'_, 'db>,
    class: TypeId<'db>,
    head: &str,
    select: &dyn Fn(TypeId<'db>) -> Option<TypeId<'db>>,
    alias: impl FnOnce(vlie_declaration_index::TypeAliasLoc<'db>) -> ScopeName<'db>,
) -> ScopeName<'db> {
    let view = imports.view(db);
    if written.type_parameters.includes()
        && vlie_hir_queries::class_type_params(db, view, class)
            .iter()
            .any(|tp| tp.name.as_str() == head)
    {
        return ScopeName::Shadowed;
    }
    if let Some(found) = declared_member(db, view, class, head).and_then(select) {
        return ScopeName::Class(found);
    }
    // The superclasses that bodies declare come first, and the lookup the
    // other classes share takes it from the last of them.
    let mut visited = FxHashSet::from_iter([class]);
    let mut last = class;
    while let Some(superclass) = direct_supertypes_in(db, view, last).superclass
        && vlie_hir_queries::is_local_or_anonymous(db, superclass)
        && visited.insert(superclass)
    {
        if let Some(member) = declared_member(db, view, superclass, head)
            && vlie_hir_queries::local_class_item(db, member)
                .is_some_and(|item| item.visibility != Visibility::Private)
            && let Some(found) = select(member)
        {
            return ScopeName::Class(found);
        }
        last = superclass;
    }
    let scope = ClassifierScope {
        file: imports.file(),
        enclosing: written.enclosing,
        type_params: &[],
        header: None,
        type_parameters: written.type_parameters,
    };
    loop {
        let member = match vlie_declarations_kotlin::lookup_kotlin_inherited_classifier(
            db, scope, last, head,
        ) {
            Some(ClassifierLookup::Class { type_id, .. }) => type_id,
            Some(ClassifierLookup::Alias(loc)) => return alias(loc),
            _ => return ScopeName::Missing,
        };
        if let Some(found) = select(member) {
            return ScopeName::Class(found);
        }
        // The superclass that declares it, above which the next one can be.
        match vlie_declaration_index::enclosing_class_type_id_in(db, view, member) {
            Some(declaring) if visited.insert(declaring) => last = declaring,
            _ => return ScopeName::Missing,
        }
    }
}
