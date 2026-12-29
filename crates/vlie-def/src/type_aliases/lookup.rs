// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared Kotlin classifier lookup used by both typealias identity and
//! typealias right-hand-side expansion.
//!
//! A written classifier name in a [`ClassifierScope`] (declaring or use-site
//! file, enclosing classes innermost first, and lexical type parameters) is
//! resolved in Kotlin's precedence order while keeping the declaration and
//! resolution boundary acyclic: inherited hierarchy edges come through
//! [`crate::DeclarationResolver`].

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, SourceFile, TypeId};

use crate::decl_queries::{
    ClassViewKey, ScopedTypeIndex, companion_type_id_in, declared_nested_type_id_in, type_decl_in,
};
use crate::declaration_resolver::{nested_type_in, supertypes_in};
use crate::item_tree::{ImportItem, Name, Visibility};
use crate::queries::file_header;

use super::{TypeAliasLoc, declared_type_alias, dotted, package_type_alias};

/// Where a Kotlin classifier name is resolved: a file, the classes around the
/// name innermost first, and the lexical type parameters of the declaration
/// itself (such as a typealias's own type parameters).
#[derive(Copy, Clone, Debug)]
pub struct ClassifierScope<'a, 'db> {
    /// The file whose package and imports bind names outside enclosing classes.
    pub file: FileId,
    /// Enclosing classes around the use, innermost first.
    pub enclosing: &'a [TypeId<'db>],
    /// Lexical type parameters in scope (for example, a typealias's own
    /// type parameters).
    pub type_params: &'a [Name],
}

/// What a written Kotlin classifier name resolves to in a [`ClassifierScope`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum ClassifierLookup<'db> {
    /// One of the lexical type parameters in [`ClassifierScope::type_params`].
    LexicalTypeParam {
        /// Zero-based position in `type_params`.
        index: u16,
    },
    /// A type parameter declared on an enclosing class in scope.
    EnclosingTypeParam {
        /// The enclosing class declaring the parameter.
        owner: TypeId<'db>,
        /// Zero-based position in `owner`'s type parameter list.
        index: u16,
    },
    /// A resolved nominal classifier (class, interface, enum, annotation, or
    /// object).
    Class {
        /// The resolved class identity.
        type_id: TypeId<'db>,
        /// For a simple name found through an enclosing class (own, companion,
        /// or inherited from a superclass), the enclosing class from which it
        /// was reached. Used to derive implicit enclosing type arguments for
        /// inner classes.
        via_enclosing: Option<TypeId<'db>>,
    },
    /// A resolved Kotlin typealias (source, member, or library).
    Alias(TypeAliasLoc<'db>),
    /// Two or more distinct classifiers matched in the same precedence tier
    /// (such as conflicting explicit imports or conflicting user star imports).
    /// Halts fallback to lower-priority scopes.
    Ambiguous,
    /// No classifier matched in any visible scope.
    Unresolved,
}

impl<'db> ClassifierLookup<'db> {
    /// Returns the resolved [`TypeAliasLoc`] when this lookup denotes an alias.
    pub fn as_alias(self) -> Option<TypeAliasLoc<'db>> {
        match self {
            Self::Alias(loc) => Some(loc),
            _ => None,
        }
    }

    /// Returns the resolved class [`TypeId`] when this lookup denotes a class.
    pub fn as_class(self) -> Option<TypeId<'db>> {
        match self {
            Self::Class { type_id, .. } => Some(type_id),
            _ => None,
        }
    }

    fn is_resolved(self) -> bool {
        !matches!(self, Self::Unresolved)
    }
}

/// Resolve the Kotlin classifier `qualifier.name` in `scope` using Kotlin's
/// classifier precedence.
///
/// For a simple name (`qualifier` empty), searches in order:
/// 1. `scope.type_params` (lexical type parameters of the declaration itself).
/// 2. `scope.enclosing`, innermost first: each class's own type parameters
///    (while still inside the innermost class or an `inner` class chain), own
///    declared classifiers, own companion object's declared classifiers, and
///    superclass chain's accessible declared classifiers (interfaces pass no
///    classifiers on to subtypes).
/// 3. File scopes in `scope.file`: explicit named imports (including renamed
///    imports), same-package declarations, default named imports, user star
///    imports (rejecting conflicting matches as [`ClassifierLookup::Ambiguous`]),
///    default star imports in platform priority order, and modeled Kotlin
///    builtins when no standard library provides them.
///
/// For a qualified name (`qualifier` non-empty), resolves the leading segment
/// in `scope`; if it denotes a class, follows the remaining segments through
/// member classes (`nested_type_in`) and, on the last segment, declared member
/// aliases (`declared_type_alias`). A typealias qualifies no nested classifier.
/// If the scoped head walk does not resolve, resolves the full path from the
/// root package.
pub fn lookup_kotlin_classifier<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
) -> ClassifierLookup<'db> {
    let Some(source) = db.lookup_file(scope.file) else {
        return ClassifierLookup::Unresolved;
    };
    if !source.language(db).is_kotlin() || name.as_str().is_empty() {
        return ClassifierLookup::Unresolved;
    }
    if qualifier.is_empty() {
        return lookup_simple(db, source, scope, name.as_str());
    }
    lookup_qualified(db, source, scope, qualifier, name)
}

/// Resolve a simple name in `scope.enclosing` alone (without lexical type
/// parameters or file scopes).
pub(super) fn lookup_enclosing_simple<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    name: &str,
) -> ClassifierLookup<'db> {
    if enclosing.is_empty() || name.is_empty() {
        return ClassifierLookup::Unresolved;
    }
    let view = ClassViewKey::of_file(db, file);
    let mut type_params_in_scope = true;
    for &class in enclosing {
        // 1. Enclosing class's own type parameters (when still in scope).
        if type_params_in_scope
            && let Some(index) = type_decl_in(db, view, class)
                .type_params(db)
                .iter()
                .position(|p| p.name.as_str() == name)
        {
            return ClassifierLookup::EnclosingTypeParam {
                owner: class,
                index: index as u16,
            };
        }
        // 2. Class's own declared nested classes and member aliases.
        if let Some(found) = declared_classifier(db, view, class, name, Some(class), false) {
            return found;
        }
        // 3. Class's own companion object's declared classifiers.
        if let Some(companion) = companion_type_id_in(db, view, class)
            && let Some(found) =
                declared_classifier(db, view, companion, name, Some(companion), false)
        {
            return found;
        }
        // 4. Superclass chain's accessible declared classifiers (nearest
        //    superclass first; interfaces pass no classifiers on in Kotlin).
        let mut seen = vec![class];
        let mut at = class;
        while let Some(superclass) = supertypes_in(db, view, at).superclass
            && !seen.contains(&superclass)
        {
            if let Some(found) = declared_classifier(db, view, superclass, name, Some(class), true)
            {
                return found;
            }
            seen.push(superclass);
            at = superclass;
        }
        // Outer class type parameters are visible only inside `inner` classes.
        type_params_in_scope &= type_decl_in(db, view, class).is_inner_class(db);
    }
    ClassifierLookup::Unresolved
}

fn lookup_simple<'db>(
    db: &'db dyn Db,
    source: SourceFile,
    scope: ClassifierScope<'_, 'db>,
    name: &str,
) -> ClassifierLookup<'db> {
    if let Some(index) = scope
        .type_params
        .iter()
        .position(|param| param.as_str() == name)
    {
        return ClassifierLookup::LexicalTypeParam {
            index: index as u16,
        };
    }
    let in_enclosing = lookup_enclosing_simple(db, scope.file, scope.enclosing, name);
    if in_enclosing.is_resolved() {
        return in_enclosing;
    }
    let name = vlie_salsa::Name::new(db, SmolStr::new(name));
    file_classifier(db, source, name)
}

fn lookup_qualified<'db>(
    db: &'db dyn Db,
    source: SourceFile,
    scope: ClassifierScope<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
) -> ClassifierLookup<'db> {
    let view = ClassViewKey::of_file(db, scope.file);
    let (head, rest) = match qualifier.split_first() {
        Some(parts) => parts,
        None => return lookup_simple(db, source, scope, name.as_str()),
    };
    let head_lookup = lookup_simple(db, source, scope, head.as_str());
    if let ClassifierLookup::Class { type_id: start, .. } = head_lookup
        && let Some(owner) = rest.iter().try_fold(start, |current, segment| {
            nested_type_in(db, view, current, segment.as_str())
        })
        && let Some(found) = member_classifier_qualified(db, view, owner, name.as_str())
    {
        return found;
    }

    // Fall back to fully-qualified package path resolution when the scoped head
    // did not lead to a member classifier.
    let fqn_found = lookup_fully_qualified(db, view, scope.file, qualifier, name);
    if fqn_found.is_resolved() {
        return fqn_found;
    }
    if head_lookup == ClassifierLookup::Ambiguous {
        return ClassifierLookup::Ambiguous;
    }
    ClassifierLookup::Unresolved
}

fn lookup_fully_qualified<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: FileId,
    qualifier: &[Name],
    name: &Name,
) -> ClassifierLookup<'db> {
    let package = dotted(qualifier);
    if let Some(class) = visible_package_class(db, view, file, &package, name.as_str()) {
        return ClassifierLookup::Class {
            type_id: class,
            via_enclosing: None,
        };
    }
    if let Some(alias) = package_type_alias(db, file, &package, name.as_str()) {
        return ClassifierLookup::Alias(alias);
    }
    if let Some(builtin) = crate::kotlin_builtin_type_id_from(db, file, name.as_str())
        && builtin.fqn(db).package == package
    {
        return ClassifierLookup::Class {
            type_id: builtin,
            via_enclosing: None,
        };
    }

    for split in 0..qualifier.len() {
        let top_pkg = dotted(&qualifier[..split]);
        let top_name = qualifier[split].as_str();
        let Some(top) = visible_package_class(db, view, file, &top_pkg, top_name).or_else(|| {
            crate::kotlin_builtin_type_id_from(db, file, top_name)
                .filter(|class| class.fqn(db).package == top_pkg)
        }) else {
            continue;
        };
        let Some(owner) = qualifier[split + 1..]
            .iter()
            .try_fold(top, |current, segment| {
                nested_type_in(db, view, current, segment.as_str())
            })
        else {
            continue;
        };
        if let Some(found) = member_classifier_qualified(db, view, owner, name.as_str()) {
            return found;
        }
    }
    ClassifierLookup::Unresolved
}

/// What a simple name denotes in `file`, outside any enclosing class:
/// explicit named imports, same-package declarations, default named imports,
/// user star imports (rejecting conflicts as ambiguous), default star imports,
/// and modeled Kotlin builtins.
#[salsa::tracked(returns(copy), cycle_result = cyclic_file_classifier)]
fn file_classifier<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    name: vlie_salsa::Name<'db>,
) -> ClassifierLookup<'db> {
    let from = file.file_id(db);
    let header = file_header(db, file);
    let name = name.text(db);
    let name = name.as_str();
    let view = ClassViewKey::of_file(db, from);

    // 1. Explicit named imports (including `import a.B as C`).
    let mut explicit_hits: SmallVec<[ClassifierLookup<'db>; 2]> = SmallVec::new();
    for import in header.imports.iter() {
        let ImportItem::Named { path, alias } = import else {
            continue;
        };
        let Some((declared, prefix)) = path.split_last() else {
            continue;
        };
        if alias.as_ref().unwrap_or(declared).as_str() != name {
            continue;
        }
        let hit = resolve_imported_classifier(db, view, from, prefix, declared.as_str());
        record_candidate(&mut explicit_hits, hit);
    }
    match explicit_hits.as_slice() {
        [only] => return *only,
        [_, _, ..] => return ClassifierLookup::Ambiguous,
        [] => {}
    }

    // 2. Same-package declarations visible to `from`.
    let own_package = header
        .package
        .as_ref()
        .map(|pkg| dotted(pkg.segments()))
        .unwrap_or_default();
    if let Some(class) = visible_package_class(db, view, from, &own_package, name) {
        return ClassifierLookup::Class {
            type_id: class,
            via_enclosing: None,
        };
    }
    if let Some(alias) = package_type_alias(db, from, &own_package, name) {
        return ClassifierLookup::Alias(alias);
    }

    // 3. Default named imports (rank above user star imports in Kotlin).
    if let Some(package) = vlie_common::kotlin_default_named_import(name)
        && let Some(class) = visible_package_class(db, view, from, package, name)
            .or_else(|| crate::kotlin_builtin_type_id_from(db, from, name))
    {
        return ClassifierLookup::Class {
            type_id: class,
            via_enclosing: None,
        };
    }

    // 4. User star imports: check all of them; two distinct visible matches
    //    are ambiguous and halt fallback to default star imports.
    let mut star_hits: SmallVec<[ClassifierLookup<'db>; 2]> = SmallVec::new();
    for import in header.imports.iter() {
        let ImportItem::Star { path } = import else {
            continue;
        };
        let hit = resolve_star_import_classifier(db, view, from, path, name);
        record_candidate(&mut star_hits, hit);
    }
    match star_hits.as_slice() {
        [only] => return *only,
        [_, _, ..] => return ClassifierLookup::Ambiguous,
        [] => {}
    }

    // 5. Default star imports in platform priority order.
    for package in vlie_salsa::target_platform_of(db, from).kotlin_imports() {
        if let Some(class) = visible_package_class(db, view, from, package, name) {
            return ClassifierLookup::Class {
                type_id: class,
                via_enclosing: None,
            };
        }
        if let Some(alias) = package_type_alias(db, from, package, name) {
            return ClassifierLookup::Alias(alias);
        }
    }

    // 6. Modeled Kotlin builtins not covered by the default named list when
    //    no standard library jar supplies them.
    if let Some(builtin) = crate::kotlin_builtin_type_id_from(db, from, name) {
        return ClassifierLookup::Class {
            type_id: builtin,
            via_enclosing: None,
        };
    }

    ClassifierLookup::Unresolved
}

fn cyclic_file_classifier<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _file: SourceFile,
    _name: vlie_salsa::Name<'db>,
) -> ClassifierLookup<'db> {
    ClassifierLookup::Unresolved
}

fn record_candidate<'db>(
    hits: &mut SmallVec<[ClassifierLookup<'db>; 2]>,
    candidate: ClassifierLookup<'db>,
) {
    if !candidate.is_resolved() {
        return;
    }
    if !hits.contains(&candidate) {
        hits.push(candidate);
    }
}

fn resolve_imported_classifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    prefix: &[Name],
    declared: &str,
) -> ClassifierLookup<'db> {
    let package = dotted(prefix);
    if let Some(class) = visible_package_class(db, view, from, &package, declared) {
        return ClassifierLookup::Class {
            type_id: class,
            via_enclosing: None,
        };
    }
    if let Some(alias) = package_type_alias(db, from, &package, declared) {
        return ClassifierLookup::Alias(alias);
    }
    if let Some(builtin) = crate::kotlin_builtin_type_id_from(db, from, declared)
        && builtin.fqn(db).package == package
    {
        return ClassifierLookup::Class {
            type_id: builtin,
            via_enclosing: None,
        };
    }
    // Fast path: declared class path reads no supertypes.
    if let Some(owner) = declared_class_path(db, view, from, prefix) {
        if let Some(found) = declared_classifier(db, view, owner, declared, None, false) {
            return found;
        }
        if let Some(inherited) = nested_type_in(db, view, owner, declared) {
            return ClassifierLookup::Class {
                type_id: inherited,
                via_enclosing: None,
            };
        }
    }
    // Fallback for imports traversing an inherited nested class segment.
    if let Some(owner) = inherited_class_path(db, view, from, prefix)
        && let Some(found) = member_classifier_qualified(db, view, owner, declared)
    {
        return found;
    }
    ClassifierLookup::Unresolved
}

fn resolve_star_import_classifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    path: &[Name],
    name: &str,
) -> ClassifierLookup<'db> {
    let package = dotted(path);
    if let Some(class) = visible_package_class(db, view, from, &package, name) {
        return ClassifierLookup::Class {
            type_id: class,
            via_enclosing: None,
        };
    }
    if let Some(alias) = package_type_alias(db, from, &package, name) {
        return ClassifierLookup::Alias(alias);
    }
    if let Some(builtin) = crate::kotlin_builtin_type_id_from(db, from, name)
        && builtin.fqn(db).package == package
    {
        return ClassifierLookup::Class {
            type_id: builtin,
            via_enclosing: None,
        };
    }
    // `import p.Outer.*` brings in the classifiers `Outer` declares.
    if let Some(owner) = declared_class_path(db, view, from, path)
        && let Some(found) = declared_classifier(db, view, owner, name, None, false)
    {
        return found;
    }
    ClassifierLookup::Unresolved
}

/// Top-level class `(package, name)` visible to `from`, skipping `private`
/// source declarations from other files while preserving `from`'s own.
fn visible_package_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    package: &str,
    name: &str,
) -> Option<TypeId<'db>> {
    let candidates = ScopedTypeIndex::new(db, from).lookup(package, name);
    if let Some(&own) = candidates
        .iter()
        .find(|&&tid| tid.origin(db) == DeclOrigin::Source(from))
    {
        return Some(own);
    }
    if let Some(&visible) = candidates.iter().find(|&&tid| match tid.origin(db) {
        DeclOrigin::Source(other) if other != from => {
            type_decl_in(db, view, tid).visibility(db) != Visibility::Private
        }
        _ => true,
    }) {
        return Some(visible);
    }
    crate::classpath_type_id_from(db, from, package, name)
}

/// Member classifier `name` reached through a qualified receiver class `owner`:
/// nested class (declared or inherited) first, then a typealias declared by
/// `owner` itself (inherited aliases are not reachable via `Sub.Alias`).
fn member_classifier_qualified<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<ClassifierLookup<'db>> {
    if let Some(nested) = nested_type_in(db, view, owner, name) {
        return Some(ClassifierLookup::Class {
            type_id: nested,
            via_enclosing: None,
        });
    }
    declared_type_alias(db, view, owner, name).map(ClassifierLookup::Alias)
}

/// Classifier `name` declared directly on `owner`. When `skip_private` is set
/// (walking a superclass from a subclass), `private` members are skipped.
fn declared_classifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
    via_enclosing: Option<TypeId<'db>>,
    skip_private: bool,
) -> Option<ClassifierLookup<'db>> {
    if let Some(nested) = declared_nested_type_id_in(db, view, owner, name)
        && (!skip_private || type_decl_in(db, view, nested).visibility(db) != Visibility::Private)
    {
        return Some(ClassifierLookup::Class {
            type_id: nested,
            via_enclosing,
        });
    }
    let alias = declared_type_alias(db, view, owner, name)?;
    if skip_private
        && let Some((_, item)) = super::source_alias_item(db, alias)
        && item.visibility == Visibility::Private
    {
        return None;
    }
    Some(ClassifierLookup::Alias(alias))
}

/// Class `path` names from its package down, using only declared nested
/// classes (reads no supertypes).
fn declared_class_path<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    path: &[Name],
) -> Option<TypeId<'db>> {
    (0..path.len()).find_map(|split| {
        let top = visible_package_class(db, view, from, &dotted(&path[..split]), path[split].as_str())?;
        path[split + 1..].iter().try_fold(top, |owner, segment| {
            declared_nested_type_id_in(db, view, owner, segment.as_str())
        })
    })
}

/// Class `path` names from its package down, allowing inherited nested classes.
fn inherited_class_path<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    path: &[Name],
) -> Option<TypeId<'db>> {
    (0..path.len()).find_map(|split| {
        let top = visible_package_class(db, view, from, &dotted(&path[..split]), path[split].as_str())?;
        path[split + 1..].iter().try_fold(top, |owner, segment| {
            nested_type_in(db, view, owner, segment.as_str())
        })
    })
}
