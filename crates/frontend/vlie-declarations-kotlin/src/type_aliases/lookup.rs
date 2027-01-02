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

use vlie_declaration_index::decl_queries::{ClassViewKey, companion_type_id_in, type_decl_in};
use vlie_declaration_index::declaration_resolver::{TypeParameterScope, supertypes_in};
use vlie_declaration_types::{CompanionFact, DeclKind};
use vlie_item_tree::item_tree::{ImportItem, Name};
use vlie_item_tree::queries::file_header;

use super::visibility::{
    Accepts, AccessSite, declared_class_path, declared_class_visible, declared_classifier_visible,
    package_classifier, qualifier_class,
};
use super::{TypeAliasLoc, dotted, expanded_alias_decl};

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
/// in one scope is followed through the remaining segments: visible classes and,
/// on the last segment, typealiases, each of which the class before it declares
/// itself. A scope where no class has the whole path leaves it to the next one,
/// and one where several have it is ambiguous. A typealias qualifies no nested
/// classifier. If no scope has the path, resolves it as a fully qualified name,
/// the longest package first.
///
/// A declaration that is deprecated at the hidden level, or newer than the
/// Kotlin API version of the file, answers only where no scope has another.
pub fn lookup_kotlin_classifier<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
) -> ClassifierLookup<'db> {
    best_ranked(&Accepts::ACCESSIBLE_RANKS, |accepts| {
        lookup_kotlin_classifier_inner(db, scope, None, qualifier, name, accepts)
    })
    .lookup
}

/// What ordinary type resolution binds a written name to: the accessible
/// classifier ([`lookup_kotlin_classifier`]), or, when there is none, one the
/// scope has no access to, so a visibility check can report the access and not
/// an unresolved name.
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
/// the same walk over `imports`, with the same precedence.
pub fn resolve_kotlin_classifier_with_imports<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    custom_imports: Option<&[ImportItem]>,
    qualifier: &[Name],
    name: &Name,
) -> ClassifierLookup<'db> {
    best_ranked(&Accepts::ALL_RANKS, |accepts| {
        lookup_kotlin_classifier_inner(db, scope, custom_imports, qualifier, name, accepts)
    })
    .lookup
}

/// [`resolve_kotlin_classifier`], additionally returning the resolved class
/// identities along the winning qualifier path so alias expansion attaches
/// `qualifier_args` to the exact classes selected by lookup. A typealias
/// answers without access too: its use reports the access and the type it
/// stands for stays known.
pub(super) fn lookup_kotlin_classifier_with_path<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    qualifier: &[Name],
    name: &Name,
) -> QualifiedLookup<'db> {
    best_ranked(&Accepts::ALL_RANKS, |accepts| {
        lookup_kotlin_classifier_inner(db, scope, None, qualifier, name, accepts)
    })
}

/// The answer of the first of `ranks` that resolves the name.
fn best_ranked<'db>(
    ranks: &[Accepts],
    lookup: impl Fn(Accepts) -> QualifiedLookup<'db>,
) -> QualifiedLookup<'db> {
    ranks
        .iter()
        .map(|&accepts| lookup(accepts))
        .find(|found| found.lookup.is_resolved())
        .unwrap_or_else(|| QualifiedLookup::simple(ClassifierLookup::Unresolved))
}

fn lookup_kotlin_classifier_inner<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    custom_imports: Option<&[ImportItem]>,
    qualifier: &[Name],
    name: &Name,
    accepts: Accepts,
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
            accepts,
        ));
    }
    lookup_qualified(db, source, scope, custom_imports, qualifier, name, accepts)
}

/// Resolve a simple name in `scope.enclosing` alone (without lexical type
/// parameters or file scopes). A hidden declaration answers only where the file
/// scopes have no other.
pub(super) fn lookup_enclosing_simple<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    name: &Name,
) -> ClassifierLookup<'db> {
    let found = lookup_enclosing_simple_inner(
        db,
        scope,
        scope.enclosing,
        name.as_str(),
        Accepts::ACCESSIBLE,
    );
    if !found.is_resolved() {
        return found;
    }
    let available = lookup_enclosing_simple_inner(
        db,
        scope,
        scope.enclosing,
        name.as_str(),
        Accepts::AVAILABLE,
    );
    if available.is_resolved() {
        return available;
    }
    if lookup_kotlin_classifier(db, scope, &[], name) == found {
        found
    } else {
        ClassifierLookup::Unresolved
    }
}

/// A scope-tower step searches one class with the access rights of the
/// actual lexical use, which can be nested further inside another class.
pub(super) fn lookup_enclosing_at<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    access: &[TypeId<'db>],
    name: &Name,
    available_only: bool,
    enforce_visibility: bool,
) -> ClassifierLookup<'db> {
    let found = lookup_enclosing_simple_inner(db, scope, access, name.as_str(), Accepts::AVAILABLE);
    if found.is_resolved() {
        return found;
    }
    let ranks = match (available_only, enforce_visibility) {
        (true, true) => return ClassifierLookup::Unresolved,
        (true, false) => &[Accepts::INACCESSIBLE][..],
        (false, true) => &[Accepts::ACCESSIBLE][..],
        (false, false) => &Accepts::ALL_RANKS[..],
    };
    let found = ranks
        .iter()
        .map(|&accepts| lookup_enclosing_simple_inner(db, scope, access, name.as_str(), accepts))
        .find(|found| found.is_resolved())
        .unwrap_or(ClassifierLookup::Unresolved);
    // A lower-ranked candidate can answer only if the real lexical use
    // has no better one. File scopes decide this ranking but cannot
    // supply the answer of the enclosing-only step.
    let lexical = ClassifierScope {
        enclosing: access,
        ..scope
    };
    let best = if enforce_visibility {
        lookup_kotlin_classifier(db, lexical, &[], name)
    } else {
        resolve_kotlin_classifier(db, lexical, &[], name)
    };
    if found == best {
        found
    } else {
        ClassifierLookup::Unresolved
    }
}

fn lookup_enclosing_simple_inner<'db>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    access: &[TypeId<'db>],
    name: &str,
    accepts: Accepts,
) -> ClassifierLookup<'db> {
    visit_enclosing_scopes(db, scope, access, name, accepts, Some)
        .unwrap_or(ClassifierLookup::Unresolved)
}

/// The first answer `visit` gives for what the scopes of `scope.enclosing`
/// have under `name`, innermost first: those of a class, of its companion
/// object and of each of its superclasses are separate scopes.
fn visit_enclosing_scopes<'db, T>(
    db: &'db dyn Db,
    scope: ClassifierScope<'_, 'db>,
    access: &[TypeId<'db>],
    name: &str,
    accepts: Accepts,
    mut visit: impl FnMut(ClassifierLookup<'db>) -> Option<T>,
) -> Option<T> {
    let ClassifierScope {
        file,
        enclosing,
        header,
        type_parameters,
        ..
    } = scope;
    if enclosing.is_empty() || name.is_empty() {
        return None;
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
            && let Some(answer) = visit(ClassifierLookup::EnclosingTypeParam {
                owner: class,
                index: index as u16,
            })
        {
            return Some(answer);
        }
        let own_site = AccessSite {
            from: file,
            enclosing: access,
            in_subclass: false,
            accepts,
        };
        // 2. Class's own declared nested classes and member aliases.
        if let Some(found) =
            declared_classifier_visible(db, view, own_site, class, name, Some(class))
            && let Some(answer) = visit(found)
        {
            return Some(answer);
        }
        // 3. Class's own companion object's visible declared classifiers.
        if let Some(companion) = companion_classifier_scope(db, view, class, header)
            && let Some(found) =
                declared_classifier_visible(db, view, own_site, companion, name, Some(companion))
            && let Some(answer) = visit(found)
        {
            return Some(answer);
        }
        // 4. Superclass chain's accessible declared classifiers (nearest
        //    superclass first; interfaces pass no classifiers on in Kotlin).
        let inherited = visit_inherited_scopes(db, view, own_site, class, name, &mut visit);
        if inherited.is_some() {
            return inherited;
        }
    }
    None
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
        accepts: Accepts::AVAILABLE,
    };
    visit_inherited_scopes(db, view, site, class, name, &mut Some).or_else(|| {
        let accepts = Accepts::ACCESSIBLE;
        let site = AccessSite { accepts, ..site };
        visit_inherited_scopes(db, view, site, class, name, &mut Some)
    })
}

/// The first answer `visit` gives for what a superclass of `class` declares
/// under `name`, nearest first.
fn visit_inherited_scopes<'db, T>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    class: TypeId<'db>,
    name: &str,
    visit: &mut impl FnMut(ClassifierLookup<'db>) -> Option<T>,
) -> Option<T> {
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
            && let Some(answer) = visit(found)
        {
            return Some(answer);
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
    accepts: Accepts,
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
    let in_enclosing = lookup_enclosing_simple_inner(db, scope, scope.enclosing, name, accepts);
    if in_enclosing.is_resolved() {
        return in_enclosing;
    }
    match custom_imports {
        None => {
            let name = vlie_salsa::Name::new(db, SmolStr::new(name));
            file_classifier(db, source, name, accepts)
        }
        Some(imports) => visit_file_scopes(db, source, imports, name, accepts, |candidates| {
            Some(only_candidate(candidates))
        })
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
    accepts: Accepts,
) -> QualifiedLookup<'db> {
    let view = ClassViewKey::of_file(db, scope.file);
    let Some((head, rest)) = qualifier.split_first() else {
        return QualifiedLookup::simple(lookup_simple(
            db,
            source,
            scope,
            custom_imports,
            name.as_str(),
            accepts,
        ));
    };
    let site = AccessSite {
        from: scope.file,
        enclosing: scope.enclosing,
        in_subclass: false,
        accepts,
    };
    // Each scope answers for the whole name: a class of the head's name that
    // has no such member leaves it to the next scope.
    let head_scope = ClassifierScope {
        type_parameters: scope.type_parameters.for_qualifier(),
        ..scope
    };
    let head_accepts = accepts.for_qualifier();
    let in_enclosing = visit_enclosing_scopes(
        db,
        head_scope,
        head_scope.enclosing,
        head.as_str(),
        head_accepts,
        |candidate| member_path(db, view, site, candidate, rest, name.as_str()),
    );
    if let Some(found) = in_enclosing {
        return found;
    }
    // The tracked answer spares the walk over the scopes where they have no
    // class of the head's name, as for the first segment of a package.
    let should_walk_file_scopes = match custom_imports {
        None => {
            let interned = vlie_salsa::Name::new(db, SmolStr::new(head.as_str()));
            file_classifier(db, source, interned, head_accepts).is_resolved()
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
            head_accepts,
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
        owner = declared_class_visible(db, view, site, owner, segment.as_str())?;
        chain.push((offset + 1, owner));
    }
    Some(QualifiedLookup {
        lookup: declared_classifier_visible(db, view, site, owner, name, None)?,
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
        site.accepts,
    ) {
        return QualifiedLookup::simple(found);
    }

    for (split, (head, rest)) in (0..qualifier.len())
        .rev()
        .filter_map(|split| Some((split, qualifier[split..].split_first()?)))
    {
        let package = dotted(&qualifier[..split]);
        let Some(top) = qualifier_class(db, view, site.from, &package, head.as_str(), site.accepts)
        else {
            continue;
        };
        let head = ClassifierLookup::Class {
            type_id: top,
            via_enclosing: None,
        };
        if let Some(mut found) = member_path(db, view, site, head, rest, name.as_str()) {
            for (segment, _) in &mut found.qualifier_classes {
                *segment += split;
            }
            return found;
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
    accepts: Accepts,
) -> ClassifierLookup<'db> {
    let header = file_header(db, file);
    visit_file_scopes(
        db,
        file,
        &header.imports,
        name.text(db).as_str(),
        accepts,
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
/// An import that renames a declaration takes it out of every other scope, and a
/// typealias gives way to the annotation class it repeats
/// ([`drop_repeated_annotations`]).
fn visit_file_scopes<'db, T>(
    db: &'db dyn Db,
    file: SourceFile,
    imports: &[ImportItem],
    name: &str,
    accepts: Accepts,
    mut visit: impl FnMut(&[ClassifierLookup<'db>]) -> Option<T>,
) -> Option<T> {
    let from = file.file_id(db);
    let header = file_header(db, file);
    let view = ClassViewKey::of_file(db, from);
    let renamed_from = |package: &str| renames(imports, package, name);
    let in_package = |package: &str| {
        (!renamed_from(package))
            .then(|| package_classifier(db, view, from, package, name, accepts))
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
                imported_classifier(db, view, from, prefix, declared.as_str(), accepts),
            );
        }
    }
    drop_repeated_annotations(db, name, &mut explicit);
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
    let starred = star_import_candidates(db, file, imports, name, accepts);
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
    accepts: Accepts,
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
                imported_classifier(db, view, from, path, name, accepts),
            );
        }
    }
    drop_repeated_annotations(db, name, &mut starred);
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
    Accepts::ALL_RANKS
        .into_iter()
        .map(|accepts| {
            only_candidate(&star_import_candidates(
                db,
                source,
                &header.imports,
                name,
                accepts,
            ))
        })
        .find(|found| found.is_resolved())
        .unwrap_or(ClassifierLookup::Unresolved)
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
    let nearest = |accepts| {
        visit_file_scopes(db, source, &header.imports, name, accepts, |candidates| {
            Some(values_of(candidates))
        })
    };
    match Accepts::ALL_RANKS.into_iter().find_map(nearest)?.as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

fn cyclic_file_classifier<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _file: SourceFile,
    _name: vlie_salsa::Name<'db>,
    _accepts: Accepts,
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

/// Drop each typealias of one scope that repeats an annotation class beside it
/// ([`REPEATED_ANNOTATIONS`]).
fn drop_repeated_annotations<'db>(
    db: &'db dyn Db,
    name: &str,
    candidates: &mut SmallVec<[ClassifierLookup<'db>; 2]>,
) {
    if candidates.len() < 2 || !REPEATED_ANNOTATIONS.contains(&name) {
        return;
    }
    let of_library = |class: TypeId<'db>| {
        let package = class.fqn(db).package;
        package == "kotlin" || package.starts_with("kotlin.")
    };
    if candidates
        .iter()
        .any(|candidate| candidate.as_class().is_some_and(of_library))
    {
        candidates.retain(|candidate| {
            !matches!(candidate, ClassifierLookup::Alias(TypeAliasLoc::Library { facade, .. })
                if of_library(*facade))
        });
    }
}

/// The classifier `name` that an import of `owner`, a package or a class, brings
/// in. A class gives only those it declares itself.
fn imported_classifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    owner: &[Name],
    name: &str,
    accepts: Accepts,
) -> ClassifierLookup<'db> {
    let site = AccessSite {
        from,
        enclosing: &[],
        in_subclass: false,
        accepts,
    };
    package_classifier(db, view, from, &dotted(owner), name, accepts)
        .or_else(|| {
            let class = declared_class_path(db, view, from, owner, accepts)?;
            declared_classifier_visible(db, view, site, class, name, None)
        })
        .unwrap_or(ClassifierLookup::Unresolved)
}
