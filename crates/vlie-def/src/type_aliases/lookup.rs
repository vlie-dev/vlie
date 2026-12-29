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
use vlie_salsa::{Db, FileId, SourceFile, TypeId};

use crate::decl_queries::{ClassViewKey, companion_type_id_in, type_decl_in};
use crate::declaration_resolver::supertypes_in;
use crate::item_tree::{ImportItem, Name};
use crate::queries::file_header;

use super::visibility::{
    AccessSite, declared_class_path, declared_classifier_visible, inherited_class_path,
    member_classifier_qualified, member_nested_class_visible, visible_package_class,
};
use super::{TypeAliasLoc, dotted, package_type_alias};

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
    /// The class whose header contains the name, when resolving a header.
    pub header: Option<TypeId<'db>>,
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

/// Outcome of resolving a possibly-qualified Kotlin classifier name together
/// with the exact class qualifier chain selected along the winning path.
pub(super) struct QualifiedLookup<'db> {
    pub(super) lookup: ClassifierLookup<'db>,
    /// Each segment of `qualifier` that resolved to a class on the winning
    /// path, from outermost to innermost: `(qualifier_index, class_id)`.
    pub(super) qualifier_classes: SmallVec<[(usize, TypeId<'db>); 2]>,
    /// When the first segment in `qualifier_classes` was reached by simple name
    /// through an enclosing class, that enclosing class.
    pub(super) head_via_enclosing: Option<TypeId<'db>>,
}

impl<'db> QualifiedLookup<'db> {
    fn simple(lookup: ClassifierLookup<'db>) -> Self {
        Self {
            lookup,
            qualifier_classes: SmallVec::new(),
            head_via_enclosing: None,
        }
    }
}

/// Resolve the Kotlin classifier `qualifier.name` in `scope` using Kotlin's
/// classifier precedence, returning only accessible classifiers.
///
/// For a simple name (`qualifier` empty), searches in order:
/// 1. `scope.type_params` (lexical type parameters of the declaration itself).
/// 2. `scope.enclosing`, innermost first: each class's own type parameters
///    (while still inside the innermost class or an `inner` class chain), own
///    declared classifiers, own companion object's declared classifiers
///    (unless the name is in the header of that companion,
///    `scope.header`), and superclass chain's accessible declared
///    classifiers (interfaces pass no classifiers on to subtypes).
/// 3. File scopes in `scope.file`: explicit named imports (including renamed
///    imports), same-package declarations, default named imports, user star
///    imports (rejecting conflicting matches as [`ClassifierLookup::Ambiguous`]),
///    default star imports in platform priority order, and modeled Kotlin
///    builtins when no standard library provides them.
///
/// For a qualified name (`qualifier` non-empty), resolves the leading segment
/// in `scope`; if it denotes a class, follows the remaining segments through
/// visible member classes (`nested_type_in`) and, on the last segment, visible
/// member classes or declared member aliases (`declared_type_alias`). A
/// typealias qualifies no nested classifier. If the scoped head walk does not
/// resolve, resolves the full path from the root package.
pub fn lookup_kotlin_classifier<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
) -> ClassifierLookup<'db> {
    lookup_kotlin_classifier_inner(db, scope, qualifier, name, false).lookup
}

/// [`lookup_kotlin_classifier`] falling back to inaccessible declarations
/// (`private`, `internal`, `protected`) when no accessible classifier matches.
///
/// Used by ordinary resolution so visibility checks (`K04002` / `K04004`) can
/// diagnose inaccessible references and honor `@Suppress("INVISIBLE_REFERENCE")`
/// rather than misreporting them as unresolved (`K06001` / `K06004`).
pub fn lookup_kotlin_classifier_including_inaccessible<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
) -> ClassifierLookup<'db> {
    lookup_kotlin_classifier_inner(db, scope, qualifier, name, true).lookup
}

/// [`lookup_kotlin_classifier`], additionally returning the resolved class
/// identities along the winning qualifier path so alias expansion attaches
/// `qualifier_args` to the exact classes selected by lookup.
pub(super) fn lookup_kotlin_classifier_with_path<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
) -> QualifiedLookup<'db> {
    lookup_kotlin_classifier_inner(db, scope, qualifier, name, false)
}

fn lookup_kotlin_classifier_inner<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
    include_inaccessible: bool,
) -> QualifiedLookup<'db> {
    let Some(source) = db.lookup_file(scope.file) else {
        return QualifiedLookup::simple(ClassifierLookup::Unresolved);
    };
    if !source.language(db).is_kotlin() || name.as_str().is_empty() {
        return QualifiedLookup::simple(ClassifierLookup::Unresolved);
    }
    if qualifier.is_empty() {
        return QualifiedLookup::simple(lookup_simple(
            db,
            source,
            scope,
            name.as_str(),
            include_inaccessible,
        ));
    }
    lookup_qualified(db, source, scope, qualifier, name, include_inaccessible)
}

/// Resolve a simple name in `scope.enclosing` alone (without lexical type
/// parameters or file scopes).
pub(super) fn lookup_enclosing_simple<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    name: &str,
) -> ClassifierLookup<'db> {
    lookup_enclosing_simple_inner(db, scope, name, false)
}

fn lookup_enclosing_simple_inner<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    name: &str,
    include_inaccessible: bool,
) -> ClassifierLookup<'db> {
    let ClassifierScope {
        file,
        enclosing,
        header,
        ..
    } = scope;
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
        let own_site = AccessSite {
            from: file,
            enclosing,
            in_subclass: false,
            include_inaccessible,
        };
        // 2. Class's own declared nested classes and member aliases.
        if let Some(found) =
            declared_classifier_visible(db, view, own_site, class, name, Some(class))
        {
            return found;
        }
        // 3. Class's own companion object's visible declared classifiers.
        if let Some(companion) = companion_classifier_scope(db, view, class, header)
            && let Some(found) =
                declared_classifier_visible(db, view, own_site, companion, name, Some(companion))
        {
            return found;
        }
        // 4. Superclass chain's accessible declared classifiers (nearest
        //    superclass first; interfaces pass no classifiers on in Kotlin).
        let super_site = AccessSite {
            from: file,
            enclosing,
            in_subclass: true,
            include_inaccessible,
        };
        let mut seen = vec![class];
        let mut at = class;
        while let Some(superclass) = supertypes_in(db, view, at).superclass
            && !seen.contains(&superclass)
        {
            if let Some(found) =
                declared_classifier_visible(db, view, super_site, superclass, name, Some(class))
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
    include_inaccessible: bool,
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
    let in_enclosing = lookup_enclosing_simple_inner(db, scope, name, include_inaccessible);
    if in_enclosing.is_resolved() {
        return in_enclosing;
    }
    let name = vlie_salsa::Name::new(db, SmolStr::new(name));
    file_classifier(db, source, name, include_inaccessible)
}

fn lookup_qualified<'db>(
    db: &'db dyn Db,
    source: SourceFile,
    scope: ClassifierScope<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
    include_inaccessible: bool,
) -> QualifiedLookup<'db> {
    let view = ClassViewKey::of_file(db, scope.file);
    let Some((head, rest)) = qualifier.split_first() else {
        return QualifiedLookup::simple(lookup_simple(
            db,
            source,
            scope,
            name.as_str(),
            include_inaccessible,
        ));
    };
    let site = AccessSite {
        from: scope.file,
        enclosing: scope.enclosing,
        in_subclass: false,
        include_inaccessible,
    };
    let head_lookup = lookup_simple(db, source, scope, head.as_str(), include_inaccessible);
    if let ClassifierLookup::Class {
        type_id: start,
        via_enclosing,
    } = head_lookup
    {
        let mut chain: SmallVec<[(usize, TypeId<'db>); 2]> = SmallVec::new();
        chain.push((0, start));
        let mut owner = Some(start);
        for (offset, segment) in rest.iter().enumerate() {
            let Some(cur) = owner else {
                break;
            };
            let next = member_nested_class_visible(db, view, site, cur, segment.as_str());
            if let Some(next_id) = next {
                chain.push((offset + 1, next_id));
            }
            owner = next;
        }
        if let Some(owner) = owner
            && let Some(found) = member_classifier_qualified(db, view, site, owner, name.as_str())
        {
            return QualifiedLookup {
                lookup: found,
                qualifier_classes: chain,
                head_via_enclosing: via_enclosing,
            };
        }
    }

    // Fall back to fully-qualified package path resolution when the scoped head
    // did not lead to a member classifier.
    let fqn_found = lookup_fully_qualified(db, view, site, qualifier, name);
    if fqn_found.lookup.is_resolved() {
        return fqn_found;
    }
    if head_lookup == ClassifierLookup::Ambiguous {
        return QualifiedLookup::simple(ClassifierLookup::Ambiguous);
    }
    QualifiedLookup::simple(ClassifierLookup::Unresolved)
}

fn lookup_fully_qualified<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
) -> QualifiedLookup<'db> {
    let package = dotted(qualifier);
    if let Some(class) = visible_package_class(
        db,
        view,
        site.from,
        &package,
        name.as_str(),
        site.include_inaccessible,
    ) {
        return QualifiedLookup::simple(ClassifierLookup::Class {
            type_id: class,
            via_enclosing: None,
        });
    }
    if let Some(alias) = package_type_alias(db, site.from, &package, name.as_str()) {
        return QualifiedLookup::simple(ClassifierLookup::Alias(alias));
    }
    if let Some(builtin) = crate::kotlin_builtin_type_id_from(db, site.from, name.as_str())
        && builtin.fqn(db).package == package
    {
        return QualifiedLookup::simple(ClassifierLookup::Class {
            type_id: builtin,
            via_enclosing: None,
        });
    }

    for split in 0..qualifier.len() {
        let top_pkg = dotted(&qualifier[..split]);
        let top_name = qualifier[split].as_str();
        let Some(top) = visible_package_class(
            db,
            view,
            site.from,
            &top_pkg,
            top_name,
            site.include_inaccessible,
        )
        .or_else(|| {
            crate::kotlin_builtin_type_id_from(db, site.from, top_name)
                .filter(|class| class.fqn(db).package == top_pkg)
        }) else {
            continue;
        };
        let mut chain: SmallVec<[(usize, TypeId<'db>); 2]> = SmallVec::new();
        chain.push((split, top));
        let mut owner = Some(top);
        for (offset, segment) in qualifier[split + 1..].iter().enumerate() {
            let Some(cur) = owner else {
                break;
            };
            let next = member_nested_class_visible(db, view, site, cur, segment.as_str());
            if let Some(next_id) = next {
                chain.push((split + 1 + offset, next_id));
            }
            owner = next;
        }
        let Some(owner) = owner else {
            continue;
        };
        if let Some(found) = member_classifier_qualified(db, view, site, owner, name.as_str()) {
            return QualifiedLookup {
                lookup: found,
                qualifier_classes: chain,
                head_via_enclosing: None,
            };
        }
    }
    QualifiedLookup::simple(ClassifierLookup::Unresolved)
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
    include_inaccessible: bool,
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
        let hit = resolve_imported_classifier(
            db,
            view,
            from,
            prefix,
            declared.as_str(),
            include_inaccessible,
        );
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
    if let Some(class) =
        visible_package_class(db, view, from, &own_package, name, include_inaccessible)
    {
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
        && let Some(class) =
            visible_package_class(db, view, from, package, name, include_inaccessible)
                .or_else(|| crate::kotlin_builtin_type_id_from(db, from, name))
    {
        return ClassifierLookup::Class {
            type_id: class,
            via_enclosing: None,
        };
    }

    // 4. User star imports: check all of them; two distinct matches are
    //    ambiguous and halt fallback to default star imports.
    let mut star_hits: SmallVec<[ClassifierLookup<'db>; 2]> = SmallVec::new();
    for import in header.imports.iter() {
        let ImportItem::Star { path } = import else {
            continue;
        };
        let hit = resolve_star_import_classifier(db, view, from, path, name, include_inaccessible);
        record_candidate(&mut star_hits, hit);
    }
    match star_hits.as_slice() {
        [only] => return *only,
        [_, _, ..] => return ClassifierLookup::Ambiguous,
        [] => {}
    }

    // 5. Default star imports in platform priority order.
    for package in vlie_salsa::target_platform_of(db, from).kotlin_imports() {
        if let Some(class) =
            visible_package_class(db, view, from, package, name, include_inaccessible)
        {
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
    _include_inaccessible: bool,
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
    include_inaccessible: bool,
) -> ClassifierLookup<'db> {
    let package = dotted(prefix);
    if let Some(class) =
        visible_package_class(db, view, from, &package, declared, include_inaccessible)
    {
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
    let site = AccessSite {
        from,
        enclosing: &[],
        in_subclass: false,
        include_inaccessible,
    };
    // Fast path: declared class path reads no supertypes.
    if let Some(owner) = declared_class_path(db, view, from, prefix, include_inaccessible) {
        if let Some(found) = declared_classifier_visible(db, view, site, owner, declared, None) {
            return found;
        }
        if let Some(inherited) = member_nested_class_visible(db, view, site, owner, declared) {
            return ClassifierLookup::Class {
                type_id: inherited,
                via_enclosing: None,
            };
        }
    }
    // Fallback for imports traversing an inherited nested class segment.
    if let Some(owner) = inherited_class_path(db, view, from, prefix, include_inaccessible)
        && let Some(found) = member_classifier_qualified(db, view, site, owner, declared)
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
    include_inaccessible: bool,
) -> ClassifierLookup<'db> {
    let package = dotted(path);
    if let Some(class) = visible_package_class(db, view, from, &package, name, include_inaccessible)
    {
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
    let site = AccessSite {
        from,
        enclosing: &[],
        in_subclass: false,
        include_inaccessible,
    };
    // `import p.Outer.*` brings in classifiers `Outer` declares.
    if let Some(owner) = declared_class_path(db, view, from, path, include_inaccessible)
        && let Some(found) = declared_classifier_visible(db, view, site, owner, name, None)
    {
        return found;
    }
    ClassifierLookup::Unresolved
}
