// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared Kotlin classifier lookup used by both typealias identity and
//! typealias right-hand-side expansion.
//!
//! A written classifier name in a [`ClassifierScope`] (declaring or use-site
//! file, enclosing classes innermost first, and lexical type parameters) is
//! resolved in Kotlin's precedence order while keeping the declaration and
//! resolution boundary acyclic: inherited hierarchy edges come through
//! [`vlie_declaration_index::DeclarationResolver`].

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_salsa::{Db, FileId, SourceFile, TypeId};

use vlie_declaration_types::{CompanionFact, DeclKind};
use vlie_declaration_index::decl_queries::{ClassViewKey, companion_type_id_in, type_decl_in};
use vlie_declaration_index::declaration_resolver::{TypeParameterScope, supertypes_in};
use vlie_item_tree::item_tree::{ImportItem, Name};
use vlie_item_tree::queries::file_header;

use super::visibility::{
    AccessSite, declared_class_path, declared_classifier_visible, inherited_class_path,
    member_classifier_qualified, member_nested_class_visible, visible_package_class,
};
use super::{TypeAliasLoc, dotted, expanded_alias_decl, package_type_alias};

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
    /// Whether enclosing class type parameters participate at this use.
    pub type_parameters: TypeParameterScope,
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
    /// (such as conflicting explicit imports or conflicting user star imports),
    /// for a qualified name each with a member of the rest of the name.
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
///    imports, default star imports in platform priority order, and modeled
///    Kotlin builtins when no standard library provides them. Several matches
///    in one of them are [`ClassifierLookup::Ambiguous`]. A declaration that an
///    import renames is only in scope under its new name.
///
/// For a qualified name (`qualifier` non-empty), looks for the leading segment
/// in the same scopes, where no type parameter answers. Each class it denotes
/// in one scope is followed through the remaining segments: visible member
/// classes (`nested_type_in`) and, on the last segment, visible member classes
/// or declared member aliases (`declared_type_alias`). A scope where no class
/// has the whole path leaves it to the next one, and one where several have it
/// is ambiguous. A typealias qualifies no nested classifier. If no scope has
/// the path, resolves it from the root package.
pub fn lookup_kotlin_classifier<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
) -> ClassifierLookup<'db> {
    lookup_kotlin_classifier_inner(db, scope, None, qualifier, name, false).lookup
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
    lookup_kotlin_classifier_inner(db, scope, None, qualifier, name, true).lookup
}

/// What ordinary type resolution binds a written name to: the accessible
/// classifier ([`lookup_kotlin_classifier`]), or, when there is none, one the
/// scope has no access to
/// ([`lookup_kotlin_classifier_including_inaccessible`]).
pub fn resolve_kotlin_classifier<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
) -> ClassifierLookup<'db> {
    resolve_kotlin_classifier_with_imports(db, scope, None, qualifier, name)
}

/// [`resolve_kotlin_classifier`] evaluated against an optional override import
/// list.
///
/// When `custom_imports` is `None`, keeps the Salsa-tracked `file_classifier`
/// fast path against `scope.file`'s live imports. When `Some(imports)`, runs
/// the same file-scope walk over `imports`, preserving `retain_available`,
/// `renames`, `AccessSite`, qualified fallback, and accessible-before-inaccessible
/// precedence.
pub fn resolve_kotlin_classifier_with_imports<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    custom_imports: Option<&[ImportItem]>,
    qualifier: &[Name],
    name: &Name,
) -> ClassifierLookup<'db> {
    let accessible =
        lookup_kotlin_classifier_inner(db, scope, custom_imports, qualifier, name, false).lookup;
    if accessible.is_resolved() {
        return accessible;
    }
    lookup_kotlin_classifier_inner(db, scope, custom_imports, qualifier, name, true).lookup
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
    lookup_kotlin_classifier_inner(db, scope, None, qualifier, name, false)
}

fn lookup_kotlin_classifier_inner<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    custom_imports: Option<&[ImportItem]>,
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
            custom_imports,
            name.as_str(),
            include_inaccessible,
        ));
    }
    lookup_qualified(
        db,
        source,
        scope,
        custom_imports,
        qualifier,
        name,
        include_inaccessible,
    )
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
        type_parameters,
        ..
    } = scope;
    if enclosing.is_empty() || name.is_empty() {
        return ClassifierLookup::Unresolved;
    }
    let view = ClassViewKey::of_file(db, file);
    // Outer class type parameters are visible only inside `inner` classes.
    // A static nested alias or a non-inner header starts without capture.
    for (class, parameters) in type_parameters.classes(db, view, enclosing) {
        // 1. Enclosing class's own type parameters (when still in scope).
        if parameters.includes()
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
        if let Some(found) = inherited_classifier(db, view, own_site, class, name) {
            return found;
        }
    }
    ClassifierLookup::Unresolved
}

/// The accessible classifier the given class inherits along its superclass
/// chain. Kotlin class scopes and an object's superclass constructor
/// arguments use this same inheritance lookup.
pub fn lookup_kotlin_inherited_classifier<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<ClassifierLookup<'db>> {
    let view = ClassViewKey::of_file(db, scope.file);
    let site = AccessSite {
        from: scope.file,
        enclosing: scope.enclosing,
        in_subclass: true,
        include_inaccessible: false,
    };
    inherited_classifier(db, view, site, class, name)
}

fn inherited_classifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<ClassifierLookup<'db>> {
    let site = AccessSite {
        in_subclass: true,
        ..site
    };
    let mut seen = FxHashSet::default();
    seen.insert(class);
    let mut at = class;
    while let Some(superclass) = supertypes_in(db, view, at).superclass
        && seen.insert(superclass)
    {
        if let Some(found) =
            declared_classifier_visible(db, view, site, superclass, name, Some(class))
        {
            return Some(found);
        }
        at = superclass;
    }
    None
}

fn lookup_simple<'db>(
    db: &'db dyn Db,
    source: SourceFile,
    scope: ClassifierScope<'_, 'db>,
    custom_imports: Option<&[ImportItem]>,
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
    match custom_imports {
        None => {
            let name = vlie_salsa::Name::new(db, SmolStr::new(name));
            file_classifier(db, source, name, include_inaccessible)
        }
        Some(imports) => visit_file_scopes(
            db,
            source,
            imports,
            name,
            include_inaccessible,
            |candidates| Some(only_candidate(candidates)),
        )
        .unwrap_or(ClassifierLookup::Unresolved),
    }
}

fn lookup_qualified<'db>(
    db: &'db dyn Db,
    source: SourceFile,
    scope: ClassifierScope<'_, 'db>,
    custom_imports: Option<&[ImportItem]>,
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
            custom_imports,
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
    // Each scope answers for the whole name: a class of the head's name that
    // has no such member leaves it to the next scope.
    let head_scope = ClassifierScope {
        type_parameters: scope.type_parameters.for_qualifier(),
        ..scope
    };
    let in_enclosing =
        lookup_enclosing_simple_inner(db, head_scope, head.as_str(), include_inaccessible);
    if let Some(found) = member_path(db, view, site, in_enclosing, rest, name.as_str()) {
        return found;
    }
    // The tracked answer spares the walk over the scopes where they have no
    // class of the head's name, as for the first segment of a package.
    let should_walk_file_scopes = match custom_imports {
        None => {
            let interned = vlie_salsa::Name::new(db, SmolStr::new(head.as_str()));
            file_classifier(db, source, interned, include_inaccessible).is_resolved()
        }
        Some(_) => true,
    };
    if should_walk_file_scopes {
        let live_header = custom_imports.is_none().then(|| file_header(db, source));
        let imports = custom_imports.unwrap_or_else(|| {
            live_header
                .as_deref()
                .map(|header| header.imports.as_ref())
                .unwrap_or(&[])
        });
        let found = visit_file_scopes(
            db,
            source,
            imports,
            head.as_str(),
            include_inaccessible,
            |candidates| {
                let mut hits: SmallVec<[QualifiedLookup<'db>; 1]> = SmallVec::new();
                for &candidate in candidates {
                    if let Some(hit) = member_path(db, view, site, candidate, rest, name.as_str())
                        && hits.iter().all(|known| known.lookup != hit.lookup)
                    {
                        hits.push(hit);
                    }
                }
                let first = hits.pop()?;
                Some(if hits.is_empty() {
                    first
                } else {
                    QualifiedLookup::simple(ClassifierLookup::Ambiguous)
                })
            },
        );
        if let Some(found) = found {
            return found;
        }
    }

    // Fall back to fully-qualified package path resolution when no scope has
    // a head that leads to a member classifier.
    lookup_fully_qualified(db, view, site, qualifier, name)
}

/// The classifier that `rest` and `name` select from the class `head`, or
/// `None` when `head` is no class or has no such member.
fn member_path<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    head: ClassifierLookup<'db>,
    rest: &[Name],
    name: &str,
) -> Option<QualifiedLookup<'db>> {
    let ClassifierLookup::Class {
        type_id: start,
        via_enclosing,
    } = head
    else {
        return None;
    };
    let mut chain: SmallVec<[(usize, TypeId<'db>); 2]> = SmallVec::new();
    chain.push((0, start));
    let mut owner = start;
    for (offset, segment) in rest.iter().enumerate() {
        owner = member_nested_class_visible(db, view, site, owner, segment.as_str())?;
        chain.push((offset + 1, owner));
    }
    Some(QualifiedLookup {
        lookup: member_classifier_qualified(db, view, site, owner, name)?,
        qualifier_classes: chain,
        head_via_enclosing: via_enclosing,
    })
}

fn lookup_fully_qualified<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
) -> QualifiedLookup<'db> {
    if let Some(found) = package_classifier(
        db,
        view,
        site.from,
        &dotted(qualifier),
        name.as_str(),
        site.include_inaccessible,
    ) {
        return QualifiedLookup::simple(found);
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
            vlie_declaration_index::kotlin_builtin_type_id_from(db, site.from, top_name)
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

/// What a simple name denotes in `file`, outside any enclosing class: the one
/// classifier of the nearest scope that has any ([`visit_file_scopes`]), or
/// [`ClassifierLookup::Ambiguous`] when that scope has several.
#[salsa::tracked(returns(copy), cycle_result = cyclic_file_classifier)]
fn file_classifier<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    name: vlie_salsa::Name<'db>,
    include_inaccessible: bool,
) -> ClassifierLookup<'db> {
    let header = file_header(db, file);
    visit_file_scopes(
        db,
        file,
        &header.imports,
        name.text(db).as_str(),
        include_inaccessible,
        |candidates| Some(only_candidate(candidates)),
    )
    .unwrap_or(ClassifierLookup::Unresolved)
}

/// Pass `visit` the classifiers of `name` in each scope of `file` that has
/// any, nearest first, until it returns a value. The scopes are the explicit
/// named imports, the declarations of the package, the default named imports,
/// the star imports, the default star imports in platform priority order, and
/// the modeled Kotlin builtins.
///
/// An import that renames a declaration takes it out of every other scope.
/// Of several classifiers in one scope, some give way to the others
/// ([`retain_available`]).
fn visit_file_scopes<'db, T>(
    db: &'db dyn Db,
    file: SourceFile,
    imports: &[ImportItem],
    name: &str,
    include_inaccessible: bool,
    mut visit: impl FnMut(&[ClassifierLookup<'db>]) -> Option<T>,
) -> Option<T> {
    let from = file.file_id(db);
    let header = file_header(db, file);
    let view = ClassViewKey::of_file(db, from);
    let renamed_from = |package: &str| renames(imports, package, name);
    let in_package = |package: &str| {
        (!renamed_from(package))
            .then(|| package_classifier(db, view, from, package, name, include_inaccessible))
            .flatten()
    };

    // 1. Explicit named imports (including `import a.B as C`).
    let mut explicit: SmallVec<[ClassifierLookup<'db>; 2]> = SmallVec::new();
    for import in imports.iter() {
        let ImportItem::Named { path, alias } = import else {
            continue;
        };
        let Some((declared, prefix)) = path.split_last() else {
            continue;
        };
        if alias.as_ref().unwrap_or(declared).as_str() == name {
            record_candidate(
                &mut explicit,
                resolve_imported_classifier(
                    db,
                    view,
                    from,
                    prefix,
                    declared.as_str(),
                    include_inaccessible,
                ),
            );
        }
    }
    retain_available(db, from, name, &mut explicit);
    if !explicit.is_empty()
        && let Some(found) = visit(&explicit)
    {
        return Some(found);
    }

    // 2. Same-package declarations visible to `from`.
    let own_package = header
        .package
        .as_ref()
        .map(|pkg| dotted(pkg.segments()))
        .unwrap_or_default();
    if let Some(own) = in_package(&own_package)
        && let Some(found) = visit(&[own])
    {
        return Some(found);
    }

    // 3. Default named imports (rank above user star imports in Kotlin).
    let builtin = || {
        vlie_declaration_index::kotlin_builtin_type_id_from(db, from, name)
            .filter(|class| !renamed_from(&class.fqn(db).package))
            .map(|class| ClassifierLookup::Class {
                type_id: class,
                via_enclosing: None,
            })
    };
    if let Some(package) = vlie_core::kotlin_default_named_import(name)
        && let Some(default) = in_package(package).or_else(builtin)
        && let Some(found) = visit(&[default])
    {
        return Some(found);
    }

    // 4. User star imports.
    let starred = star_import_candidates(db, file, imports, name, include_inaccessible);
    if !starred.is_empty()
        && let Some(found) = visit(&starred)
    {
        return Some(found);
    }

    // 5. Default star imports in platform priority order.
    for package in vlie_salsa::target_platform_of(db, from).kotlin_imports() {
        if let Some(default) = in_package(package)
            && let Some(found) = visit(&[default])
        {
            return Some(found);
        }
    }

    // 6. Modeled Kotlin builtins not covered by the default named list when
    //    no standard library jar supplies them.
    builtin().and_then(|builtin| visit(&[builtin]))
}

/// The classifiers of `name` that the star imports in `imports` bring in for
/// `file`. The imports are one scope, in which none hides another.
fn star_import_candidates<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    imports: &[ImportItem],
    name: &str,
    include_inaccessible: bool,
) -> SmallVec<[ClassifierLookup<'db>; 2]> {
    let from = file.file_id(db);
    let view = ClassViewKey::of_file(db, from);
    let mut starred: SmallVec<[ClassifierLookup<'db>; 2]> = SmallVec::new();
    for import in imports.iter() {
        let ImportItem::Star { path } = import else {
            continue;
        };
        if !renames(imports, &dotted(path), name) {
            record_candidate(
                &mut starred,
                resolve_star_import_classifier(db, view, from, path, name, include_inaccessible),
            );
        }
    }
    retain_available(db, from, name, &mut starred);
    starred
}

/// Whether one of `imports` renames `name` of `owner`, a package or a class.
fn renames(imports: &[ImportItem], owner: &str, name: &str) -> bool {
    imports.iter().any(|import| {
        matches!(import, ImportItem::Named { path, alias: Some(_) }
        if path.split_last().is_some_and(|(declared, prefix)| {
            declared.as_str() == name && dotted(prefix) == owner
        }))
    })
}

/// The one classifier of a scope with `candidates`.
fn only_candidate<'db>(candidates: &[ClassifierLookup<'db>]) -> ClassifierLookup<'db> {
    match candidates {
        [] => ClassifierLookup::Unresolved,
        [only] => *only,
        _ => ClassifierLookup::Ambiguous,
    }
}

/// What `name` denotes in the star imports that the Kotlin file `from` writes,
/// whatever the scopes before them declare.
pub fn star_imported_classifier<'db>(
    db: &'db dyn Db,
    from: FileId,
    name: &str,
) -> ClassifierLookup<'db> {
    let Some(source) = db.lookup_file(from) else {
        return ClassifierLookup::Unresolved;
    };
    let header = file_header(db, source);
    let candidates = |include_inaccessible| {
        only_candidate(&star_import_candidates(
            db,
            source,
            &header.imports,
            name,
            include_inaccessible,
        ))
    };
    let accessible = candidates(false);
    if accessible.is_resolved() {
        return accessible;
    }
    candidates(true)
}

/// The class that `name` stands for as a value where the scopes of the Kotlin
/// file `from` give the name several classifiers
/// ([`ClassifierLookup::Ambiguous`]): the only one of them that is an object
/// or has a companion object. `None` when none or more than one is.
pub fn value_of_ambiguous_classifier<'db>(
    db: &'db dyn Db,
    from: FileId,
    name: &str,
) -> Option<TypeId<'db>> {
    let source = db.lookup_file(from)?;
    let header = file_header(db, source);
    let view = ClassViewKey::of_file(db, from);
    let values_of = |candidates: &[ClassifierLookup<'db>]| {
        candidates
            .iter()
            .filter_map(|&candidate| match candidate {
                ClassifierLookup::Class { type_id, .. } => Some(type_id),
                ClassifierLookup::Alias(alias) => {
                    expanded_alias_decl(db, from, alias)?.body.class_id()
                }
                _ => None,
            })
            .filter(|&class| {
                let declared = type_decl_in(db, view, class);
                matches!(
                    declared.kind(db),
                    DeclKind::Object | DeclKind::CompanionObject
                ) || declared.companion_fact(db) != CompanionFact::Absent
            })
            .collect::<SmallVec<[TypeId<'db>; 2]>>()
    };
    let nearest = |include_inaccessible| {
        visit_file_scopes(
            db,
            source,
            &header.imports,
            name,
            include_inaccessible,
            |candidates| Some(values_of(candidates)),
        )
    };
    match nearest(false).or_else(|| nearest(true))?.as_slice() {
        [only] => Some(*only),
        _ => None,
    }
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

/// Annotation classes of the Kotlin standard library that one of its packages
/// declares and another repeats as a typealias. kotlinc drops the typealias
/// beside its class (`FirPlatformClassMapper.classTypealiasesThatDontCauseAmbiguity`).
const REPEATED_ANNOTATIONS: [&str; 3] = ["SharedImmutable", "ThreadLocal", "Throws"];

/// Drop the candidates of one scope that give way to another one: a typealias
/// that repeats an annotation class beside it ([`REPEATED_ANNOTATIONS`]), and
/// what the Kotlin API version of `from` hides, unless it hides them all.
fn retain_available<'db>(
    db: &'db dyn Db,
    from: FileId,
    name: &str,
    candidates: &mut SmallVec<[ClassifierLookup<'db>; 2]>,
) {
    if candidates.len() < 2 {
        return;
    }
    let of_library = |class: TypeId<'db>| {
        let package = class.fqn(db).package;
        package == "kotlin" || package.starts_with("kotlin.")
    };
    if REPEATED_ANNOTATIONS.contains(&name)
        && candidates
            .iter()
            .any(|candidate| candidate.as_class().is_some_and(of_library))
    {
        candidates.retain(|candidate| {
            !matches!(candidate, ClassifierLookup::Alias(TypeAliasLoc::Library { facade, .. })
                if of_library(*facade))
        });
    }
    let available: SmallVec<[ClassifierLookup<'db>; 2]> = candidates
        .iter()
        .copied()
        .filter(|&candidate| match candidate {
            ClassifierLookup::Class { type_id, .. } => {
                !vlie_declaration_index::decl_provider::class_gives_way(db, from, type_id)
            }
            ClassifierLookup::Alias(alias) => !super::type_alias_gives_way(db, from, alias),
            _ => true,
        })
        .collect();
    if !available.is_empty() {
        *candidates = available;
    }
}

/// The class or typealias `name` that `package` declares, a modeled Kotlin
/// builtin included when no library supplies it.
fn package_classifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    package: &str,
    name: &str,
    include_inaccessible: bool,
) -> Option<ClassifierLookup<'db>> {
    let class = |type_id| ClassifierLookup::Class {
        type_id,
        via_enclosing: None,
    };
    visible_package_class(db, view, from, package, name, include_inaccessible)
        .map(class)
        .or_else(|| package_type_alias(db, from, package, name).map(ClassifierLookup::Alias))
        .or_else(|| {
            vlie_declaration_index::kotlin_builtin_type_id_from(db, from, name)
                .filter(|builtin| builtin.fqn(db).package == package)
                .map(class)
        })
}

fn resolve_imported_classifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    prefix: &[Name],
    declared: &str,
    include_inaccessible: bool,
) -> ClassifierLookup<'db> {
    if let Some(found) = package_classifier(
        db,
        view,
        from,
        &dotted(prefix),
        declared,
        include_inaccessible,
    ) {
        return found;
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
    if let Some(found) =
        package_classifier(db, view, from, &dotted(path), name, include_inaccessible)
    {
        return found;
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
