// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin typealiases of a package and of a class, those the workspace's
//! source declares and those a library's metadata records. An alias is no
//! class, so no type index holds one.

mod identity;
mod type_ref;

pub use identity::{source_alias_at, source_alias_item, type_alias_name};

use smol_str::SmolStr;
use vlie_salsa::{Db, FileId, TypeId};

use crate::decl_provider::{declared_kotlin_type, member_type_of_any};
use crate::decl_queries::{
    ClassViewKey, FileTypes, classpath_facades, companion_type_id_in, declared_nested_type_id_in,
    enclosing_class_type_id, type_decl_in,
};
use crate::declaration_resolver::{TypeScope, class_named, class_named_in_scope, supertypes_in};
use crate::item_tree::{ImportItem, Item, MemberItem, Name, TypeAliasItem, TypeRef, Visibility};
use crate::queries::item_tree;
use crate::source_callables::source_package_aliases;

/// The declaration of one typealias.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum TypeAliasLoc<'db> {
    /// A source file's top-level item.
    Source {
        /// The declaring file.
        file: FileId,
        /// The alias's index among the file's top-level items.
        item_index: u32,
    },
    /// A member of a source class.
    Member {
        /// The declaring class.
        owner: TypeId<'db>,
        /// The alias's index among the class's members.
        index: u32,
    },
    /// An alias in the metadata of a library's file facade or class.
    Library {
        /// The facade or the class.
        facade: TypeId<'db>,
        /// The alias's index in the metadata.
        index: u32,
    },
}

/// What a typealias declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeAliasDecl {
    /// The names of its type parameters.
    pub type_params: Box<[Name]>,
    /// The type it stands for: a source alias's as written, resolved
    /// through its file's imports, and a library alias's with every name
    /// qualified and every nested alias expanded.
    pub aliased: TypeRef,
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

/// The top-level typealias `name` of `package` as the file `from` sees it:
/// one its compilation sees in source, or one of the classpath. A private
/// alias is found in its own file alone.
pub fn package_type_alias<'db>(
    db: &'db dyn Db,
    from: FileId,
    package: &str,
    name: &str,
) -> Option<TypeAliasLoc<'db>> {
    let source = source_package_aliases(db, package, name).find(|alias| {
        alias.file == from
            || (alias.visibility != Visibility::Private
                && crate::compilation_sees(db, from, alias.file))
    });
    if let Some(alias) = source {
        return Some(alias.loc());
    }
    let aliases = classpath_type_aliases(
        db,
        vlie_salsa::Name::new(db, SmolStr::new(package)),
        ClassViewKey::of_file(db, from),
    );
    let at = aliases.partition_point(|(alias, ..)| &**alias < name);
    let (alias, facade, index) = aliases.get(at)?;
    (&**alias == name).then_some(TypeAliasLoc::Library {
        facade: *facade,
        index: *index,
    })
}

/// The item of the source typealias at `item_index` of `file`.
pub fn source_type_alias(db: &dyn Db, file: FileId, item_index: u32) -> Option<&TypeAliasItem> {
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
                    .map_or(TypeRef::Error, declared_kotlin_type),
                visibility: Visibility::Public,
            })
        }
    }
}

/// The typealias the simple name `name` denotes in the Kotlin file `file`,
/// outside any class of it. `None` when it denotes a class, which a name in
/// the same scope or a nearer one gives: the file's named imports, then its
/// package, the default named imports, its star imports and the default ones.
#[salsa::tracked(returns(copy))]
fn type_alias_in_file<'db>(
    db: &'db dyn Db,
    file: vlie_salsa::SourceFile,
    name: vlie_salsa::Name<'db>,
) -> Option<TypeAliasLoc<'db>> {
    let from = file.file_id(db);
    let tree = item_tree(db, file);
    let name = name.text(db);
    let name = name.as_str();
    let view = ClassViewKey::of_file(db, from);
    for import in tree.imports.iter() {
        if let ImportItem::Named { path, alias } = import
            && let Some((declared, package)) = path.split_last()
            && alias.as_ref().unwrap_or(declared).as_str() == name
        {
            let package = dotted(package);
            if crate::resolve_type_id_from(db, from, &package, declared.as_str()).is_some() {
                return None;
            }
            if let Some(alias) = package_type_alias(db, from, &package, declared.as_str()) {
                return Some(alias);
            }
            if let Some(owner) = declared_class_path(db, from, package_path(path)) {
                match declared_classifier(db, view, owner, declared.as_str()) {
                    Some(Classifier::Class) => return None,
                    Some(Classifier::Alias(alias)) => return Some(alias),
                    None => {}
                }
            }
        }
    }
    let own = FileTypes::package(tree);
    if crate::resolve_type_id_from(db, from, &own, name).is_some() {
        return None;
    }
    if let Some(alias) = package_type_alias(db, from, &own, name) {
        return Some(alias);
    }
    // A default named import names a builtin class, never an alias.
    if let Some(package) = vlie_common::kotlin_default_named_import(name)
        && (crate::resolve_type_id_from(db, from, package, name).is_some()
            || crate::kotlin_builtin_type_id(db, name).is_some())
    {
        return None;
    }
    let starred = tree.imports.iter().filter_map(|import| match import {
        ImportItem::Star { path } => Some((dotted(path), &path[..])),
        _ => None,
    });
    let default = vlie_salsa::target_platform_of(db, from)
        .kotlin_imports()
        .iter()
        .map(|package| (SmolStr::new_static(package), &[][..]));
    for (package, path) in starred.chain(default) {
        if crate::resolve_type_id_from(db, from, &package, name).is_some() {
            return None;
        }
        if let Some(alias) = package_type_alias(db, from, &package, name) {
            return Some(alias);
        }
        // `import p.Outer.*` brings in the classifiers `Outer` declares.
        if let Some(owner) = declared_class_path(db, from, path) {
            match declared_classifier(db, view, owner, name) {
                Some(Classifier::Class) => return None,
                Some(Classifier::Alias(alias)) => return Some(alias),
                None => {}
            }
        }
    }
    None
}

/// All but the last name of an import's `path`.
fn package_path(path: &[Name]) -> &[Name] {
    path.split_last().map_or(&[], |(_, prefix)| prefix)
}

/// The members of the source class `owner`.
fn source_class_members<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Option<&'db [MemberItem]> {
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let tree = crate::extensions::source_declarations(db, db.lookup_file(file)?);
    let loc = crate::locate_class_path(tree, &owner.fqn(db).class_path)?;
    Some(&crate::decl_provider::navigate_class_item(tree, &loc)?.members)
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

/// What a class declares under a type name.
enum Classifier<'db> {
    /// A nested class.
    Class,
    Alias(TypeAliasLoc<'db>),
}

fn declared_classifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<Classifier<'db>> {
    if declared_nested_type_id_in(db, view, owner, name).is_some() {
        return Some(Classifier::Class);
    }
    declared_type_alias(db, view, owner, name).map(Classifier::Alias)
}

/// The class `path` names from its package down, each class after the first
/// declared by the one before it. It reads no supertype, so a file's imports
/// resolve through it without a cycle.
fn declared_class_path<'db>(db: &'db dyn Db, from: FileId, path: &[Name]) -> Option<TypeId<'db>> {
    let view = ClassViewKey::of_file(db, from);
    (0..path.len()).find_map(|split| {
        let top =
            crate::resolve_type_id_from(db, from, &dotted(&path[..split]), path[split].as_str())?;
        path[split + 1..].iter().try_fold(top, |owner, segment| {
            declared_nested_type_id_in(db, view, owner, segment.as_str())
        })
    })
}

/// The companion classifier scope visible from `class`. Kotlin's class
/// body sees its companion's classifiers before inherited classifiers;
/// the companion's own header does not see that scope.
pub fn companion_classifier_scope<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    header: Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    companion_type_id_in(db, view, class).filter(|&companion| Some(companion) != header)
}

/// What the type name `name` names among the classifiers `class` gives its
/// own code: those it declares, those its companion object does and those its
/// superclasses do. An interface passes none on.
fn classifier_in_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    name: &str,
    header: Option<TypeId<'db>>,
) -> Option<Classifier<'db>> {
    if let Some(own) = declared_classifier(db, view, class, name) {
        return Some(own);
    }
    if let Some(companion) = companion_classifier_scope(db, view, class, header)
        && let Some(classifier) = declared_classifier(db, view, companion, name)
    {
        return Some(classifier);
    }
    let mut seen = vec![class];
    let mut at = class;
    while let Some(superclass) = supertypes_in(db, view, at).superclass
        && !seen.contains(&superclass)
    {
        if let Some(inherited) = declared_classifier(db, view, superclass, name) {
            return Some(inherited);
        }
        seen.push(superclass);
        at = superclass;
    }
    None
}

/// The first classifier or type parameter named in an enclosing class.
fn enclosing_classifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    enclosing: &[TypeId<'db>],
    name: &str,
    header: Option<TypeId<'db>>,
) -> Option<Classifier<'db>> {
    for &class in enclosing {
        if let Some(classifier) = classifier_in_class(db, view, class, name, header) {
            return Some(classifier);
        }
        let parameters = type_decl_in(db, view, class).type_params(db);
        if parameters.iter().any(|p| p.name.as_str() == name) {
            return Some(Classifier::Class);
        }
    }
    None
}

/// The typealias named through the enclosing class scopes alone.
fn enclosing_type_alias<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    enclosing: &[TypeId<'db>],
    name: &str,
    header: Option<TypeId<'db>>,
) -> Option<TypeAliasLoc<'db>> {
    match enclosing_classifier(db, view, enclosing, name, header)? {
        Classifier::Alias(alias) => Some(alias),
        Classifier::Class => None,
    }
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
    let source = db.lookup_file(file)?;
    if !source.language(db).is_kotlin() || name.as_str().is_empty() {
        return None;
    }
    if qualifier.is_empty() {
        let name = vlie_salsa::Name::new(db, SmolStr::new(name.as_str()));
        return type_alias_in_file(db, source, name);
    }
    let package = dotted(qualifier);
    if crate::resolve_type_id_from(db, file, &package, name.as_str()).is_some() {
        return None;
    }
    package_type_alias(db, file, &package, name.as_str())
        .or_else(|| qualified_type_alias(db, file, &[], qualifier, name, None))
}

/// The typealias `name` of the class `qualifier` names in the scope of the
/// `enclosing` classes.
fn qualified_type_alias<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    qualifier: &[Name],
    name: &Name,
    header: Option<TypeId<'db>>,
) -> Option<TypeAliasLoc<'db>> {
    let (class, outer) = qualifier.split_last()?;
    let owner = TypeRef::named(outer.to_vec(), class.clone());
    let owner = class_named_in_scope(
        db,
        TypeScope {
            file,
            enclosing,
            header,
        },
        &owner,
    )?;
    declared_type_alias(db, ClassViewKey::of_file(db, file), owner, name.as_str())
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

/// Resolve an enclosing alias with the declaration whose header is being read.
pub fn enclosing_type_alias_named_in_header<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    ty: &TypeRef,
    header: Option<TypeId<'db>>,
) -> Option<TypeAliasLoc<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    if enclosing.is_empty() || !db.lookup_file(file)?.language(db).is_kotlin() {
        return None;
    }
    if qualifier.is_empty() {
        let view = ClassViewKey::of_file(db, file);
        enclosing_type_alias(db, view, enclosing, name.as_str(), header)
    } else {
        qualified_type_alias(db, file, enclosing, qualifier, name, header)
    }
}

/// The alias named in a Kotlin type reference, through class and file scopes.
pub fn type_alias_in_scope<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    ty: &TypeRef,
) -> Option<TypeAliasLoc<'db>> {
    type_alias_in_declaration_scope(
        db,
        TypeScope {
            file,
            enclosing,
            header: None,
        },
        ty,
    )
}

/// The alias named in a written type's lexical declaration scope.
pub fn type_alias_in_declaration_scope<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeAliasLoc<'db>> {
    let TypeScope {
        file,
        enclosing,
        header,
    } = scope;
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    if !db.lookup_file(file)?.language(db).is_kotlin() {
        return None;
    }
    if qualifier.is_empty() {
        match enclosing_classifier(
            db,
            ClassViewKey::of_file(db, file),
            enclosing,
            name.as_str(),
            header,
        ) {
            Some(Classifier::Alias(alias)) => return Some(alias),
            Some(Classifier::Class) => return None,
            None => {}
        }
    } else if let Some(alias) = qualified_type_alias(db, file, enclosing, qualifier, name, header) {
        return Some(alias);
    }
    type_alias_named(db, file, ty)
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
    let loc = enclosing_type_alias_named(db, file, enclosing, ty)?;
    expand(db, file, loc, ty)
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
    let (type_params, aliased) = aliased_with_params(db, file, loc)?;
    let expanded = aliased.map_named(&mut |named| match named {
        TypeRef::Named {
            qualifier,
            name,
            nullable,
            ..
        } if qualifier.is_empty() => {
            let index = type_params.iter().position(|p| p == name)?;
            let arg = type_args.get(index).cloned().unwrap_or(TypeRef::Error);
            Some(arg.or_nullable(*nullable))
        }
        _ => None,
    });
    Some(expanded.or_nullable(*nullable))
}

/// The type the typealias `loc` stands for, its own type parameters left as
/// names, every alias in it expanded and every class in it qualified.
pub fn aliased_type<'db>(db: &'db dyn Db, from: FileId, loc: TypeAliasLoc<'db>) -> Option<TypeRef> {
    aliased_with_params(db, from, loc).map(|(_, aliased)| aliased)
}

/// The expanded RHS and the parameters still named in it.
pub fn aliased_with_params<'db>(
    db: &'db dyn Db,
    from: FileId,
    loc: TypeAliasLoc<'db>,
) -> Option<(Box<[Name]>, TypeRef)> {
    let alias = type_alias_decl(db, from, loc)?;
    let declaring = match loc {
        TypeAliasLoc::Source { file, .. } => file,
        TypeAliasLoc::Member { owner, .. } => match owner.origin(db) {
            vlie_salsa::DeclOrigin::Source(file) => file,
            _ => return None,
        },
        TypeAliasLoc::Library { .. } => return Some((alias.type_params, alias.aliased)),
    };
    let aliased = source_alias_type(db, db.lookup_file(declaring)?, loc).clone();
    Some((alias.type_params, aliased))
}

/// The type the typealias `loc` of the file `declaring` stands for, as
/// [`aliased_type`] writes it.
///
/// Resolving the classes an alias names expands the aliases on the way to
/// them, so one alias can reach itself through any of those lookups. As in
/// kotlinc, an alias on such a cycle stands for no type.
#[salsa::tracked(returns(ref), cycle_result = recursive_alias_type)]
fn source_alias_type<'db>(
    db: &'db dyn Db,
    declaring: vlie_salsa::SourceFile,
    loc: TypeAliasLoc<'db>,
) -> TypeRef {
    let file = declaring.file_id(db);
    let Some(alias) = type_alias_decl(db, file, loc) else {
        return TypeRef::Error;
    };
    let enclosing = match loc {
        TypeAliasLoc::Member { owner, .. } => class_and_enclosing(db, owner),
        TypeAliasLoc::Source { .. } | TypeAliasLoc::Library { .. } => Vec::new(),
    };
    AliasScope {
        db,
        file,
        enclosing: &enclosing,
        params: &alias.type_params,
    }
    .qualified(&alias.aliased)
}

fn recursive_alias_type<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _declaring: vlie_salsa::SourceFile,
    _loc: TypeAliasLoc<'db>,
) -> TypeRef {
    TypeRef::Error
}

/// Where a source typealias's right-hand side resolves its names.
struct AliasScope<'a, 'db> {
    db: &'db dyn Db,
    file: FileId,
    /// The classes around the alias, innermost first.
    enclosing: &'a [TypeId<'db>],
    params: &'a [Name],
}

impl<'db> AliasScope<'_, 'db> {
    /// `ty` with every alias expanded and every class qualified. A type
    /// parameter keeps its name.
    fn qualified(&self, ty: &TypeRef) -> TypeRef {
        ty.map_named(&mut |named| {
            let TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                nullable,
            } = named
            else {
                return None;
            };
            if qualifier.is_empty() && self.params.contains(name) {
                return Some(named.clone());
            }
            let type_args = type_args.iter().map(|a| self.qualified(a));
            let with_args =
                |qualifier: Box<[Name]>, name: Name, type_args, qualifier_args| TypeRef::Named {
                    qualifier,
                    name,
                    type_args,
                    qualifier_args,
                    nullable: *nullable,
                };
            let type_args: Box<[TypeRef]> = type_args.collect();
            let written = with_args(
                qualifier.clone(),
                name.clone(),
                type_args.clone(),
                qualifier_args.clone(),
            );
            let file = self.file;
            let nested = qualifier.is_empty()
                && member_type_of_any(self.db, file, self.enclosing, name.as_str()).is_some();
            let alias =
                enclosing_type_alias_named(self.db, file, self.enclosing, named).or_else(|| {
                    (!nested)
                        .then(|| type_alias_named(self.db, file, named))
                        .flatten()
                });
            if let Some(alias) = alias
                && let Some(expanded) = expand(self.db, file, alias, &written)
            {
                return Some(expanded);
            }
            let class = class_named(self.db, file, self.enclosing, named)?;
            let fqn = class.fqn(self.db);
            let (simple, outer) = fqn.class_path.split_last()?;
            let path: Box<[Name]> = fqn
                .package
                .split('.')
                .filter(|segment| !segment.is_empty())
                .chain(outer.iter().map(SmolStr::as_str))
                .map(Name::new)
                .collect();
            Some(with_args(
                path,
                Name::new(simple.clone()),
                type_args,
                Box::default(),
            ))
        })
    }
}

fn dotted(path: &[Name]) -> SmolStr {
    let segments: Vec<&str> = path.iter().map(Name::as_str).collect();
    SmolStr::from(segments.join("."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_tree::Nullability;
    use std::sync::Arc;
    use vlie_salsa::TestDb;

    /// A database whose classpath is the Kotlin standard library, `None` when
    /// none is installed.
    fn with_stdlib(source: &str) -> Option<(TestDb, FileId)> {
        let Some(path) = vlie_stubs::detect_kotlin_stdlib() else {
            vlie_common::testing::lacks("the Kotlin standard library jar", false);
            return None;
        };
        let mut db = TestDb::new();
        let jars: Arc<[vlie_salsa::JarEntry]> =
            Arc::from([vlie_salsa::JarEntry::new(path, [0; 16])].as_slice());
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        let file = db.add_kotlin(source).1;
        db.seal_workspace();
        Some((db, file))
    }

    /// A library's alias reads from its file facade's metadata: its type
    /// parameters, and the type it stands for with every name qualified.
    #[test]
    fn a_library_alias_reads_from_kotlin_metadata() {
        let Some((db, file)) = with_stdlib("package p\n") else {
            return;
        };
        let loc = package_type_alias(db.db(), file, "kotlin.collections", "ArrayList")
            .expect("`kotlin.collections.ArrayList` is a typealias of the stdlib");
        assert!(matches!(loc, TypeAliasLoc::Library { .. }));
        let decl = type_alias_decl(db.db(), file, loc).expect("the alias has a declaration");
        assert_eq!(&*decl.type_params, [Name::new("E")]);
        let TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } = &decl.aliased
        else {
            panic!("a named type: {:?}", decl.aliased);
        };
        assert_eq!(qualifier.as_ref(), [Name::new("java"), Name::new("util")]);
        assert_eq!(name.as_str(), "ArrayList");
        assert_eq!(type_args.len(), 1);
        assert!(package_type_alias(db.db(), file, "kotlin.collections", "NoSuchAlias").is_none());
    }

    /// A simple name the default imports bring in, and a qualified one,
    /// expand a library alias with the argument substituted and the
    /// nullability kept.
    #[test]
    fn a_library_alias_expands_with_its_arguments() {
        let Some((db, file)) = with_stdlib("package p\n") else {
            return;
        };
        let use_site = |qualifier: &[&str], nullable: Nullability| TypeRef::Named {
            qualifier: qualifier.iter().map(|s| Name::new(*s)).collect(),
            name: Name::new("ArrayList"),
            type_args: Box::new([TypeRef::named(Vec::new(), Name::new("String"))]),
            qualifier_args: Box::default(),
            nullable,
        };
        for qualifier in [&[][..], &["kotlin", "collections"][..]] {
            let expanded =
                expand_type_alias(db.db(), file, &use_site(qualifier, Nullability::Nullable))
                    .expect("a library alias expands");
            let TypeRef::Named {
                qualifier,
                name,
                type_args,
                nullable,
                ..
            } = &expanded
            else {
                panic!("a named type: {expanded:?}");
            };
            assert_eq!(qualifier.as_ref(), [Name::new("java"), Name::new("util")]);
            assert_eq!(name.as_str(), "ArrayList");
            assert!(
                matches!(&type_args[..], [TypeRef::Named { name, .. }] if name.as_str() == "String")
            );
            assert_eq!(*nullable, Nullability::Nullable);
        }
    }
}
