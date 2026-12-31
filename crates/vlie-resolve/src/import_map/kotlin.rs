// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin import resolution: named imports, class-member imports, and access checks.

use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_def::{Name, Visibility};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use crate::types::ImportTarget;

use super::java::resolve_nested_type_path;
use super::{ImportAt, dotted, resolve_type_path};

/// Returns true when `type_id` is an `object` or `companion object` declaration
/// in the compilation view of `from`.
pub(super) fn is_object_decl<'db>(db: &'db dyn Db, from: FileId, type_id: TypeId<'db>) -> bool {
    matches!(
        vlie_def::type_decl_from(db, from, type_id).kind(db),
        vlie_def::DeclKind::Object | vlie_def::DeclKind::CompanionObject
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
    vlie_def::type_decl_from(db, from, type_id)
        .members_named_in(db, language, &Name::new(member))
        .iter()
        .map(|m| m.member_index)
        .collect()
}

/// Kotlin operator-convention function names that participate in the
/// operator-renamed-on-import rule ([`DiagnosticKind::KOperatorRenamedOnImport`]).
fn is_operator_name(name: &str) -> bool {
    use crate::ConventionName as C;
    matches!(
        C::from_name(name),
        Some(
            C::Plus
                | C::Minus
                | C::Times
                | C::Div
                | C::Rem
                | C::Mod
                | C::RangeTo
                | C::RangeUntil
                | C::Contains
                | C::Get
                | C::Set
                | C::Invoke
                | C::PlusAssign
                | C::MinusAssign
                | C::TimesAssign
                | C::DivAssign
                | C::RemAssign
                | C::Inc
                | C::Dec
                | C::UnaryPlus
                | C::UnaryMinus
                | C::Not
                | C::CompareTo
                | C::Iterator
                | C::Next
                | C::HasNext
        )
    )
}

/// K03006: `import … op as op2` renames one operator convention to another.
/// This is a purely name-based check, independent of whether the target
/// resolves.
pub(super) fn operator_renamed_on_import(
    path: &[Name],
    alias: Option<&Name>,
    at: ImportAt<'_, '_>,
) -> Option<Diagnostic> {
    let last = path.last().map(|n| n.as_str()).unwrap_or_default();
    let alias = alias?;
    (is_operator_name(last) && is_operator_name(alias.as_str()) && last != alias.as_str())
        .then(|| Diagnostic::new(DiagnosticKind::KOperatorRenamedOnImport, at.span()))
}

/// Dotted package name of `file`, empty when it has none.
fn package_of_file(db: &dyn Db, file: FileId) -> String {
    db.lookup_file(file)
        .and_then(|source| {
            let header = vlie_def::queries::file_header(db, source);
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
pub(super) fn resolve_kotlin_named_import<'db>(
    db: &'db dyn Db,
    path: &[Name],
    key: &SmolStr,
    at: ImportAt<'_, '_>,
    index: &vlie_def::ScopedTypeIndex<'db>,
    explicit: &mut FxHashMap<SmolStr, SmallVec<[ImportTarget<'db>; 1]>>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some((last, owner_path)) = path.split_last() else {
        return;
    };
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
        let tid = vlie_def::classpath_type_id_from(db, from, &owner_package, last)?;
        if vlie_def::classpath_class_unloadable(db, from, tid) {
            diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::KDeserializationError,
                at.span(),
                [SmolStr::new(dotted(path))],
            ));
        } else if let Some(missing_dep) =
            vlie_def::classpath_class_missing_dependency(db, from, tid)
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
    let alias = (type_id.is_none() && path.len() >= 2)
        .then(|| vlie_def::package_type_alias(db, from, &owner_package, last))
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
    let source = if path.len() >= 2 {
        vlie_def::source_package_members(db, from, &owner_package, last)
    } else {
        Vec::new()
    };
    let from_package = package_of_file(db, from);
    // K04002: every declaration the import names is private to another file
    // (REQ-2527), internal to a module this one is no friend of, or a
    // package-private Java class in another package. The import still binds
    // them, so each use reports the same access and navigation keeps the
    // declaration.
    let hidden_by = |visibility, file| match visibility {
        Visibility::Private => {
            (!vlie_salsa::same_declaring_file(db, file, from)).then_some("private")
        }
        Visibility::Internal => {
            (!vlie_salsa::can_read_internal(db, from, file)).then_some("internal")
        }
        Visibility::PackagePrivate
            if db
                .lookup_file(file)
                .is_some_and(|sf| sf.language(db) == Language::Java)
                && owner_package != from_package =>
        {
            Some("package-private")
        }
        _ => None,
    };
    let hidden: Option<(&'static str, SmolStr)> = match type_id.map(|class| (class, class.origin(db)))
    {
        Some((class, DeclOrigin::Source(file))) => {
            hidden_by(vlie_def::type_decl_from(db, from, class).visibility(db), file)
                .map(|word| (word, declaring_file_name(db, file)))
        }
        Some((class, DeclOrigin::Bytecode)) => {
            let view = vlie_def::ClassViewKey::of_file(db, from);
            let decl = vlie_def::type_decl_from(db, from, class);
            vlie_def::declaring_language(db, view, class).and_then(|lang| {
                let owner_display = if owner_package.is_empty() {
                    SmolStr::new(last)
                } else {
                    SmolStr::new(&owner_package)
                };
                match decl.visibility(db) {
                    Visibility::PackagePrivate
                        if lang == Language::Java && owner_package != from_package =>
                    {
                        Some(("package-private", owner_display))
                    }
                    Visibility::Internal if !vlie_def::is_friend_archive(db, view, class) => {
                        Some(("internal", owner_display))
                    }
                    Visibility::Private => Some(("private", owner_display)),
                    _ => None,
                }
            })
        }
        Some(_) => None,
        None if alias.is_some() => None,
        None => source.first().and_then(|first| {
            Some((
                hidden_by(first.visibility, first.file)?,
                declaring_file_name(db, first.file),
            ))
        }),
    };
    let all_source_hidden = source
        .iter()
        .all(|member| hidden_by(member.visibility, member.file).is_some());
    let mut callables: Vec<ImportTarget<'db>> = source
        .into_iter()
        .map(|member| ImportTarget::Member {
            owner: member.facade,
            member_index: member.item_index,
        })
        .collect();
    let mut has_classpath_callable = false;
    if path.len() >= 2 && (callables.is_empty() || (hidden.is_some() && all_source_hidden)) {
        let view = vlie_def::ClassViewKey::of_file(db, from);
        let before = callables.len();
        callables.extend(
            vlie_def::classpath_package_members(db, view, &owner_package, last).map(
                |(owner, member_index)| ImportTarget::Member {
                    owner,
                    member_index,
                },
            ),
        );
        has_classpath_callable = callables.len() > before;
    }
    if let Some((word, owner)) = hidden
        && all_source_hidden
        && !has_classpath_callable
    {
        diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KInvisibleReference,
            at.span(),
            [SmolStr::new(last), SmolStr::new_static(word), owner],
        ));
    }
    let of_package = type_id.is_some() || alias.is_some() || !callables.is_empty();
    if !callables.is_empty() {
        explicit.entry(key.clone()).or_default().extend(callables);
    }
    if of_package {
        return;
    }

    // 3. A name in a class: `import a.b.C.name`.
    let owner = resolve_type_path(db, owner_path, index)
        .or_else(|| resolve_nested_type_path(db, owner_path, from).map(|(owner, _)| owner));
    match owner.map(|owner| class_import(db, owner, from, last)) {
        Some(ClassImport::Found(targets)) => {
            // K04002: the import still binds the members, as for a package's.
            if let Some((word, class)) = hidden_java_statics(db, from, &targets) {
                diagnostics.push(Diagnostic::with_args(
                    DiagnosticKind::KInvisibleReference,
                    at.span(),
                    [SmolStr::new(last), SmolStr::new_static(word), class],
                ));
            }
            bind_kotlin_import(explicit, key, targets, at, diagnostics);
            return;
        }
        // K03003: a function or property of a class that is no object.
        Some(ClassImport::NeedsInstance) => {
            diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::KCannotBeImported,
                at.span(),
                [SmolStr::new(last)],
            ));
            return;
        }
        Some(ClassImport::Absent) | None => {}
    }

    // 4. A bare package: `import a.b.subpackage`.
    if !path.is_empty() && vlie_def::package_exists(db, Language::Kotlin, &dotted(path)) {
        diagnostics.push(Diagnostic::new(
            DiagnosticKind::KPackageCannotBeImported,
            at.span(),
        ));
        return;
    }

    // 5. Nothing resolved.
    diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::KUnresolvedImport,
        at.span(),
        [SmolStr::new(dotted(path))],
    ));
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
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let mut found = Vec::new();
    if let vlie_def::NestedLookup::Declared(nested) =
        crate::resolve_nested_type_in(db, view, owner, name)
    {
        found.push(ImportTarget::Type(nested));
    } else if let Some(alias) = vlie_def::declared_type_alias(db, view, owner, name) {
        found.push(ImportTarget::TypeAlias(alias));
    }
    let is_object = is_object_decl(db, from, owner);
    let inherits = is_object
        || vlie_def::declaring_language(db, view, owner) == Some(vlie_salsa::Language::Java);
    let members: Vec<(TypeId<'db>, u32)> = if inherits {
        // Reading each parameter through its file's import map would make
        // this query depend on itself when two files import from each other.
        crate::resolve::members_over_type_closure_keyed(
            db,
            owner,
            name,
            from,
            false,
            crate::resolve::ParamKeys::Written,
        )
        .into_iter()
        .filter_map(|member| match member {
            crate::types::ResolvedName::Member {
                owner,
                member_index,
            } => Some((owner, member_index)),
            _ => None,
        })
        .collect()
    } else {
        find_members(db, from, owner, name)
            .into_iter()
            .map(|member_index| (owner, member_index))
            .collect()
    };
    let has_member = !members.is_empty();
    found.extend(
        members
            .into_iter()
            .filter(|&(owner, member_index)| {
                // Kotlin named imports from classes bind the static members
                // only, unless the class is an object.
                is_object
                    || crate::resolve::is_static_imported_member(
                        db,
                        from,
                        &crate::ResolvedName::Member {
                            owner,
                            member_index,
                        },
                    )
            })
            .map(|(owner, member_index)| ImportTarget::Member {
                owner,
                member_index,
            }),
    );
    match (found.is_empty(), has_member) {
        (false, _) => ClassImport::Found(found),
        (true, true) => ClassImport::NeedsInstance,
        (true, false) => ClassImport::Absent,
    }
}

/// Why the Kotlin file `from` can import none of `targets`, with the name of
/// the class declaring the first: each is a member of a Java class that is
/// private, or package-private in another package. A protected one imports,
/// since a subclass may use it.
fn hidden_java_statics<'db>(
    db: &'db dyn Db,
    from: FileId,
    targets: &[ImportTarget<'db>],
) -> Option<(&'static str, SmolStr)> {
    let view = vlie_def::ClassViewKey::of_file(db, from);
    let package = package_of_file(db, from);
    let hidden = |target: &ImportTarget<'db>| {
        let &ImportTarget::Member {
            owner,
            member_index,
        } = target
        else {
            return None;
        };
        if vlie_def::declaring_language(db, view, owner) != Some(Language::Java) {
            return None;
        }
        let decl = vlie_def::type_decl_from(db, from, owner);
        let word = match decl.member(db, member_index)?.visibility {
            Visibility::Private => "private",
            // An interface's members are public where they aren't private.
            Visibility::PackagePrivate
                if !decl.kind(db).is_interface_like()
                    && owner.fqn(db).package.as_str() != package.as_str() =>
            {
                "package-private"
            }
            _ => return None,
        };
        let class = owner.fqn(db).class_path.last().cloned().unwrap_or_default();
        Some((word, class))
    };
    let first = hidden(targets.first()?)?;
    targets
        .iter()
        .all(|target| hidden(target).is_some())
        .then_some(first)
}

/// What `name` names after the class name `owner` in the Kotlin file `from`,
/// as an import of it finds it; empty when it takes an instance.
pub(crate) fn members_through_class<'db>(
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
