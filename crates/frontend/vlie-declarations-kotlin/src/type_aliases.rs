// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin typealiases of a package and of a class, those the workspace's
//! source declares and those a library's metadata records. An alias is no
//! class, so no type index holds one.

mod enclosing;
mod expand;
mod expanded;
mod identity;
mod library;
mod lookup;
mod subst;
mod type_ref;
pub(crate) use type_ref::count_type_ref_nodes;
mod visibility;

pub use expanded::{
    AliasError, ExpandedAlias, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg,
    MAX_ALIAS_EXPANSION_DEPTH, MAX_ALIAS_EXPANSION_NODES, MAX_TYPE_REF_NODES,
};
pub use identity::{source_alias_at, source_alias_item, type_alias_name};
pub use lookup::{
    ClassifierLookup, ClassifierScope, companion_classifier_scope, lookup_kotlin_classifier,
    lookup_kotlin_inherited_classifier, resolve_kotlin_classifier,
    resolve_kotlin_classifier_with_imports, star_imported_classifier,
    value_of_ambiguous_classifier,
};
use visibility::Accepts;

use std::sync::Arc;

use crate::type_aliases::type_ref::TypeRefMapExt;

use smol_str::SmolStr;
use vlie_salsa::{Db, FileId, TypeId};

use vlie_declaration_index::decl_queries::{
    ClassViewKey, classpath_facades, enclosing_class_type_id, type_decl_in,
};
use vlie_declaration_index::declaration_resolver::TypeScope;
use vlie_declaration_index::source_callables::{SourceTypeAlias, source_package_aliases};
use vlie_declaration_types::kotlin_metadata_type_ref;
use vlie_item_tree::item_tree::{Item, MemberItem, Name, TypeAliasItem, TypeRef, Visibility};
use vlie_item_tree::queries::item_tree;

pub use vlie_declaration_index::TypeAliasLoc;

/// What a typealias declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeAliasDecl {
    /// The names of its type parameters.
    pub type_params: Box<[Name]>,
    /// The type it stands for: a source alias's as written, resolved
    /// through its file's imports, and a library alias's with every name
    /// qualified and every nested alias expanded.
    pub aliased: TypeRef,
    /// The visibility of this alias.
    pub visibility: Visibility,
}

impl TypeAliasDecl {
    fn of_source(alias: &TypeAliasItem) -> Self {
        Self {
            type_params: alias.type_params.iter().map(|p| p.name.clone()).collect(),
            aliased: alias.aliased_type.clone(),
            visibility: alias.visibility,
        }
    }
}

/// The typealiases of the Kotlin file facades `package` holds on the
/// classpath, sorted by name.
#[salsa::tracked(returns(ref))]
fn classpath_type_aliases<'db>(
    db: &'db dyn Db,
    package: vlie_salsa::Name<'db>,
    view: ClassViewKey<'db>,
) -> Box<[(Box<str>, TypeId<'db>, u32)]> {
    let mut aliases = Vec::new();
    for facade in classpath_facades(db, package, view) {
        for (index, alias) in type_decl_in(db, view, facade)
            .kotlin_type_aliases()
            .iter()
            .enumerate()
        {
            aliases.push((Box::<str>::from(alias.name.as_str()), facade, index as u32));
        }
    }
    aliases.sort_by(|a, b| a.0.cmp(&b.0));
    aliases.into_boxed_slice()
}

/// Converts Kotlin metadata visibility to the ItemTree [`Visibility`] enum.
pub fn kotlin_visibility(
    vis: vlie_binary_declarations::kotlin_model::KotlinVisibility,
) -> Visibility {
    use vlie_binary_declarations::kotlin_model::KotlinVisibility as KV;
    match vis {
        KV::Public => Visibility::Public,
        KV::Internal => Visibility::Internal,
        KV::Protected => Visibility::Protected,
        KV::Private | KV::PrivateToThis | KV::Local => Visibility::Private,
    }
}

/// The top-level typealias `name` of `package` as the file `from` sees it: an
/// accessible one (`Accepts::ACCESSIBLE`), or else an `internal` one that
/// source of a dependency declares, so an import of it binds and its use
/// reports the access.
pub fn package_type_alias<'db>(
    db: &'db dyn Db,
    from: FileId,
    package: &str,
    name: &str,
) -> Option<TypeAliasLoc<'db>> {
    let view = ClassViewKey::of_file(db, from);
    package_alias(db, view, from, package, name, Accepts::ACCESSIBLE).or_else(|| {
        source_package_aliases(db, package, name)
            .find(|alias| {
                alias.visibility == Visibility::Internal
                    && vlie_declaration_index::compilation_sees(db, from, alias.file)
            })
            .map(|alias| alias.loc())
    })
}

/// The top-level typealias `name` of `package` that an import in the file
/// `from` binds: one the file can use, or else one it can't. kotlinc asks an
/// import for the access of the class the typealias stands for and not for
/// the typealias's own, which each use reports.
pub fn imported_type_alias<'db>(
    db: &'db dyn Db,
    from: FileId,
    package: &str,
    name: &str,
) -> Option<TypeAliasLoc<'db>> {
    let view = ClassViewKey::of_file(db, from);
    package_alias(db, view, from, package, name, Accepts::ANY)
}

/// The top-level typealias `name` of `package` that `accepts` takes: the file's
/// own, then one its compilation sees in source, then one of the classpath. A
/// private one is accessible in its own file alone, and an `internal` one of a
/// library needs friend access.
fn package_alias<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    package: &str,
    name: &str,
    accepts: Accepts,
) -> Option<TypeAliasLoc<'db>> {
    let source = |accessible: &dyn Fn(&SourceTypeAlias<'db>) -> bool| {
        source_package_aliases(db, package, name)
            .find(|alias| {
                vlie_declaration_index::compilation_sees(db, from, alias.file) && accessible(alias)
            })
            .map(|alias| alias.loc())
    };
    let found = source(&|alias| alias.file == from)
        .or_else(|| source(&|alias| vlie_salsa::same_declaring_file(db, from, alias.file)))
        .or_else(|| {
            source(&|alias| match alias.visibility {
                Visibility::Private => false,
                Visibility::Internal => vlie_salsa::can_read_internal(db, from, alias.file),
                _ => true,
            })
        })
        .or_else(|| accepts.takes_inaccessible().then(|| source(&|_| true))?);
    if found.is_some() {
        return found;
    }
    // Avoid interning package names that no classpath archive can declare.
    let classpath = db.classpath()?;
    if !vlie_library_index::classpath_class_index(db, classpath).may_have_kotlin_facades(package) {
        return None;
    }
    let aliases =
        classpath_type_aliases(db, vlie_salsa::Name::new(db, SmolStr::new(package)), view);
    let start = aliases.partition_point(|(alias, ..)| &**alias < name);
    let named = aliases[start..]
        .iter()
        .take_while(|(alias, ..)| &**alias == name)
        .map(|&(_, facade, index)| (facade, TypeAliasLoc::Library { facade, index }));
    named
        .clone()
        .find(|&(facade, alias)| visibility::library_alias_visible(db, view, facade, alias))
        .or_else(|| accepts.takes_inaccessible().then(|| named.clone().next())?)
        .map(|(_, alias)| alias)
}

/// The item of the source typealias at `item_index` of `file`.
pub(crate) fn source_type_alias(
    db: &dyn Db,
    file: FileId,
    item_index: u32,
) -> Option<&TypeAliasItem> {
    match item_tree(db, db.lookup_file(file)?)
        .items
        .get(item_index as usize)?
    {
        Item::TypeAlias(alias) => Some(alias),
        _ => None,
    }
}

/// What the typealias `loc` declares, a library's read as the file `from`
/// reads it.
pub fn type_alias_decl<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> Option<TypeAliasDecl> {
    match loc {
        TypeAliasLoc::Source { file, item_index } => {
            source_type_alias(db, file, item_index).map(TypeAliasDecl::of_source)
        }
        TypeAliasLoc::Member { owner, index } => {
            match source_class_members(db, owner)?.get(index as usize)? {
                MemberItem::TypeAlias(alias) => Some(TypeAliasDecl::of_source(alias)),
                _ => None,
            }
        }
        TypeAliasLoc::Library { facade, index } => {
            let decl = type_decl_in(db, ClassViewKey::of_file(db, from), facade);
            let alias = decl.kotlin_type_aliases().get(index as usize)?;
            Some(TypeAliasDecl {
                type_params: alias
                    .type_parameters
                    .iter()
                    .map(|p| Name::new(p.name.clone()))
                    .collect(),
                aliased: alias
                    .expanded_type
                    .as_ref()
                    .or(alias.underlying_type.as_ref())
                    .map_or(TypeRef::Error, kotlin_metadata_type_ref),
                visibility: kotlin_visibility(alias.visibility),
            })
        }
    }
}

/// The members of the source class `owner`.
fn source_class_members<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Option<&'db [MemberItem]> {
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let tree = vlie_declaration_index::source_declarations(db, db.lookup_file(file)?);
    let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)?;
    Some(&vlie_declaration_types::item_nav::navigate_class_item(tree, &loc)?.members)
}

/// Names of the typealiases a class declares in the given view.
pub fn declared_type_alias_names<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> Vec<SmolStr> {
    if owner.origin(db) == vlie_salsa::DeclOrigin::Bytecode {
        return type_decl_in(db, view, owner)
            .kotlin_type_aliases()
            .iter()
            .map(|alias| alias.name.as_str().into())
            .collect();
    }
    source_class_members(db, owner)
        .into_iter()
        .flatten()
        .filter_map(|member| match member {
            MemberItem::TypeAlias(alias) => Some(alias.name.as_str().into()),
            _ => None,
        })
        .collect()
}

/// The typealias `name` that the class `owner` itself declares, as the
/// compilation `view` reads a library class.
pub fn declared_type_alias<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<TypeAliasLoc<'db>> {
    if owner.origin(db) == vlie_salsa::DeclOrigin::Bytecode {
        let index = type_decl_in(db, view, owner)
            .kotlin_type_aliases()
            .iter()
            .position(|alias| alias.name.as_str() == name)?;
        return Some(TypeAliasLoc::Library {
            facade: owner,
            index: index as u32,
        });
    }
    let index = source_class_members(db, owner)?.iter().position(
        |member| matches!(member, MemberItem::TypeAlias(alias) if alias.name.as_str() == name),
    )?;
    Some(TypeAliasLoc::Member {
        owner,
        index: index as u32,
    })
}

/// The typealias `ty` names in the Kotlin file `file`, outside any class of
/// it: a simple name through the file's scopes, or a qualified name, after a
/// package or after the class that declares the alias.
pub fn type_alias_named<'db>(
    db: &'db dyn Db,
    file: FileId,
    ty: &TypeRef,
) -> Option<TypeAliasLoc<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    let scope = ClassifierScope {
        file,
        enclosing: &[],
        type_params: &[],
        header: None,
        type_parameters: vlie_declaration_index::TypeParameterScope::for_file(db, file),
    };
    resolve_kotlin_classifier(db, scope, qualifier, name).as_alias()
}

/// The typealias `ty` names in the Kotlin file `file` through one of the
/// `enclosing` classes, innermost first: one a class's own code sees by its
/// simple name, or a class's in scope there, as `Nested.Alias` names it.
pub fn enclosing_type_alias_named<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    ty: &TypeRef,
) -> Option<TypeAliasLoc<'db>> {
    enclosing_type_alias_named_in_header(db, file, enclosing, ty, None)
}

/// [`enclosing_type_alias_named`] for a type written in the header of the
/// class `header`.
pub fn enclosing_type_alias_named_in_header<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    ty: &TypeRef,
    header: Option<TypeId<'db>>,
) -> Option<TypeAliasLoc<'db>> {
    let scope = header.map_or_else(
        || TypeScope::in_classes(db, file, enclosing),
        |owner| TypeScope::for_header(db, file, owner, enclosing, &[]),
    );
    enclosing_type_alias_in_scope(db, scope, ty)
}

/// A simple alias in the class scopes being visited, with visibility checked
/// at the lexical use and file scopes excluded.
pub fn enclosing_type_alias_at<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    access: &[TypeId<'db>],
    name: &Name,
    available_only: bool,
    enforce_visibility: bool,
) -> Option<TypeAliasLoc<'db>> {
    if !db.lookup_file(scope.file)?.language(db).is_kotlin() {
        return None;
    }
    lookup::lookup_enclosing_at(
        db,
        classifier_scope(scope),
        access,
        name,
        available_only,
        enforce_visibility,
    )
    .as_alias()
}

/// The enclosing alias named at a declaration scope with explicit type
/// parameter capture rules.
pub fn enclosing_type_alias_in_scope<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeAliasLoc<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    if scope.enclosing.is_empty()
        || !db.lookup_file(scope.file)?.language(db).is_kotlin()
        || scope.shadows_head(ty)
    {
        return None;
    }
    let file = scope.file;
    let scope = classifier_scope(scope);
    if qualifier.is_empty() {
        return lookup::lookup_enclosing_simple(db, scope, name).as_alias();
    }
    let alias = resolve_kotlin_classifier(db, scope, qualifier, name).as_alias()?;
    // A package-qualified top-level alias (`pkg.Alias`) belongs to file scope
    // rather than an enclosing class; only class-declared member aliases
    // (`Outer.Alias`) resolve through `enclosing_type_alias_named`.
    let view = ClassViewKey::of_file(db, file);
    match alias {
        TypeAliasLoc::Member { .. } => Some(alias),
        TypeAliasLoc::Library { facade, .. }
            if !type_decl_in(db, view, facade).is_kotlin_file_facade(db) =>
        {
            Some(alias)
        }
        TypeAliasLoc::Source { .. } | TypeAliasLoc::Library { .. } => None,
    }
}

/// The alias named in a Kotlin type reference, through class and file scopes.
pub fn type_alias_in_scope<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    ty: &TypeRef,
) -> Option<TypeAliasLoc<'db>> {
    type_alias_in_declaration_scope(db, TypeScope::in_classes(db, file, enclosing), ty)
}

/// The alias named in a written type's lexical declaration scope.
pub fn type_alias_in_declaration_scope<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeAliasLoc<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    if scope.shadows_head(ty) {
        return None;
    }
    resolve_kotlin_classifier(db, classifier_scope(scope), qualifier, name).as_alias()
}

/// The visibility that hides the typealias `ty` names in `scope` from there,
/// `None` where the scope has access to it or `ty` names no typealias. The name
/// binds all the same ([`type_alias_in_declaration_scope`]), and its use is
/// what reports the access.
pub fn hidden_type_alias_visibility<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<Visibility> {
    let alias = type_alias_in_declaration_scope(db, scope, ty)?;
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    let accessible = lookup_kotlin_classifier(db, classifier_scope(scope), qualifier, name);
    if accessible.as_alias() == Some(alias) {
        return None;
    }
    // The header of a class is outside the scope of its members, but a
    // qualified name there reaches the private ones.
    if let TypeAliasLoc::Member { owner, .. } = alias
        && scope.header == Some(owner)
    {
        return None;
    }
    let visibility = type_alias_decl(db, scope.file, alias)?.visibility;
    (visibility != Visibility::Public).then_some(visibility)
}

fn classifier_scope<'a, 'db>(scope: TypeScope<'a, 'db>) -> ClassifierScope<'a, 'db> {
    ClassifierScope {
        file: scope.file,
        enclosing: scope.enclosing,
        type_params: &[],
        header: scope.header,
        type_parameters: scope.type_parameters,
    }
}

/// Whether `ty` is the name of a type parameter of a class around it. A type
/// parameter qualifies nothing, so a qualified name is never one.
pub(crate) fn type_parameter_shadows_type<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> bool {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return false;
    };
    qualifier.is_empty()
        && matches!(
            lookup::lookup_enclosing_simple(db, classifier_scope(scope), name),
            ClassifierLookup::EnclosingTypeParam { .. }
        )
}

/// What a written Kotlin type's name denotes in its lexical declaration scope,
/// a declaration the scope has no access to included. `None` when `ty` is not
/// a named type.
pub fn classifier_in_declaration_scope<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<ClassifierLookup<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    if scope.shadows_head(ty) {
        return None;
    }
    Some(resolve_kotlin_classifier(
        db,
        classifier_scope(scope),
        qualifier,
        name,
    ))
}

/// `class` and the classes around it, innermost first.
pub fn class_and_enclosing<'db>(db: &'db dyn Db, class: TypeId<'db>) -> Vec<TypeId<'db>> {
    std::iter::successors(Some(class), |&class| enclosing_class_type_id(db, class)).collect()
}

/// The type `ty` stands for when it names a typealias in the Kotlin file
/// `file`, outside any class of it: the alias's own type with the alias's
/// type parameters replaced by `ty`'s arguments, every alias in it expanded
/// and every class in it named by its qualified name, so any file can
/// resolve it. `None` when `ty` names no alias.
pub fn expand_type_alias(db: &dyn Db, file: FileId, ty: &TypeRef) -> Option<TypeRef> {
    let loc = type_alias_named(db, file, ty)?;
    expand(db, file, loc, ty)
}

/// [`expand_type_alias`] for a type that names a typealias through one of
/// the `enclosing` classes, innermost first
/// ([`enclosing_type_alias_named`]).
pub fn expand_enclosing_type_alias<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    ty: &TypeRef,
) -> Option<TypeRef> {
    expand_enclosing_type_alias_in_scope(db, TypeScope::in_classes(db, file, enclosing), ty)
}

/// Expand a typealias named through the enclosing classes of a declaration scope.
pub(crate) fn expand_enclosing_type_alias_in_scope<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeRef> {
    let loc = enclosing_type_alias_in_scope(db, scope, ty)?;
    expand(db, scope.file, loc, ty)
}

/// Expand `ty` using the already-resolved typealias declaration `loc` in
/// `file`, replacing the alias's type parameters with `ty`'s type arguments
/// and propagating nullability.
pub fn expand_type_alias_loc<'db>(
    db: &'db dyn Db,
    file: FileId,
    loc: TypeAliasLoc<'db>,
    ty: &TypeRef,
) -> Option<TypeRef> {
    expand(db, file, loc, ty)
}

fn expand<'db>(
    db: &'db dyn Db,
    file: FileId,
    loc: TypeAliasLoc<'db>,
    ty: &TypeRef,
) -> Option<TypeRef> {
    let TypeRef::Named {
        type_args,
        nullable,
        ..
    } = ty.unannotated()
    else {
        return None;
    };
    let (type_params, mut aliased) = aliased_with_params(db, file, loc)?;
    // A generic alias used as a bare type in a Kotlin test or cast
    // has its class arguments inferred from the operand. Preserve the
    // bare class so inference can complete them (Kotlin spec: bare types).
    if type_args.is_empty()
        && !type_params.is_empty()
        && let TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            ..
        } = aliased.unannotated_mut()
        && !(qualifier.is_empty() && type_params.contains(name))
    {
        *type_args = Box::default();
        *qualifier_args = Box::default();
        return Some(aliased.or_nullable(*nullable));
    }
    let arg_sizes: Vec<Option<usize>> = type_args
        .iter()
        .map(|arg| type_ref::count_type_ref_nodes(arg, MAX_TYPE_REF_NODES))
        .collect();
    let expanded = aliased.map_named(&mut |named, remaining| match named {
        TypeRef::Named {
            qualifier,
            name,
            nullable,
            ..
        } if qualifier.is_empty() => {
            let Some(index) = type_params.iter().position(|p| p == name) else {
                return type_ref::MapAction::Keep;
            };
            let Some(arg) = type_args.get(index) else {
                return type_ref::MapAction::Replace(TypeRef::Error);
            };
            let Some(arg_nodes) = arg_sizes.get(index).copied().flatten() else {
                return type_ref::MapAction::LimitExceeded;
            };
            let extra = arg_nodes.saturating_sub(1);
            let Some(next) = remaining.checked_sub(extra) else {
                return type_ref::MapAction::LimitExceeded;
            };
            *remaining = next;
            type_ref::MapAction::Replace(arg.clone().or_nullable(*nullable))
        }
        _ => type_ref::MapAction::Keep,
    });
    Some(expanded.or_nullable(*nullable))
}

/// The resolved declaration of the typealias `loc` (its type parameters and
/// expanded right-hand side retaining resolved class and enclosing identities),
/// read in `from`'s view for library aliases and in the declaring scope for
/// source and member aliases.
pub fn expanded_alias_decl<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> Option<ExpandedAlias<'db>> {
    match loc {
        TypeAliasLoc::Source { file, item_index } => {
            let item = source_type_alias(db, file, item_index)?;
            let type_params: Arc<[Name]> =
                item.type_params.iter().map(|p| p.name.clone()).collect();
            let body =
                Arc::clone(&expand::source_alias_expansion(db, db.lookup_file(file)?, loc).body);
            Some(ExpandedAlias { type_params, body })
        }
        TypeAliasLoc::Member { owner, index } => {
            let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
                return None;
            };
            let MemberItem::TypeAlias(item) =
                source_class_members(db, owner)?.get(index as usize)?
            else {
                return None;
            };
            let type_params: Arc<[Name]> =
                item.type_params.iter().map(|p| p.name.clone()).collect();
            let body =
                Arc::clone(&expand::source_alias_expansion(db, db.lookup_file(file)?, loc).body);
            Some(ExpandedAlias { type_params, body })
        }
        TypeAliasLoc::Library { facade, index } => {
            let view = ClassViewKey::of_file(db, from);
            library::lower_library_alias(db, view, from, facade, index)
        }
    }
}

/// Whether expanding the source typealias `loc` leads back to `loc`: directly,
/// through another alias, or through the supertypes of a class. False for an
/// alias that only names one on a cycle, and for a library's alias.
pub fn alias_on_cycle<'db>(db: &'db dyn Db, loc: TypeAliasLoc<'db>) -> bool {
    source_alias_item(db, loc)
        .and_then(|(file, _)| db.lookup_file(file))
        .is_some_and(|declaring| expand::source_alias_expansion(db, declaring, loc).on_cycle)
}

/// The type the typealias `loc` stands for, projected to a [`TypeRef`] with its
/// own type parameters left as names, every alias in it expanded, and every
/// class in it qualified (preserving enclosing type arguments in
/// `qualifier_args`).
pub fn aliased_type<'db>(db: &'db dyn Db, from: FileId, loc: TypeAliasLoc<'db>) -> Option<TypeRef> {
    aliased_with_params(db, from, loc).map(|(_, aliased)| aliased)
}

/// The expanded RHS projected to [`TypeRef`] and the parameters still named in
/// it.
pub fn aliased_with_params<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> Option<(Box<[Name]>, TypeRef)> {
    let expanded = expanded_alias_decl(db, from, loc)?;
    let params: Box<[Name]> = expanded.type_params.iter().cloned().collect();
    Some((params, expanded.body.to_type_ref(db)))
}

/// API availability of the Kotlin typealias `loc` by its own annotations.
fn declared_alias_api_availability<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> vlie_declaration_index::KotlinApiAvailability {
    use vlie_declaration_index::decl_provider::kotlin_api::{
        binary_classifier_api_availability, source_classifier_api_availability,
    };
    match loc {
        TypeAliasLoc::Source { file, item_index } => source_type_alias(db, file, item_index)
            .map_or(
                vlie_declaration_index::KotlinApiAvailability::ALWAYS,
                |alias| source_classifier_api_availability(db, file, &alias.annotations),
            ),
        TypeAliasLoc::Member { owner, index } => {
            let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
                return vlie_declaration_index::KotlinApiAvailability::ALWAYS;
            };
            let Some(sf) = db.lookup_file(file) else {
                return vlie_declaration_index::KotlinApiAvailability::ALWAYS;
            };
            let tree = vlie_declaration_index::source_declarations(db, sf);
            let Some(class_loc) =
                vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)
            else {
                return vlie_declaration_index::KotlinApiAvailability::ALWAYS;
            };
            let Some(class) = vlie_declaration_index::navigate_class_item(tree, &class_loc) else {
                return vlie_declaration_index::KotlinApiAvailability::ALWAYS;
            };
            match class.members.get(index as usize) {
                Some(MemberItem::TypeAlias(alias)) => {
                    source_classifier_api_availability(db, file, &alias.annotations)
                }
                _ => vlie_declaration_index::KotlinApiAvailability::ALWAYS,
            }
        }
        TypeAliasLoc::Library { facade, index } => {
            let decl = type_decl_in(db, ClassViewKey::of_file(db, from), facade);
            decl.kotlin_type_aliases().get(index as usize).map_or(
                vlie_declaration_index::KotlinApiAvailability::ALWAYS,
                |alias| {
                    binary_classifier_api_availability(&alias.annotations, alias.hidden_api_since)
                },
            )
        }
    }
}

/// Whether the typealias `loc` gives way to another declaration of its name in
/// `from`, by its own annotations.
pub(crate) fn type_alias_gives_way<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> bool {
    use vlie_declaration_index::decl_provider::kotlin_api::{
        binary_hidden_since, gives_way, source_hidden_since,
    };
    let hidden_since = match loc {
        TypeAliasLoc::Source { .. } | TypeAliasLoc::Member { .. } => source_alias_item(db, loc)
            .and_then(|(file, alias)| source_hidden_since(db, file, &alias.annotations)),
        TypeAliasLoc::Library { facade, index } => {
            type_decl_in(db, ClassViewKey::of_file(db, from), facade)
                .kotlin_type_aliases()
                .get(index as usize)
                .and_then(|alias| binary_hidden_since(&alias.annotations))
        }
    };
    gives_way(
        db,
        from,
        declared_alias_api_availability(db, from, loc),
        hidden_since,
    )
}

/// API availability of a Kotlin `typealias` declaration (source or library),
/// combining the alias's own bound with the availability of the expanded
/// target classifier.
pub fn type_alias_api_availability<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> vlie_declaration_index::KotlinApiAvailability {
    let own = declared_alias_api_availability(db, from, loc);
    let expanded = aliased_type(db, from, loc)
        .and_then(|ty| resolve_expanded_class(db, from, &ty))
        .map(|tid| {
            type_decl_in(db, ClassViewKey::of_file(db, from), tid).kotlin_api_availability(db)
        })
        .unwrap_or(vlie_declaration_index::KotlinApiAvailability::ALWAYS);
    own.merge(expanded)
}

fn resolve_expanded_class<'db>(db: &'db dyn Db, from: FileId, ty: &TypeRef) -> Option<TypeId<'db>> {
    if let Some(tid) = vlie_declaration_index::declaration_resolver::class_named(
        db,
        TypeScope::in_classes(db, from, &[]),
        ty,
    ) {
        return Some(tid);
    }
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    let package: String = qualifier
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(".");
    vlie_declaration_index::resolve_type_id_from(db, from, &package, name.as_str())
}

fn dotted(path: &[Name]) -> SmolStr {
    let segments: Vec<&str> = path.iter().map(Name::as_str).collect();
    SmolStr::from(segments.join("."))
}
