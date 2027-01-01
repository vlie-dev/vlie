// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Library targets use binary owners and the Kotlin declarations held by file facades.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use salsa::Database as _;
use vlie_binary_declarations::{ClassStub, MemberKind, Visibility};
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::DefKind;
use vlie_library_index::MergedClassIndex;
use vlie_salsa::{Db, DeclOrigin, TypeId, VlieDatabase};

use super::{Resolved, matches_name, matching, name_base, qualify};
use crate::SymbolKind;
use crate::symbol::member_symbol;
use vlie_analysis_symbols::symbol::owner_of;
use vlie_ide_symbol_search::workspace_symbols::LibrarySymbol;

fn stub<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Option<Arc<ClassStub>> {
    if owner.origin(db) != DeclOrigin::Bytecode {
        return None;
    }
    let copy = vlie_declaration_index::class_copy_in(db, ClassViewKey::POOL, owner)?;
    let entry = db.classpath()?.jars(db).get(copy.jar_index as usize)?;
    let path = vlie_salsa::InternedPath::new(db, copy.class_path);
    vlie_library_index::lookup_class_stub(db, entry.jar_id(db), path)
        .filter(|stub| !stub.parse_failed())
}

fn binary_owner<'db>(db: &'db dyn Db, binary: &str) -> TypeId<'db> {
    let (package, classes) = binary.rsplit_once('.').unwrap_or(("", binary));
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        vlie_salsa::FqName::from_segments(package, &classes.split('$').collect::<Vec<_>>()),
    )
}

fn member_index(decl: Resolved<'_>) -> Option<u32> {
    match decl {
        DefKind::Function(m)
        | DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Constructor(m) => Some(m.index),
        _ => None,
    }
}

/// The package and public facade aliases of a metadata declaration.
pub(super) fn aliases<'db>(db: &'db dyn Db, decl: Resolved<'db>, name: &str) -> Vec<String> {
    let Some(owner) = owner_of(&decl) else {
        return Vec::new();
    };
    let Some(stub) = stub(db, owner) else {
        return Vec::new();
    };
    let Some(info) = stub
        .kotlin_info
        .as_ref()
        .filter(|info| info.is_file_facade && info.container != 4)
    else {
        return Vec::new();
    };
    let Some(member) = member_index(decl).and_then(|i| stub.members.get(i as usize)) else {
        return Vec::new();
    };
    let kotlin_name = match &member.kotlin_info {
        Some(vlie_binary_declarations::KotlinMemberInfo::Function(function)) => {
            function.name.as_str()
        }
        Some(vlie_binary_declarations::KotlinMemberInfo::Property(property)) => {
            property.name.as_str()
        }
        _ => return Vec::new(),
    };
    let fqn = owner.fqn(db);
    let package = info.package_name.as_deref().unwrap_or(fqn.package.as_str());
    let facade = info
        .multifile_facade
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| qualify(&fqn.package, &fqn.class_path.join("$")));
    vec![
        qualify(package, kotlin_name),
        format!("{facade}#{kotlin_name}"),
        format!("{facade}#{name}"),
    ]
}

/// Find the actual declaration for a JVM method forwarded by a multi-file
/// facade. A part's metadata and member slot identify the Kotlin declaration.
pub(super) fn declared_part<'db>(db: &'db dyn Db, decl: Resolved<'db>) -> Resolved<'db> {
    let Some(owner) = owner_of(&decl) else {
        return decl;
    };
    let Some(stub) = stub(db, owner) else {
        return decl;
    };
    let Some(info) = stub.kotlin_info.as_ref().filter(|info| info.container == 4) else {
        return decl;
    };
    let Some(member) = member_index(decl).and_then(|i| stub.members.get(i as usize)) else {
        return decl;
    };
    if member.jvm_descriptor.is_empty() {
        return decl;
    }
    for binary in &info.multifile_parts {
        let part = binary_owner(db, binary);
        let Some(part_stub) = self::stub(db, part) else {
            continue;
        };
        let Some(index) = part_stub.members.iter().position(|candidate| {
            candidate.name == member.name && candidate.jvm_descriptor == member.jvm_descriptor
        }) else {
            continue;
        };
        if let Some(found) = vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, part)
            .member(db, index as u32)
        {
            return member_symbol(part, &found);
        }
    }
    decl
}

/// All binary spellings of a qualified type name present in the class index.
fn qualified_owners(index: &MergedClassIndex, query: &str, owners: &mut FxHashSet<String>) {
    let mut binary = query.trim_start_matches('/').replace('/', ".");
    loop {
        if index.location(&binary).is_some() {
            owners.insert(binary.clone());
        }
        let Some(dot) = binary.rfind('.') else {
            break;
        };
        binary.replace_range(dot..dot + 1, "$");
    }
}

/// The top-level class of the classpath that holds the declaration with
/// the source-spelled qualified name `name`, whose document it is in.
pub fn top_level_class(db: &dyn Db, name: &str) -> Option<String> {
    let index = vlie_library_index::classpath_class_index(db, db.classpath()?);
    name.match_indices('.')
        .map(|(end, _)| end)
        .chain([name.len()])
        .filter_map(|end| name.get(..end))
        .find(|prefix| index.location(prefix).is_some())
        .map(str::to_owned)
}

/// The declarations one match of a symbol search stands for. The classpath's
/// index holds one entry for all the overloads of a member, so each public
/// or protected member of that name and kind is one.
pub fn indexed_declarations<'db>(
    db: &'db VlieDatabase,
    symbol: &LibrarySymbol,
) -> Vec<Resolved<'db>> {
    let Some(classpath) = db.classpath() else {
        return Vec::new();
    };
    let index = vlie_library_index::classpath_class_index(db, classpath);
    let is_member = matches!(
        symbol.kind,
        SymbolKind::Method | SymbolKind::Field | SymbolKind::Property | SymbolKind::EnumConstant
    );
    let mut owners = FxHashSet::default();
    let spelled = if is_member {
        &symbol.container
    } else {
        &symbol.fqn
    };
    qualified_owners(&index, spelled, &mut owners);
    let mut owners: Vec<_> = owners.into_iter().collect();
    owners.sort_unstable();
    let mut found = Vec::new();
    for binary in owners {
        db.unwind_if_revision_cancelled();
        let owner = binary_owner(db, &binary);
        if !is_member {
            found.push(DefKind::Type(owner));
            continue;
        }
        // A multi-file facade's members are the ones its parts declare.
        let parts = stub(db, owner)
            .and_then(|stub| stub.kotlin_info.as_ref().map(|i| i.multifile_parts.clone()))
            .unwrap_or_default();
        if parts.is_empty() {
            members(db, owner, symbol, &mut found);
        } else {
            for part in parts {
                members(db, binary_owner(db, &part), symbol, &mut found);
            }
        }
    }
    // A Kotlin built-in's top-level declaration has only a package around it.
    if found.is_empty() {
        found = matching(db, db.availability(), &symbol.fqn).unwrap_or_default();
        found.retain(|decl| {
            !is_workspace_decl(db, *decl)
                && matches!(decl, DefKind::Type(_) | DefKind::Package(_)) != is_member
        });
        found.sort_by_cached_key(|decl| fallback_sort_key(db, *decl));
    }
    let mut seen = FxHashSet::default();
    found.retain(|&decl| seen.insert(decl));
    found
}

fn is_workspace_decl(db: &dyn Db, decl: Resolved<'_>) -> bool {
    match decl {
        DefKind::TypeAlias(vlie_declaration_index::TypeAliasLoc::Library { .. }) => false,
        DefKind::TypeAlias(_) => true,
        _ => owner_of(&decl).is_some_and(|owner| {
            matches!(
                owner.origin(db),
                DeclOrigin::Source(_) | DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
            )
        }),
    }
}

fn fallback_sort_key(
    db: &dyn Db,
    decl: Resolved<'_>,
) -> (
    String,
    Option<String>,
    Option<String>,
    u32,
    u32,
    u8,
    Option<u32>,
) {
    let (key, archive) = crate::symbol::SymbolId::of(db, &decl)
        .map(|id| (id.key.to_string(), id.archive.map(|a| a.to_string())))
        .unwrap_or_default();
    let (path, start, end) = crate::navigation::def_target(db, &decl)
        .map(|target| {
            let path = db
                .lookup_file(target.file)
                .map(|file| file.path(db).to_string());
            (
                path,
                u32::from(target.focus_range.start()),
                u32::from(target.focus_range.end()),
            )
        })
        .unwrap_or((None, 0, 0));
    let kind_tag = match decl {
        DefKind::Package(_) => 0,
        DefKind::Type(_) => 1,
        DefKind::TypeAlias(_) => 2,
        DefKind::Constructor(_) => 3,
        DefKind::Function(_) => 4,
        DefKind::Field(_) => 5,
        DefKind::Property(_) => 6,
        _ => 7,
    };
    (key, archive, path, start, end, kind_tag, member_index(decl))
}

/// The members of `owner` the index's entry `symbol` covers.
fn members<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    symbol: &LibrarySymbol,
    out: &mut Vec<Resolved<'db>>,
) {
    let Some(stub) = stub(db, owner) else {
        return;
    };
    let ty = vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, owner);
    for (index, member) in (0u32..).zip(&stub.members) {
        let kind = match member.kind {
            MemberKind::Method { .. } => SymbolKind::Method,
            MemberKind::Field { .. } => SymbolKind::Field,
            MemberKind::EnumConstant => SymbolKind::EnumConstant,
            MemberKind::Property { .. } => SymbolKind::Property,
            MemberKind::Constructor { .. } => continue,
        };
        if kind == symbol.kind
            && member.name == symbol.name
            && matches!(
                member.visibility,
                Visibility::Public | Visibility::Protected
            )
            && let Some(found) = ty.member(db, index)
        {
            out.push(declared_part(db, member_symbol(owner, &found)));
        }
    }
}

pub(super) fn matches<'db>(
    db: &'db dyn Db,
    query: &str,
    simple: bool,
    out: &mut FxHashSet<Resolved<'db>>,
) {
    let Some(classpath) = db.classpath() else {
        return;
    };
    let base = name_base(query);
    let (owner_query, member_query) = base
        .split_once('#')
        .map_or((base, None), |(owner, member)| (owner, Some(member)));
    let index = vlie_library_index::classpath_class_index(db, classpath);
    let mut owners = FxHashSet::default();
    qualified_owners(&index, owner_query, &mut owners);
    if simple && base == vlie_item_tree::CONSTRUCTOR_NAME {
        for (i, binary) in index.classes().enumerate() {
            if i.is_multiple_of(1024) {
                db.unwind_if_revision_cancelled();
            }
            owners.insert(binary.to_owned());
        }
    } else if simple {
        for (i, binary) in index.classes().enumerate() {
            if i.is_multiple_of(1024) {
                db.unwind_if_revision_cancelled();
            }
            if binary.rsplit(['.', '$']).next() == Some(base) {
                owners.insert(binary.to_owned());
            }
        }
        let lowered = base.to_lowercase();
        for jar in classpath.jars(db).iter() {
            db.unwind_if_revision_cancelled();
            let symbols = vlie_library_index::jar_symbol_index(db, jar.jar_id(db));
            for (i, alias) in symbols
                .callables()
                .named(base)
                .filter(|entry| entry.kind == vlie_library_index::LibraryCallableKind::TypeAlias)
                .enumerate()
            {
                if i.is_multiple_of(1024) {
                    db.unwind_if_revision_cancelled();
                }
                qualified_owners(&index, alias.facade, &mut owners);
            }
            for (i, entry) in symbols
                .search(fst::automaton::Str::new(&lowered))
                .enumerate()
            {
                if i.is_multiple_of(1024) {
                    db.unwind_if_revision_cancelled();
                }
                if entry.name == base && !entry.kind.is_type() {
                    qualified_owners(&index, &entry.container, &mut owners);
                }
            }
        }
    }
    if member_query.is_none() && !base.contains('/') {
        let package = base.rsplit_once('.').map_or("", |(package, _)| package);
        owners.extend(
            index
                .kotlin_facade_candidates(package)
                .into_iter()
                .map(str::to_owned),
        );
    }
    if let Some((owner, _)) = base.rsplit_once('.') {
        qualified_owners(&index, owner, &mut owners);
    }
    // A public multi-file facade may inherit all its declarations from its
    // part classes, so looking at the facade's own member array is insufficient.
    let parts: Vec<_> = owners
        .iter()
        .filter_map(|binary| stub(db, binary_owner(db, binary)))
        .flat_map(|stub| {
            stub.kotlin_info
                .as_ref()
                .map(|info| info.multifile_parts.clone())
                .unwrap_or_default()
        })
        .collect();
    owners.extend(parts.into_iter().map(|part| part.to_string()));
    for binary in owners {
        db.unwind_if_revision_cancelled();
        let owner = binary_owner(db, &binary);
        let decl = DefKind::Type(owner);
        if matches_name(db, decl, query, simple) {
            out.insert(decl);
        }
        let alias_name = member_query.unwrap_or_else(|| base.rsplit('.').next().unwrap_or(base));
        if let Some(alias) =
            vlie_declarations_kotlin::declared_type_alias(db, ClassViewKey::POOL, owner, alias_name)
        {
            let symbol = DefKind::TypeAlias(alias);
            if matches_name(db, symbol, query, simple) {
                out.insert(symbol);
            }
        }
        let ty = vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, owner);
        for member in ty.members(db).iter() {
            let kotlin_name = ty
                .kotlin_member(member.member_index)
                .and_then(|member| member.function())
                .map(|function| function.name.as_str());
            if !base.ends_with(member.name.as_str())
                && !kotlin_name.is_some_and(|name| base.ends_with(name))
            {
                continue;
            }
            let decl = member_symbol(owner, member);
            if matches_name(db, decl, query, simple) {
                out.insert(declared_part(db, decl));
            }
        }
    }
}
