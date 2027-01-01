// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Find references (SPC-0290): every place the workspace names a symbol.
//!
//! Each file's references come from what the analysis already resolved:
//! inference's resolution of every call, path, field access and method
//! reference in a body, and the type each type reference and import names.
//! [`file_references`] indexes them by symbol once per file revision. A
//! search reads it only in the files its visibility allows and whose
//! identifiers contain the symbol's name (REQ-7431), so every result is a
//! resolution, never a text match alone (REQ-7433).

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::DefKind;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId, VlieDatabase};

use crate::navigation::def_target;
use crate::spelling::Spellings;

mod timing;
mod visibility;

pub use timing::SearchWork;

pub use visibility::candidate_files;
pub use vlie_analysis::references::ArchivedReferenceKind;
#[cfg(test)]
pub use vlie_analysis::references::CONTEXT_BODIES;
pub use vlie_analysis::references::file_references_with_contexts;
pub use vlie_analysis::references::{
    FileReferences, ReferenceKind, UsageContext, ValueNullness, file_references,
};

/// One place that names a symbol.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reference {
    /// The file that holds it.
    pub file: FileId,
    /// The name as the file spells it, or the operator that calls the symbol.
    pub range: TextRange,
    /// How it uses the symbol.
    pub kind: ReferenceKind,
}

/// Whether `file` may spell one of `names`, by its word filter, which never
/// omits a name the file spells (REQ-7431).
pub fn may_spell(db: &dyn Db, file: SourceFile, names: &[SmolStr]) -> bool {
    vlie_source_index::word_filter::may_spell(db, file, names)
}

/// The name that a declaration contributes to references and highlights.
/// Kotlin constructors are spelled with the class name at their call sites;
/// their contextual declaration keyword is only a navigation anchor.
pub fn reference_declaration(
    db: &dyn Db,
    symbol: &DefKind<'_>,
) -> Option<crate::navigation::NavTarget> {
    if let DefKind::Constructor(member) = symbol
        && let DeclOrigin::Source(file) = member.owner.origin(db)
        && db
            .lookup_file(file)
            .is_some_and(|source| source.language(db).is_kotlin())
    {
        return def_target(db, &DefKind::Type(member.owner));
    }
    def_target(db, symbol)
}

/// Constructor uses also name a source class at its construction sites.
/// They share the identifier that declares the class.
pub fn class_constructors<'db>(db: &'db dyn Db, symbol: &DefKind<'db>) -> Vec<DefKind<'db>> {
    let DefKind::Type(owner) = *symbol else {
        return Vec::new();
    };
    if !matches!(owner.origin(db), DeclOrigin::Source(_)) {
        return Vec::new();
    }
    vlie_declaration_index::type_decl(db, owner)
        .members(db)
        .iter()
        .filter(|member| {
            matches!(
                member.kind,
                vlie_declaration_types::MemberDeclKind::Constructor { .. }
            )
        })
        .map(|member| {
            DefKind::Constructor(vlie_hir_queries::MemberId::new(owner, member.member_index))
        })
        .collect()
}

/// The references to `symbol` across the workspace, and its declaration
/// when `include_declaration` asks for it, in file and then source order.
///
/// A method or property's references include those to its entire override
/// family (REQ-8604), including the other members of the family.
pub fn find_references(
    db: &VlieDatabase,
    symbol: &DefKind<'_>,
    include_declaration: bool,
) -> Vec<Reference> {
    find_references_in(db, ClassViewKey::POOL, symbol, include_declaration)
}

/// Find references to a symbol supplied by the specified class view.
pub fn find_references_in<'db>(
    db: &'db VlieDatabase,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    include_declaration: bool,
) -> Vec<Reference> {
    let mut references = Vec::new();
    let symbols = std::slice::from_ref(symbol);
    find_references_by_file_in(db, view, symbols, include_declaration, &mut |batch| {
        references.extend_from_slice(batch);
    });
    references
}

/// The references to every one of `symbols`, those one name denotes in the
/// class view of its reader ([`crate::symbols_at`]), one file at a time:
/// `found` takes each file's references, in source order and each once, as
/// soon as that file is read, so a caller can report the first results before
/// the last file is searched. The batches together are
/// [`find_references_in`]'s answer, in its order.
pub fn find_references_by_file_in<'db>(
    db: &'db VlieDatabase,
    view: ClassViewKey<'db>,
    symbols: &[DefKind<'db>],
    include_declaration: bool,
    found: &mut dyn FnMut(&[Reference]),
) {
    if !crate::semantic(db) {
        return;
    }
    let mut references = Vec::new();
    find_references_with_members_in(db, view, symbols, include_declaration, &mut |batch| {
        references.clear();
        references.extend(batch.iter().map(|(reference, _)| reference.clone()));
        found(&references);
    });
}

/// A reference paired with the declaration it names.
pub type ResolvedReference<'db> = (Reference, DefKind<'db>);

/// The same streaming reference search, retaining the member each hit
/// names so rename can use its declaration's spelling without resolving
/// the source token a second time.
pub fn find_references_with_members<'db>(
    db: &'db VlieDatabase,
    symbols: &[DefKind<'db>],
    include_declaration: bool,
    found: &mut dyn FnMut(&[ResolvedReference<'db>]),
) {
    if crate::semantic(db) {
        find_references_with_members_in(
            db,
            ClassViewKey::POOL,
            symbols,
            include_declaration,
            found,
        );
    }
}

/// Retain references in every compilation context for a source edit whose
/// semantic actions must be collected before projecting to physical text.
pub fn find_references_in_views<'db>(
    db: &'db VlieDatabase,
    symbol: &DefKind<'db>,
) -> Vec<Reference> {
    let mut references = Vec::new();
    if crate::semantic(db) {
        search_references_in(
            db,
            ClassViewKey::POOL,
            std::slice::from_ref(symbol),
            false,
            &mut |_, batch| references.extend(batch.iter().map(|(reference, _)| reference.clone())),
        );
    }
    references
}

/// Project the search onto physical references for ordinary delivery.
pub fn find_references_with_members_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbols: &[DefKind<'db>],
    include_declaration: bool,
    found: &mut dyn FnMut(&[ResolvedReference<'db>]),
) {
    // When two compilation views report one physical reference, ordinary
    // reference delivery keeps the first view.
    let mut seen: FxHashSet<(SmolStr, TextRange, ReferenceKind)> = FxHashSet::default();
    search_references_in(
        db,
        view,
        symbols,
        include_declaration,
        &mut |source, batch| {
            let path = source.path(db);
            batch.retain(|(r, _)| seen.insert((path.clone(), r.range, r.kind)));
            if !batch.is_empty() {
                found(batch);
            }
        },
    );
}

/// Confirm and deduplicate references within each compilation view. The
/// consumer projects the batch to its own identity before delivery.
fn search_references_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbols: &[DefKind<'db>],
    include_declaration: bool,
    found: &mut dyn FnMut(SourceFile, &mut Vec<ResolvedReference<'db>>),
) {
    let mut work = SearchWork::new();
    let started = work.start();
    let named = || {
        symbols
            .iter()
            .filter(|symbol| Spellings::of_in(db, view, symbol).is_some())
    };
    let declarations: Vec<ResolvedReference<'db>> = named()
        .filter(|_| include_declaration)
        .filter_map(|symbol| {
            let target = reference_declaration(db, symbol)?;
            let declaration = Reference {
                file: target.file,
                range: target.focus_range,
                kind: ReferenceKind::Declaration,
            };
            Some((declaration, *symbol))
        })
        .collect();
    // Each member of the family is searched in the files its visibility
    // allows, read from the usage index, which a warm start answers with no
    // inference, or for a local, which has no key, from the file's own
    // references. Each member is spelled its own way: a Kotlin override of
    // a Java getter is read as a property. A Kotlin property that overrides
    // both accessors of a Java property is in the family of each, and is
    // searched once.
    let mut searches = Vec::new();
    let mut searched = FxHashSet::default();
    let members = named().flat_map(|symbol| {
        let constructors = class_constructors(db, symbol).into_iter();
        reference_family(db, view, symbol)
            .members
            .into_iter()
            .chain(constructors.map(|member| (view, member)))
    });
    for (member_view, member) in members {
        let id = crate::symbol::SymbolId::of_in(db, member_view, &member);
        // Source properties sharing a name need semantic identity to distinguish receivers.
        let key = match member {
            DefKind::Property(m)
                if !matches!(m.owner.origin(db), DeclOrigin::Bytecode)
                    && crate::navigation::def_name(db, member_view, &member).is_some_and(
                        |name| {
                            crate::navigation::type_decl(db, member_view, m.owner)
                                .members_by_name(db, &vlie_item_tree::Name::new(name.as_str()))
                                .iter()
                                .filter(|d| {
                                    matches!(
                                        d.kind,
                                        vlie_declaration_types::MemberDeclKind::Property { .. }
                                    )
                                })
                                .count()
                                > 1
                        },
                    ) =>
            {
                None
            }
            _ => id.as_ref().map(crate::symbol::SymbolId::index_key),
        };
        let mut names = Spellings::of_in(db, member_view, &member)
            .map(|spellings| spellings.names())
            .unwrap_or_default();
        if let Some(name) = id
            .as_ref()
            .and_then(|id| id.usage.as_ref())
            .and_then(|usage| usage.split_once('#'))
            .and_then(|(_, member)| member.split_once(':'))
            .map(|(name, _)| SmolStr::new(name))
            && !names.contains(&name)
        {
            names.push(name);
        }
        let library = key.is_some()
            && vlie_analysis_symbols::symbol::owner_of(&member)
                .is_some_and(|owner| matches!(owner.origin(db), DeclOrigin::Bytecode));
        // One usage key is one library member, whichever copy it was read in.
        let declared = (!library).then_some(member);
        if searched.insert((declared, key.clone(), names.clone())) {
            searches.push((member, key, names));
        }
    }
    let mut files: Vec<(FileId, usize)> = searches
        .iter()
        .enumerate()
        .flat_map(|(at, (member, _, _))| {
            candidate_files(db, member)
                .into_iter()
                .map(move |file| (file, at))
        })
        .collect();
    files.extend(declarations.iter().map(|(d, _)| (d.file, usize::MAX)));
    files.sort_unstable();
    files.dedup();
    work.candidate += SearchWork::elapsed(started);
    let mut seen = FxHashSet::default();
    let mut batch = Vec::new();
    for group in files.chunk_by(|a, b| a.0 == b.0) {
        db.unwind_if_revision_cancelled();
        let file = group[0].0;
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        batch.clear();
        batch.extend(declarations.iter().filter(|(d, _)| d.file == file).cloned());
        for &(_, at) in group {
            let Some((member, key, names)) = searches.get(at) else {
                continue;
            };
            let started = work.start();
            work.candidates += 1;
            let spellable = may_spell(db, source, names);
            work.candidate += SearchWork::elapsed(started);
            if !spellable {
                continue;
            }
            // Class references include constructor call sites as type uses,
            // including the type references Java creations already index.
            let of_class = matches!(member, DefKind::Constructor(constructor)
                if symbols.contains(&DefKind::Type(constructor.owner)));
            let reference_kind = |kind| {
                if of_class {
                    ReferenceKind::TypeRef
                } else {
                    kind
                }
            };
            match key {
                Some(key) => {
                    crate::usages::for_key(db, source, key, &mut work, |range, kind| {
                        batch.push((
                            Reference {
                                file,
                                range,
                                kind: reference_kind(kind),
                            },
                            *member,
                        ));
                    });
                }
                None => {
                    let started = work.start();
                    work.resolved += 1;
                    let index = file_references(db, source);
                    batch.extend(
                        index
                            .of(member)
                            .iter()
                            .filter(|(_, kind)| {
                                include_declaration || *kind != ReferenceKind::Declaration
                            })
                            .map(|&(range, kind)| {
                                (
                                    Reference {
                                        file,
                                        range,
                                        kind: reference_kind(kind),
                                    },
                                    *member,
                                )
                            }),
                    );
                    work.resolution += SearchWork::elapsed(started);
                }
            }
        }
        let started = work.start();
        batch.sort_by_key(|(r, _)| (r.range.start(), r.range.end(), r.kind as u8));
        seen.clear();
        batch.retain(|(r, _)| seen.insert((r.range, r.kind)));
        if !batch.is_empty() {
            found(source, &mut batch);
            work.results += batch.len();
        }
        work.delivery += SearchWork::elapsed(started);
    }
    work.report();
}

/// The names by which code creates instances of `class`: its own and those of
/// the typealiases that stand for it.
pub fn constructed_names(db: &dyn Db, class: TypeId<'_>) -> Vec<SmolStr> {
    let mut names = Spellings::of(db, &DefKind::Type(class))
        .map(|spellings| spellings.names())
        .unwrap_or_default();
    names.extend(crate::spelling::typealias_names(db, class));
    names
}

/// The uses of `symbol` by the name an import alias gives it, and those of a
/// constructor by a typealias of its class, by file. They spell the symbol
/// nowhere, so [`find_references`] leaves them out, and a rename leaves them
/// as they are. One that two compilation views of a file report is kept at its
/// first view only.
pub fn aliased_references(db: &dyn Db, symbol: &DefKind<'_>) -> Vec<(FileId, TextRange)> {
    let Some(spellings) = Spellings::of(db, symbol) else {
        return Vec::new();
    };
    let names = spellings.names();
    let typealiases = match symbol {
        DefKind::Constructor(member) => crate::spelling::typealias_names(db, member.owner),
        _ => Vec::new(),
    };
    let mut seen: FxHashSet<(SmolStr, TextRange)> = FxHashSet::default();
    let mut uses = Vec::new();
    for file in candidate_files(db, symbol) {
        db.unwind_if_revision_cancelled();
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        let mut found = Vec::new();
        if may_spell(db, source, &names) {
            found = crate::spelling::aliased_uses(db, source, symbol);
        }
        if !typealiases.is_empty() && may_spell(db, source, &typealiases) {
            found.extend(crate::spelling::typealiased_uses(
                db,
                source,
                symbol,
                &typealiases,
            ));
        }
        for range in found {
            if seen.insert((source.path(db).clone(), range)) {
                uses.push((file, range));
            }
        }
    }
    uses
}

/// The views an override family is read in: each compilation's, where the
/// workspace has compilations, because a library supertype can differ
/// between them, and the pool's first copies.
pub fn family_views(db: &dyn Db) -> Vec<vlie_declaration_index::ClassViewKey<'_>> {
    let mut views = vec![vlie_declaration_index::ClassViewKey::POOL];
    let mut seen = FxHashSet::from_iter([vlie_declaration_index::ClassViewKey::POOL]);
    if let Some(compilations) = db.file_compilations() {
        for id in compilations.compilations(db).keys() {
            for view in [
                vlie_declaration_index::ClassViewKey::of_compilation(db, id.clone()),
                vlie_declaration_index::ClassViewKey::of_kotlin_compilation(db, id.clone()),
            ] {
                if seen.insert(view) {
                    views.push(view);
                }
            }
        }
    }
    views
}

/// The connected override family of a member.
pub struct OverrideFamily<M> {
    /// The member itself and then each other one.
    pub members: Vec<M>,
    /// Whether each override is one for certain: none depends on a type that
    /// doesn't resolve.
    pub certain: bool,
}

/// The connected override family of an overridable member (REQ-8604,
/// REQ-1337), including sibling overrides and Java/Kotlin accessors. A member
/// that may belong to it is included.
pub fn override_family<'db>(db: &'db dyn Db, symbol: &DefKind<'db>) -> Vec<DefKind<'db>> {
    judged_override_family(db, symbol).members
}

/// [`override_family`], for an edit, which can't change a member that may
/// belong to the family and may not.
pub fn judged_override_family<'db>(
    db: &'db dyn Db,
    symbol: &DefKind<'db>,
) -> OverrideFamily<DefKind<'db>> {
    let family = reference_family(db, ClassViewKey::POOL, symbol);
    let mut seen = FxHashSet::default();
    OverrideFamily {
        members: family
            .members
            .into_iter()
            .map(|(_, member)| member)
            .filter(|&member| seen.insert(member))
            .collect(),
        certain: family.certain,
    }
}

/// A workspace declaration's class view, including anonymous and local
/// classes. Override edges must be read in the subtype's own compilation.
pub fn declaring_view<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Option<ClassViewKey<'db>> {
    let (DeclOrigin::Source(file)
    | DeclOrigin::Anonymous { file, .. }
    | DeclOrigin::Local { file, .. }) = owner.origin(db)
    else {
        return None;
    };
    if db.file_compilations().is_none() {
        return Some(ClassViewKey::POOL);
    }
    Some(ClassViewKey::of_file(db, file).declared())
}

/// The equivalent declaration in each reader's view. A library member's
/// index belongs to its copy, so match the usage key before walking edges.
pub fn members_in_views<'db>(
    db: &'db dyn Db,
    views: &[ClassViewKey<'db>],
    view: ClassViewKey<'db>,
    symbol: DefKind<'db>,
) -> Vec<(ClassViewKey<'db>, DefKind<'db>)> {
    if let Some(owner) = vlie_analysis_symbols::symbol::owner_of(&symbol)
        && matches!(owner.origin(db), DeclOrigin::Bytecode)
    {
        let Some(id) = crate::symbol::SymbolId::of_in(db, view, &symbol) else {
            return vec![(view, symbol)];
        };
        let owners = crate::symbol::equivalent_owners(db, owner);
        return views
            .iter()
            .flat_map(|&reader| {
                owners
                    .iter()
                    .filter_map(|&owner| {
                        id.in_owner(db, reader, owner)
                            .map(|member| (reader, member))
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
    }
    views.iter().map(|&reader| (reader, symbol)).collect()
}

/// Traverse the connected override family in the views that name its members.
fn reference_family<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> OverrideFamily<(ClassViewKey<'db>, DefKind<'db>)> {
    let alone = || OverrideFamily {
        members: vec![(view, *symbol)],
        certain: true,
    };
    let Some(owner) = vlie_analysis_symbols::symbol::owner_of(symbol) else {
        return alone();
    };
    let library = matches!(owner.origin(db), DeclOrigin::Bytecode);
    if matches!(symbol, DefKind::Type(_))
        || !library && !matches!(symbol, DefKind::Function(_) | DefKind::Property(_))
    {
        return alone();
    }
    let mut views = family_views(db);
    if !views.contains(&view) {
        views.push(view);
    }
    let mut family = vec![(declaring_view(db, owner).unwrap_or(view), *symbol)];
    let mut certain = true;
    let mut seen = FxHashSet::default();
    seen.insert(family[0]);
    let mut expanded = FxHashSet::default();
    let mut next = 0;
    while next < family.len() {
        db.unwind_if_revision_cancelled();
        let (member_view, member) = family[next];
        next += 1;
        let equivalents = members_in_views(db, &views, member_view, member);
        for (reader, equivalent) in equivalents {
            if !expanded.insert((reader, equivalent)) {
                continue;
            }
            let Some(owner) = vlie_analysis_symbols::symbol::owner_of(&equivalent) else {
                continue;
            };
            let actual = declaring_view(db, owner);
            if actual.is_none() && seen.insert((reader, equivalent)) {
                family.push((reader, equivalent));
            }
            if actual.is_none_or(|actual| actual == reader) {
                for related in crate::implementation::related_above(db, reader, equivalent) {
                    certain &= related.certain;
                    if seen.insert((reader, related.member)) {
                        family.push((reader, related.member));
                    }
                }
            }
            for related in crate::implementation::overriders_declared_in(db, reader, equivalent) {
                certain &= related.certain;
                if seen.insert((reader, related.member)) {
                    family.push((reader, related.member));
                }
            }
        }
    }
    OverrideFamily {
        members: family,
        certain,
    }
}
