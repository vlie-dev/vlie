// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types a name can mean, with the import each one needs (SPC-0300).

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_hir_queries::DefKind;
use vlie_item_tree::MemberItem;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};

use super::imports::{Imports, Offer};
use super::library_types::{Wanted, library_types};
use super::ranking::name_score;
use super::{CompletionItem, CompletionKind, simple_item};
use crate::access::Access;
use crate::implementation::all_supertypes;
use crate::importable::{
    cancellable, classpath_type_is_nameable, qualified, workspace_type_is_accessible,
};
use crate::navigation::{NavTarget, def_target, file_package, type_decl};
use crate::symbol::SymbolId;
use crate::workspace_symbols::FileSymbol;

/// The types a type position can name: the file's own and same-package
/// types, the imported ones, and every other workspace and classpath type
/// with the import it needs, as far as `wanted` asks for it and the ranking
/// can keep it.
pub fn types(
    db: &dyn Db,
    file: SourceFile,
    kotlin: bool,
    wanted: &Wanted<'_>,
    keep: impl Fn(crate::structure::SymbolKind) -> bool,
) -> Vec<CompletionItem> {
    let package = file_package(db, file);
    let imports = Imports::of(db, file);
    let here = file.file_id(db);
    // The packages every file of its language imports.
    let implicit: &[&str] = if kotlin {
        vlie_salsa::target_platform_of(db, file.file_id(db)).kotlin_imports()
    } else {
        &["java.lang"]
    };
    let mut out = Vec::new();
    for symbol in crate::workspace_symbols::workspace_types(db) {
        let alias = imports.alias_in(&symbol.container, &symbol.name);
        let label = alias.unwrap_or(&symbol.name);
        if !keep(symbol.kind) || (wanted.score)(label).is_none() {
            continue;
        }
        db.unwind_if_revision_cancelled();
        let Some(symbol_file) = db.lookup_file(symbol.file) else {
            continue;
        };
        let symbol_package = file_package(db, symbol_file);
        let top_level = symbol.container == symbol_package;
        let fqn = qualified(&symbol.container, &symbol.name);
        if wanted.named.contains(fqn.as_str()) {
            continue;
        }
        let accessible = || workspace_type_is_accessible(db, file, symbol, &symbol_package);
        let offer: Option<Offer> = if symbol.file == here {
            Some((40, None, None))
        } else if alias.is_some() {
            Some((30, None, None))
        } else if top_level && symbol_package == package {
            if !accessible() {
                None
            } else if imports.clashes(&symbol.name, &fqn) {
                imports.offer(&symbol_package, &symbol.name, &fqn)
            } else {
                Some((20, None, None))
            }
        } else if imports.names(&fqn) {
            Some((30, None, None))
        } else if top_level || accessible() {
            // A member type of another file is imported by its qualified
            // name (REQ-9334). The ranking asks whether a top-level type is
            // accessible, only of those the list can hold.
            imports.offer(&symbol_package, &symbol.name, &fqn)
        } else {
            None
        };
        if let Some(offer) = offer {
            out.push(workspace_type_item(symbol, label, &symbol_package, offer));
        }
    }
    // Telling a classpath annotation apart needs its stub, so the ranking
    // asks only of the candidates it keeps (REQ-9320).
    out.extend(library_types(
        db, file, &package, &imports, implicit, wanted,
    ));
    out
}

/// The item of the workspace type `symbol` of `package`, which the file
/// calls `label`.
pub(super) fn workspace_type_item(
    symbol: &FileSymbol,
    label: &str,
    package: &str,
    (score, import, insert): Offer,
) -> CompletionItem {
    let fqn = qualified(&symbol.container, &symbol.name);
    CompletionItem {
        detail: Some(fqn.to_string()),
        import,
        insert,
        deprecated: symbol.deprecated,
        target: Some(NavTarget {
            file: symbol.file,
            full_range: symbol.range,
            focus_range: symbol.selection_range,
        }),
        symbol: Some(SymbolId {
            key: type_key(package, &fqn),
            archive: None,
            usage: None,
        }),
        score,
        ..simple_item(label.to_owned(), type_kind(symbol.kind))
    }
}

/// The annotation types an `@` can name, matching `prefix` (REQ-9332): the
/// workspace's by their declaration, and the classpath types the file names
/// without an import, `java.lang`'s and the imported ones, by their stubs,
/// checked here whatever their number, so the ranking's walk never drops one
/// of them for its budget. A classpath type that needs an import is left to
/// that walk, which decodes stubs only until the list is full.
pub(super) fn annotation_types(
    db: &dyn Db,
    file: SourceFile,
    kotlin: bool,
    prefix: &str,
) -> Vec<CompletionItem> {
    let lowered = prefix.to_lowercase();
    let wanted = Wanted {
        score: &|name| name_score(name, prefix, &lowered),
        expected: None,
        named: &FxHashSet::default(),
    };
    let mut found = types(db, file, kotlin, &wanted, |k| {
        k == crate::structure::SymbolKind::Annotation
    });
    found.retain(|item| {
        let in_scope = item.target.is_none() && item.import.is_none() && item.insert.is_none();
        !in_scope
            || item.detail.as_deref().is_some_and(|fqn| {
                classpath_type_is_annotation(db, file, fqn)
                    && classpath_type_is_nameable(db, file, fqn)
            })
    });
    found
}

/// Whether `file` can name the type `item` stands for, as far as gathering
/// it left that to the ranking, because asking reads the type's declaration:
/// a library type, and a workspace type that needs an import (JLS 6.6.1). An
/// item that is no type is left alone.
pub(super) fn type_is_nameable(db: &dyn Db, file: SourceFile, item: &CompletionItem) -> bool {
    if !is_type(item.kind) {
        return true;
    }
    if is_library_type(item) {
        return item
            .detail
            .as_deref()
            .is_none_or(|fqn| classpath_type_is_nameable(db, file, fqn));
    }
    if item.import.is_none() && item.insert.is_none() {
        return true;
    }
    let Some(DefKind::Type(tid)) = item.symbol.as_ref().and_then(|symbol| symbol.resolve(db))
    else {
        return true;
    };
    !vlie_declaration_index::visible_types(db, file.file_id(db), &[tid]).is_empty()
        && vlie_declaration_index::is_importable_from(db, tid, &file_package(db, file))
}

/// Whether an item of `kind` is a class of either language.
fn is_type(kind: CompletionKind) -> bool {
    matches!(
        kind,
        CompletionKind::Class | CompletionKind::Interface | CompletionKind::Enum
    )
}

/// Whether `item` is a type of the classpath, which has no source to go to.
pub(super) fn is_library_type(item: &CompletionItem) -> bool {
    is_type(item.kind) && item.target.is_none()
}

/// Whether the classpath class `fqn` is an annotation interface in `file`'s
/// compilation view. It decodes the class's stub, so it is asked only of the
/// candidates a list keeps.
pub(super) fn classpath_type_is_annotation(db: &dyn Db, file: SourceFile, fqn: &str) -> bool {
    let tid = resolve_classpath_type_from(db, file.file_id(db), fqn);
    let view = crate::navigation::view_of(db, file);
    tid.is_some_and(|tid| {
        crate::navigation::type_decl(db, view, tid).kind(db)
            == vlie_declaration_types::DeclKind::AnnotationDecl
    })
}

/// Resolves a dotted classpath FQN (top-level or nested, e.g. `p.Outer.Inner`)
/// to its bytecode [`TypeId`] visible from `from`.
fn resolve_classpath_type_from<'db>(
    db: &'db dyn Db,
    from: vlie_core::FileId,
    fqn: &str,
) -> Option<TypeId<'db>> {
    let (package, name) = fqn.rsplit_once('.').unwrap_or(("", fqn));
    if let Some(tid) = vlie_declaration_index::classpath_type_id_from(db, from, package, name) {
        return Some(tid);
    }
    let mut split = package.len();
    while split > 0 {
        let next_pkg = match fqn[..split].rsplit_once('.') {
            Some((prefix, _)) => prefix,
            None => "",
        };
        let tail_start = if next_pkg.is_empty() {
            0
        } else {
            next_pkg.len() + 1
        };
        let binary_name = fqn[tail_start..].replace('.', "$");
        if let Some(tid) =
            vlie_declaration_index::classpath_type_id_from(db, from, next_pkg, &binary_name)
        {
            return Some(tid);
        }
        split = next_pkg.len();
    }
    None
}

/// Enclosing and inherited member types need no import: the member types of
/// each class around the cursor, the innermost first.
pub(super) fn enclosing_member_types(access: &Access<'_>) -> Vec<CompletionItem> {
    let mut in_scope = Vec::new();
    for (depth, &tid) in access.classes.iter().enumerate() {
        for mut item in member_types(access, tid) {
            item.score -= 5 * i32::try_from(depth).unwrap_or(0);
            in_scope.push(item);
        }
    }
    in_scope
}

/// The qualified names of the member types `in_scope`, which stand for the
/// types of those names.
pub(super) fn names_of(in_scope: &[CompletionItem]) -> FxHashSet<&str> {
    in_scope
        .iter()
        .filter_map(|item| item.detail.as_deref())
        .collect()
}

/// The member types of `owner` and its supertypes the cursor can reach
/// (REQ-9322): a private one inside its own top-level class only, and a
/// package-private one inside its own package only, as for members.
pub(super) fn member_types<'db>(access: &Access<'db>, owner: TypeId<'db>) -> Vec<CompletionItem> {
    let db = access.db;
    let view = access.view;
    let mut out = Vec::new();
    let mut seen: FxHashSet<SmolStr> = FxHashSet::default();
    for (depth, tid) in std::iter::once(owner)
        .chain(all_supertypes(db, view, owner))
        .enumerate()
    {
        for name in declared_member_type_names(db, tid) {
            if !seen.insert(name.clone()) {
                continue;
            }
            let Some(nested) = vlie_declaration_index::declared_nested_type_id(db, tid, &name)
            else {
                continue;
            };
            let decl = type_decl(db, view, nested);
            let fqn = nested.fqn(db);
            if !access.visible(tid, decl.visibility(db), None) {
                continue;
            }
            let kind = match decl.kind(db) {
                vlie_declaration_types::DeclKind::Interface
                | vlie_declaration_types::DeclKind::AnnotationDecl
                | vlie_declaration_types::DeclKind::FunInterface => CompletionKind::Interface,
                vlie_declaration_types::DeclKind::Enum => CompletionKind::Enum,
                _ => CompletionKind::Class,
            };
            let symbol = DefKind::Type(nested);
            let dotted = std::iter::once(fqn.package.as_str())
                .filter(|p| !p.is_empty())
                .chain(fqn.class_path.iter().map(SmolStr::as_str))
                .collect::<Vec<_>>()
                .join(".");
            out.push(CompletionItem {
                detail: Some(dotted),
                target: def_target(db, &symbol),
                symbol: SymbolId::of_in(db, view.declared(), &symbol),
                score: if depth == 0 { 40 } else { 35 },
                ..simple_item(name.to_string(), kind)
            });
        }
    }
    out
}

/// The simple names of the member types `tid` itself declares: from its
/// item tree for a source class, and from the classpath index for a class
/// file.
pub(super) fn declared_member_type_names(db: &dyn Db, tid: TypeId<'_>) -> Vec<SmolStr> {
    let fqn = tid.fqn(db);
    match tid.origin(db) {
        DeclOrigin::Source(file) => {
            let Some(source) = db.lookup_file(file) else {
                return Vec::new();
            };
            let tree = vlie_item_tree::queries::item_tree(db, source);
            vlie_declaration_index::class_item_for_fqn(tree, &fqn)
                .into_iter()
                .flat_map(|class| class.members.iter())
                .filter_map(|member| match member {
                    MemberItem::Nested(nested) => {
                        nested.name.as_ref().map(|n| SmolStr::new(n.as_str()))
                    }
                    _ => None,
                })
                .collect()
        }
        DeclOrigin::Bytecode => {
            let classes = fqn.class_path.join("$");
            let binary = if fqn.package.is_empty() {
                classes
            } else {
                format!("{}.{classes}", fqn.package)
            };
            classpath_member_types(db)
                .get(binary.as_str())
                .cloned()
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// The `SymbolId` key of the type `fqn` names in `package`: its binary
/// name, with `/` between packages and `$` before a nested type.
pub(super) fn type_key(package: &str, fqn: &str) -> SmolStr {
    let nested = fqn
        .strip_prefix(package)
        .map_or(fqn, |rest| rest.trim_start_matches('.'));
    let classes = nested.replace('.', "$");
    if package.is_empty() {
        classes.into()
    } else {
        format!("{}/{classes}", package.replace('.', "/")).into()
    }
}

pub(super) fn type_kind(kind: crate::structure::SymbolKind) -> CompletionKind {
    use crate::structure::SymbolKind as S;
    match kind {
        S::Interface | S::Annotation => CompletionKind::Interface,
        S::Enum => CompletionKind::Enum,
        _ => CompletionKind::Class,
    }
}

/// The simple names of the member types each classpath class declares, by
/// the declaring class's binary name, `p.Outer$Inner` for a nested one. An
/// anonymous or local class, whose binary name goes on with a digit after
/// `$`, is no member type.
#[salsa::tracked(returns(clone))]
pub(crate) fn classpath_member_types(db: &dyn Db) -> Arc<FxHashMap<SmolStr, Vec<SmolStr>>> {
    let Some(classpath) = db.classpath() else {
        return Arc::default();
    };
    let index = vlie_library_index::classpath_class_index(db, classpath);
    let mut out: FxHashMap<SmolStr, Vec<SmolStr>> = FxHashMap::default();
    for fqn in cancellable(db, index.classes()) {
        let Some((outer, simple)) = fqn.rsplit_once('$') else {
            continue;
        };
        if simple.is_empty() || simple.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        out.entry(SmolStr::new(outer))
            .or_default()
            .push(SmolStr::new(simple));
    }
    for names in out.values_mut() {
        names.sort_unstable();
    }
    Arc::new(out)
}
