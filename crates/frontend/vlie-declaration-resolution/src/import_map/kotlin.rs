// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin import resolution: named imports, class-member imports, and access checks.

use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_types::MemberDeclKind;
use vlie_declarations_kotlin::TypeAliasLoc;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{Modifiers, Name, PackageName, Visibility};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use crate::types::{ImportTarget, StarImport, StarImportSource};

use super::{ImportAt, dotted, resolve_type_path};

/// Returns true when `type_id` is an `object` or `companion object` declaration
/// in the compilation view of `from`.
pub(super) fn is_object_decl<'db>(db: &'db dyn Db, from: FileId, type_id: TypeId<'db>) -> bool {
    matches!(
        vlie_declaration_index::type_decl_from(db, from, type_id).kind(db),
        vlie_declaration_types::DeclKind::Object
            | vlie_declaration_types::DeclKind::CompanionObject
    )
}

/// Every member of `type_id` named `member`, in declaration order.
///
/// An overload set is one importable name, so a named import has to carry all
/// of them or overload resolution has nothing to choose between.
///
/// Returns each match's own `member_index` (its raw position among the owner's
/// declared members) rather than its position in `members()`'s returned list —
/// the two diverge whenever a nested type or type alias precedes the match,
/// since `members()` omits those kinds.
fn find_members<'db>(
    db: &'db dyn Db,
    from: FileId,
    type_id: TypeId<'db>,
    member: &str,
) -> Vec<u32> {
    let language = db
        .lookup_file(from)
        .map_or(Language::Java, |file| file.language(db));
    vlie_declaration_index::type_decl_from(db, from, type_id)
        .members_named_in(db, language, &Name::new(member))
        .iter()
        .map(|m| m.member_index)
        .collect()
}

/// Whether Kotlin calls a function `name` by convention
/// (`OperatorConventions.isConventionName`). `mod` and `modAssign` no longer
/// are such names, and `of` is the one of collection literals. `==` calls
/// `equals`.
fn is_operator_name(name: &str) -> bool {
    use crate::ConventionName as C;
    matches!(name, "equals" | "of")
        || crate::is_component_name(name)
        || C::from_name(name).is_some_and(|name| !matches!(name, C::Mod | C::ModAssign))
}

/// K03006 for an import that gives an operator function the name `alias` of
/// another operator, so that neither operator calls it.
///
/// `targets` are what the import binds, and `class` the class they come
/// through, if any: kotlinc asks a class only for the functions that an object
/// declares itself.
pub(super) fn operator_renamed_on_import<'db>(
    db: &'db dyn Db,
    from: FileId,
    alias: &Name,
    class: Option<TypeId<'db>>,
    targets: &[ImportTarget<'db>],
    at: ImportAt<'_, '_>,
) -> Option<Diagnostic> {
    if !is_operator_name(alias.as_str()) || class.is_some_and(|c| !is_object_decl(db, from, c)) {
        return None;
    }
    let renamed = targets.iter().any(|target| {
        let &ImportTarget::Member {
            owner,
            member_index,
        } = target
        else {
            return false;
        };
        class.is_none_or(|class| class == owner)
            && vlie_declaration_index::type_decl_from(db, from, owner)
                .member(db, member_index)
                .is_some_and(|member| {
                    member.modifiers.contains(Modifiers::OPERATOR)
                        && member.name.as_str() != alias.as_str()
                })
    });
    renamed.then(|| Diagnostic::new(DiagnosticKind::KOperatorRenamedOnImport, at.span()))
}

/// Dotted package name of `file`, empty when it has none.
fn package_of_file(db: &dyn Db, file: FileId) -> String {
    db.lookup_file(file)
        .and_then(|source| {
            let header = vlie_item_tree::queries::file_header(db, source);
            header.package.as_ref().map(|p| dotted(p.segments()))
        })
        .unwrap_or_default()
}

/// Resolve a Kotlin explicit import (`import a.b.C`, `import a.b.C as D`,
/// `import a.b.member`, `import a.b.op as op2`) and record its diagnostics.
///
/// A name brings in everything it names: the class and the functions of the
/// package that share it, as `kotlinx.coroutines.Job` is both an interface
/// and the function that makes one, or the nested class and the members of
/// the class the path goes through.
///
/// Emits a resolved type/member (with a [`DiagnosticKind::KConflictingImport`]
/// check), or one of [`DiagnosticKind::KCannotBeImported`],
/// [`DiagnosticKind::KPackageCannotBeImported`],
/// [`DiagnosticKind::KUnresolvedImport`].
///
/// The answer is the class whose member the import names, if it names one.
pub(super) fn resolve_kotlin_named_import<'db>(
    db: &'db dyn Db,
    path: &[Name],
    key: &SmolStr,
    at: ImportAt<'_, '_>,
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
    explicit: &mut FxHashMap<SmolStr, SmallVec<[ImportTarget<'db>; 1]>>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<TypeId<'db>> {
    let (last, owner_path) = path.split_last()?;
    let last = last.as_str();
    let from = index.from();

    // 1. A whole type: `import a.b.C`.
    let owner_package = dotted(owner_path);
    let source_matches = index.lookup(&owner_package, last);
    if source_matches.len() >= 2 {
        // K03007: more than one source type shares this package and simple
        // name. Kotlin has no cross-file duplicate-classifier check (unlike
        // Java's `DuplicateClass`), so this is the only place the condition
        // is ever flagged. Still bind to the first match for recovery.
        diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KAmbiguousImport,
            at.span(),
            [SmolStr::new(dotted(path))],
        ));
    }
    let type_id = source_matches.first().copied().or_else(|| {
        // Not a source type — try the classpath. K06013/K06014: the class
        // is indexed there but either its own bytes fail to load, or its
        // declared superclass/interface is itself missing. A named import
        // forces the load, so check here; still bind the type for recovery.
        let tid = vlie_declaration_index::classpath_type_id_from(db, from, &owner_package, last)?;
        if vlie_declaration_index::classpath_class_unloadable(db, from, tid) {
            diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::KDeserializationError,
                at.span(),
                [SmolStr::new(dotted(path))],
            ));
        } else if let Some(missing_dep) =
            vlie_declaration_index::classpath_class_missing_dependency(db, from, tid)
        {
            diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::KMissingDependencyClass,
                at.span(),
                [missing_dep, SmolStr::new(dotted(path))],
            ));
        }
        Some(tid)
    });
    if let Some(type_id) = type_id {
        bind_kotlin_import(
            explicit,
            key,
            vec![ImportTarget::Type(type_id)],
            at,
            diagnostics,
        );
    }
    let alias = type_id
        .is_none()
        .then(|| vlie_declarations_kotlin::imported_type_alias(db, from, &owner_package, last))
        .flatten();
    if let Some(alias) = alias {
        bind_kotlin_import(
            explicit,
            key,
            vec![ImportTarget::TypeAlias(alias)],
            at,
            diagnostics,
        );
    }

    // 2. The top-level functions and properties of the package. A class file
    // holds them in a facade class Kotlin source never names, so they take a
    // lookup by package (`classpath_package_members`), as do the ones in
    // Kotlin source, members of their file's facade (ADR-0453). A file
    // imports only what its compilation sees: a common source set can't
    // import what only a source set refining it declares.
    let source = vlie_declaration_index::source_package_members(db, from, &owner_package, last);
    let from_package = package_of_file(db, from);
    // K04002: every declaration the import names is private to another file
    // (REQ-2527), internal to a module this one is no friend of, or a
    // package-private Java class in another package. The import still binds
    // them, so each use reports the same access and navigation keeps the
    // declaration.
    let hidden: Option<Hidden> = match type_id {
        Some(class) => hidden_class(db, from, &from_package, class),
        None if alias.is_some() => None,
        None => source.first().and_then(|first| {
            (!crate::resolve::is_visible(
                db,
                first.visibility,
                first.file,
                &owner_package,
                from,
                &from_package,
            ))
            .then(|| Hidden::new(last, first.visibility, declaring_file_name(db, first.file)))
        }),
    };
    let all_source_hidden = source.iter().all(|member| {
        !crate::resolve::is_visible(
            db,
            member.visibility,
            member.file,
            &owner_package,
            from,
            &from_package,
        )
    });
    let mut callables: Vec<ImportTarget<'db>> = source
        .into_iter()
        .map(|member| ImportTarget::Member {
            owner: member.facade,
            member_index: member.item_index,
        })
        .collect();
    let mut has_classpath_callable = false;
    if callables.is_empty() || (hidden.is_some() && all_source_hidden) {
        let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
        let before = callables.len();
        callables.extend(
            vlie_declaration_index::classpath_package_members(db, view, &owner_package, last).map(
                |(owner, member_index)| ImportTarget::Member {
                    owner,
                    member_index,
                },
            ),
        );
        has_classpath_callable = callables.len() > before;
    }
    if let Some(hidden) = hidden
        && all_source_hidden
        && !has_classpath_callable
    {
        diagnostics.push(hidden.diagnostic(at));
    }
    let of_package = type_id.is_some() || alias.is_some() || !callables.is_empty();
    if !callables.is_empty() {
        explicit.entry(key.clone()).or_default().extend(callables);
    }
    if of_package {
        return None;
    }

    // 3. A name in a class: `import a.b.C.name`.
    if let Some(owner) = class_at(db, owner_path, index) {
        let class = owner.class;
        // K04002: a class of the path that the file can't use, and the
        // members when it can use none of them. The import still binds them,
        // as it does a package's.
        diagnostics.extend(
            owner
                .hidden(db, from, &from_package)
                .into_iter()
                .map(|hidden| hidden.diagnostic(at)),
        );
        match class_import(db, class, from, last) {
            ClassImport::Found(mut targets) => {
                if let Some(hidden) = hidden_members(db, from, &from_package, last, &targets) {
                    diagnostics.push(hidden.diagnostic(at));
                }
                // kotlinc finds a nested class under the name of its class
                // only, so one named through a typealias isn't bound, which
                // each use reports.
                if owner.alias.is_some() {
                    targets.retain(|target| matches!(target, ImportTarget::Member { .. }));
                }
                bind_kotlin_import(explicit, key, targets, at, diagnostics);
                return Some(class);
            }
            // K03003: a function or property of a class that is no object.
            ClassImport::NeedsInstance => {
                diagnostics.push(Diagnostic::with_args(
                    DiagnosticKind::KCannotBeImported,
                    at.span(),
                    [SmolStr::new(last)],
                ));
                return None;
            }
            ClassImport::Absent => {}
        }
    }

    // 4. A bare package: `import a.b.subpackage`.
    if vlie_declaration_index::package_exists(db, Language::Kotlin, &dotted(path)) {
        diagnostics.push(Diagnostic::new(
            DiagnosticKind::KPackageCannotBeImported,
            at.span(),
        ));
        return None;
    }

    // 5. Nothing resolved.
    diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::KUnresolvedImport,
        at.span(),
        [SmolStr::new(dotted(path))],
    ));
    None
}

/// The class the qualified name `path` names in an import of a Kotlin file.
pub(super) struct NamedClass<'db> {
    pub(super) class: TypeId<'db>,
    /// The typealias that stands for the class, when the path names one.
    alias: Option<TypeAliasLoc<'db>>,
}

/// The class `path` names in an import of the Kotlin file `index` reads for: a
/// top-level class or typealias of a package, or a nested class of one. A
/// class doesn't give the nested classes it inherits, nor does a typealias
/// give its class's.
pub(super) fn class_at<'db>(
    db: &'db dyn Db,
    path: &[Name],
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
) -> Option<NamedClass<'db>> {
    let (last, package) = path.split_last()?;
    if let Some(class) = resolve_type_path(db, path, index) {
        return Some(NamedClass { class, alias: None });
    }
    let from = index.from();
    let alias =
        vlie_declarations_kotlin::imported_type_alias(db, from, &dotted(package), last.as_str());
    if let Some(alias) = alias {
        let expanded = vlie_declarations_kotlin::expanded_alias_decl(db, from, alias)?;
        return match *expanded.body {
            vlie_declarations_kotlin::ExpandedAliasType::Class { type_id, .. } => {
                Some(NamedClass {
                    class: type_id,
                    alias: Some(alias),
                })
            }
            _ => None,
        };
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    (0..path.len() - 1).find_map(|split| {
        let top = resolve_type_path(db, &path[..=split], index)?;
        let class = path[split + 1..].iter().try_fold(top, |owner, name| {
            vlie_declaration_index::declared_nested_type_id_in(db, view, owner, name.as_str())
        })?;
        Some(NamedClass { class, alias: None })
    })
}

impl<'db> NamedClass<'db> {
    /// Each declaration the name goes through that `from` can't use: the
    /// typealias, the class and the classes around it.
    fn hidden(&self, db: &'db dyn Db, from: FileId, from_package: &str) -> Vec<Hidden> {
        let classes = std::iter::successors(Some(self.class), |&class| {
            vlie_declaration_index::enclosing_class_type_id(db, class)
        });
        self.alias
            .and_then(|alias| hidden_alias(db, from, alias))
            .into_iter()
            .chain(classes.filter_map(|class| hidden_class(db, from, from_package, class)))
            .collect()
    }
}

/// The on-demand import of `path` in a Kotlin file, with a diagnostic for what
/// is wrong with it.
///
/// A package comes before a class of the same dotted name, except that an
/// object is refused first: K03004, because a singleton's members must be
/// imported one by one. So is an enum entry. K04002 tells of a class that the
/// file can't use, and the classes around it count no more than in kotlinc.
/// Nothing known stands for a package without declarations.
pub(super) fn star_import<'db>(
    db: &'db dyn Db,
    path: &[Name],
    at: ImportAt<'_, '_>,
    index: &vlie_declaration_index::ScopedTypeIndex<'db>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<StarImport<'db>> {
    let from = index.from();
    let (last, owner_path) = path.split_last()?;
    let singleton = |name: SmolStr| {
        Diagnostic::with_args(
            DiagnosticKind::KCannotAllUnderImportFromSingleton,
            at.span(),
            [name],
        )
    };
    let named = class_at(db, path, index);
    let is_object = named
        .as_ref()
        .is_some_and(|named| is_object_decl(db, from, named.class));
    let package_exists =
        || vlie_declaration_index::package_exists(db, Language::Kotlin, &dotted(path));
    if let Some(named) = named
        && (is_object || !package_exists())
    {
        if is_object {
            diagnostics.push(singleton(simple_name(db, named.class)));
        }
        let hidden = match named.alias {
            Some(alias) => hidden_alias(db, from, alias),
            None => hidden_class(db, from, &package_of_file(db, from), named.class),
        };
        diagnostics.extend(hidden.map(|hidden| hidden.diagnostic(at)));
        let source = match named.alias {
            Some(_) => StarImportSource::Alias(named.class),
            None => StarImportSource::Type(named.class),
        };
        return (!is_object).then_some(StarImport { source });
    }
    let is_entry = || {
        class_at(db, owner_path, index).is_some_and(|owner| {
            let decl = vlie_declaration_index::type_decl_from(db, from, owner.class);
            find_members(db, from, owner.class, last.as_str())
                .into_iter()
                .filter_map(|member| decl.member(db, member))
                .any(|member| matches!(member.kind, MemberDeclKind::EnumConstant))
        })
    };
    if !package_exists() && is_entry() {
        diagnostics.push(singleton(SmolStr::new(last.as_str())));
        return None;
    }
    Some(StarImport {
        source: StarImportSource::Package(PackageName(path.iter().cloned().collect())),
    })
}

/// A declaration an import names that the importing Kotlin file can't use.
struct Hidden {
    name: SmolStr,
    access: &'static str,
    /// The file, package or class that the access is limited to.
    scope: SmolStr,
}

impl Hidden {
    fn new(name: &str, visibility: Visibility, scope: SmolStr) -> Self {
        let access = match visibility {
            Visibility::Private => "private",
            Visibility::Internal => "internal",
            Visibility::PackagePrivate => "package-private",
            Visibility::Protected => "protected",
            Visibility::Public => "public",
        };
        Self {
            name: SmolStr::new(name),
            access,
            scope,
        }
    }

    /// K04002 for the declaration.
    fn diagnostic(self, at: ImportAt<'_, '_>) -> Diagnostic {
        Diagnostic::with_args(
            DiagnosticKind::KInvisibleReference,
            at.span(),
            [self.name, SmolStr::new_static(self.access), self.scope],
        )
    }
}

fn simple_name(db: &dyn Db, class: TypeId<'_>) -> SmolStr {
    class.fqn(db).class_path.last().cloned().unwrap_or_default()
}

/// `class` when the Kotlin file `from` can't use it. The classes around it
/// don't count.
fn hidden_class<'db>(
    db: &'db dyn Db,
    from: FileId,
    from_package: &str,
    class: TypeId<'db>,
) -> Option<Hidden> {
    let visibility = vlie_declaration_index::type_decl_from(db, from, class).visibility(db);
    let enclosing = vlie_declaration_index::enclosing_class_type_id(db, class);
    // A member of an interface is public where it isn't private (JLS 9.5).
    let in_interface = enclosing.is_some_and(|outer| {
        vlie_declaration_index::type_decl_from(db, from, outer)
            .kind(db)
            .is_interface_like()
    });
    if visibility == Visibility::PackagePrivate && in_interface
        || crate::resolve::visible_by_origin(db, class, visibility, from, from_package)
    {
        return None;
    }
    let name = simple_name(db, class);
    let scope = match (enclosing, class.origin(db)) {
        (Some(outer), _) => simple_name(db, outer),
        (None, DeclOrigin::Source(file)) => declaring_file_name(db, file),
        (None, _) => match class.fqn(db).package {
            package if package.is_empty() => name.clone(),
            package => package,
        },
    };
    Some(Hidden::new(&name, visibility, scope))
}

/// The typealias `alias` when the Kotlin file `from` can't use it.
fn hidden_alias<'db>(db: &'db dyn Db, from: FileId, alias: TypeAliasLoc<'db>) -> Option<Hidden> {
    let visibility = vlie_declarations_kotlin::type_alias_decl(db, from, alias)?.visibility;
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let name = vlie_declarations_kotlin::type_alias_name(db, view, alias)?;
    let (visible, scope) = match alias {
        TypeAliasLoc::Source { file, .. } => (
            crate::resolve::is_visible(db, visibility, file, "", from, ""),
            declaring_file_name(db, file),
        ),
        TypeAliasLoc::Member { owner, .. } | TypeAliasLoc::Library { facade: owner, .. } => (
            crate::resolve::visible_by_origin(db, owner, visibility, from, ""),
            owner.fqn(db).package,
        ),
    };
    (!visible).then(|| Hidden::new(&name, visibility, scope))
}

/// Bind the name `key` to `targets`, one Kotlin import's, in addition to what
/// the imports before it bind to it. K03005 when it conflicts with one of
/// them ([`names_another_classifier`]).
fn bind_kotlin_import<'db>(
    explicit: &mut FxHashMap<SmolStr, SmallVec<[ImportTarget<'db>; 1]>>,
    key: &SmolStr,
    targets: Vec<ImportTarget<'db>>,
    at: ImportAt<'_, '_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if targets.is_empty() {
        return;
    }
    let bound = explicit.entry(key.clone()).or_default();
    if targets
        .iter()
        .any(|target| names_another_classifier(bound, target))
    {
        diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KConflictingImport,
            at.span(),
            [key.clone()],
        ));
    }
    bound.extend(targets);
}

/// Whether `target` is a class or typealias and `bound`, what other Kotlin
/// imports of its name bind, has a different one, so that the imports conflict.
pub(super) fn names_another_classifier<'db>(
    bound: &[ImportTarget<'db>],
    target: &ImportTarget<'db>,
) -> bool {
    let is_classifier = |target: &ImportTarget<'db>| {
        matches!(target, ImportTarget::Type(_) | ImportTarget::TypeAlias(_))
    };
    is_classifier(target)
        && bound
            .iter()
            .any(|other| is_classifier(other) && other != target)
}

/// What `import a.b.C.name` finds in the class `C`.
enum ClassImport<'db> {
    /// The class declares nothing of the name.
    Absent,
    /// It declares only functions and properties of the name, which take an
    /// instance.
    NeedsInstance,
    Found(Vec<ImportTarget<'db>>),
}

/// What an import of `name` from the class `owner` brings into the file
/// `from`. A nested class and an enum entry come from any class, a static
/// member from a Java class, and a function or property only from an object,
/// which has the one instance it can be called on. An object and a Java class
/// also give what they inherit, which for a Java class leaves out an
/// interface's static methods (JLS 8.4.8). A Kotlin class gives only the
/// static members it declares.
///
/// Every overload is imported, since overload resolution chooses among them:
/// `org.mockito.Mockito.mock` has eight.
fn class_import<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    from: FileId,
    name: &str,
) -> ClassImport<'db> {
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let mut found = Vec::new();
    if let vlie_declaration_index::NestedLookup::Declared(nested) =
        crate::resolve_nested_type_in(db, view, owner, name)
    {
        found.push(ImportTarget::Type(nested));
    } else if let Some(alias) = vlie_declarations_kotlin::declared_type_alias(db, view, owner, name)
    {
        found.push(ImportTarget::TypeAlias(alias));
    }
    let is_object = is_object_decl(db, from, owner);
    let gives_inherited = is_object
        || vlie_declaration_index::declaring_language(db, view, owner)
            == Some(vlie_salsa::Language::Java);
    // Reading each parameter through its file's import map would make this
    // query depend on itself when two files import from each other.
    let members = crate::resolve::members_over_type_closure_keyed(
        db,
        owner,
        name,
        from,
        false,
        crate::resolve::ParamKeys::Written,
    );
    let mut has_instance_member = false;
    for member in members {
        let crate::ResolvedName::Member {
            owner: declaring,
            member_index,
        } = member
        else {
            continue;
        };
        // Kotlin named imports from classes bind the static members only,
        // unless the class is an object.
        if !is_object && !crate::resolve::is_static_imported_member(db, from, &member) {
            has_instance_member = true;
        } else if gives_inherited || declaring == owner {
            found.push(ImportTarget::Member {
                owner: declaring,
                member_index,
            });
        }
    }
    match (found.is_empty(), has_instance_member) {
        (false, _) => ClassImport::Found(found),
        (true, true) => ClassImport::NeedsInstance,
        (true, false) => ClassImport::Absent,
    }
}

/// The first of the functions and properties `name` among `targets`, a class's
/// members, when the Kotlin file `from` can use none of them. A protected one
/// imports, since a subclass may use it, and a nested class is asked for its
/// access only at a use.
fn hidden_members<'db>(
    db: &'db dyn Db,
    from: FileId,
    from_package: &str,
    name: &str,
    targets: &[ImportTarget<'db>],
) -> Option<Hidden> {
    let mut first = None;
    for target in targets {
        let &ImportTarget::Member {
            owner,
            member_index,
        } = target
        else {
            continue;
        };
        let decl = vlie_declaration_index::type_decl_from(db, from, owner);
        let visibility = decl.member(db, member_index)?.visibility;
        // An interface's members are public where they aren't private.
        if visibility == Visibility::PackagePrivate && decl.kind(db).is_interface_like()
            || crate::resolve::visible_by_origin(db, owner, visibility, from, from_package)
        {
            return None;
        }
        first.get_or_insert((visibility, owner));
    }
    first.map(|(visibility, owner)| Hidden::new(name, visibility, simple_name(db, owner)))
}

/// What `name` names after the class name `owner` in the Kotlin file `from`,
/// as an import of it finds it; empty when it takes an instance.
pub fn members_through_class<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    from: FileId,
    name: &str,
) -> Vec<ImportTarget<'db>> {
    match class_import(db, owner, from, name) {
        ClassImport::Found(targets) => targets,
        ClassImport::NeedsInstance | ClassImport::Absent => Vec::new(),
    }
}

/// The name of `file` as Kotlin's access diagnostics name a file, the last
/// segment of its path, such as `One.kt`.
pub fn declaring_file_name(db: &dyn Db, file: FileId) -> SmolStr {
    db.lookup_file(file)
        .map(|source| {
            let path = source.path(db);
            SmolStr::new(path.rsplit(['/', '\\']).next().unwrap_or(path.as_str()))
        })
        .unwrap_or_default()
}
