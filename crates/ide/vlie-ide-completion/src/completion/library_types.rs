// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The classpath types a list can show (SPC-0300).
//!
//! A classpath names tens of thousands of types, and a list is chosen from
//! at most [`GATHERED`] candidates. So the types are ranked by their names
//! first, and an item, with its strings and its symbol, is made only for a
//! type the cut can keep: one the file names without an import, one whose
//! own bonus the ranking has yet to add, and the best [`GATHERED`] of the
//! others, whose names alone rank them. The list is the one that making
//! every item would give.

use std::cmp::Reverse;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_salsa::{CompletionStats, Db, SourceFile};

use super::imports::{Imports, Offer};
use super::ranking::GATHERED;
use super::{CompletionItem, CompletionKind};
use crate::importable::{ClasspathType, cancellable, classpath_types};
use crate::symbol::SymbolId;

/// What a list of types is asked for.
pub(super) struct Wanted<'a> {
    /// How a name matches the typed prefix, or `None` when it doesn't.
    pub(super) score: &'a dyn Fn(&str) -> Option<i32>,
    /// The type expected at the cursor, whose bonus the ranking adds.
    pub(super) expected: Option<&'a SymbolId>,
    /// The qualified names other candidates stand for already.
    pub(super) named: &'a FxHashSet<&'a str>,
}

/// The classpath types `wanted` asks for that can rank among the best
/// [`GATHERED`], in the order of [`classpath_types`]. `package` is the
/// file's, and `implicit` are the packages every file of its language
/// imports.
pub(super) fn library_types(
    db: &dyn Db,
    file: SourceFile,
    package: &str,
    imports: &Imports,
    implicit: &[&str],
    wanted: &Wanted<'_>,
) -> Vec<CompletionItem> {
    let types = classpath_types(db);
    let view = crate::navigation::symbol_view(db, file);
    let platform = view.target_platform(db);
    let used = db
        .completion_stats()
        .map(|stats| used_library_types(db, stats));
    let expected = wanted.expected.map(|symbol| source_name(&symbol.key));
    // The mapped name is the one a symbol, and so a usage count, has.
    let has_bonus = |ty: &ClasspathType| {
        let name = vlie_declaration_types::jvm_mapped_name(&ty.fqn, platform);
        used.as_ref().is_some_and(|used| used.contains(name)) || expected.as_deref() == Some(name)
    };
    let mut kept: Vec<usize> = Vec::new();
    let mut others: Vec<(Reverse<i32>, usize)> = Vec::new();
    for (at, ty) in cancellable(db, types.iter()).enumerate() {
        let Some(score) = (wanted.score)(imports.alias(&ty.fqn).unwrap_or(&ty.simple)) else {
            continue;
        };
        if wanted.named.contains(ty.fqn.as_str()) {
            continue;
        }
        if near(ty, package, imports, implicit).is_some() || has_bonus(ty) {
            kept.push(at);
        } else {
            others.push((Reverse(score), at));
        }
    }
    // The types are in the order of their names, which breaks a tie.
    if others.len() > GATHERED {
        others.select_nth_unstable(GATHERED);
        others.truncate(GATHERED);
    }
    kept.extend(others.into_iter().map(|(_, at)| at));
    kept.sort_unstable();
    kept.into_iter()
        .filter_map(|at| {
            let ty = &types[at];
            let (score, import, insert): Offer = match near(ty, package, imports, implicit) {
                Some(score) => (score, None, None),
                None => imports.offer(&ty.package, &ty.simple, &ty.fqn)?,
            };
            Some(CompletionItem {
                label: imports.alias(&ty.fqn).unwrap_or(&ty.simple).clone(),
                kind: CompletionKind::Class,
                detail: Some(ty.fqn.to_string()),
                snippet: None,
                import,
                insert,
                deprecated: false,
                target: None,
                symbol: SymbolId::of_classpath_name_in(db, view, &ty.fqn),
                remove: None,
                stub: None,
                score,
            })
        })
        .collect()
}

/// The score of a type the file names without an import: one of its own
/// package, an imported one or an implicit one, unless another import holds
/// the simple name. One imported under an alias goes by the alias alone.
fn near(ty: &ClasspathType, package: &str, imports: &Imports, implicit: &[&str]) -> Option<i32> {
    if imports.alias(&ty.fqn).is_some() {
        Some(30)
    } else if imports.clashes(&ty.simple, &ty.fqn) {
        None
    } else if ty.is_top_level() && ty.package == package {
        Some(20)
    } else if imports.names(&ty.fqn) || ty.is_top_level() && implicit.contains(&ty.package.as_str())
    {
        Some(30)
    } else {
        None
    }
}

/// The library types `stats` counts a use of, by the name source spells.
#[salsa::tracked(returns(clone))]
fn used_library_types(db: &dyn Db, stats: CompletionStats) -> Arc<FxHashSet<SmolStr>> {
    let counts = stats.counts(db);
    let contextual = counts.by_receiver.keys().chain(counts.by_expected.keys());
    Arc::new(
        counts
            .overall
            .keys()
            .chain(contextual.map(|(_, symbol)| symbol))
            .filter_map(|key| SymbolId::library_type_key(key))
            .map(source_name)
            .collect(),
    )
}

/// The name source spells the type with binary name `key` by: `p.Outer.Inner`
/// for `p/Outer$Inner`.
fn source_name(key: &str) -> SmolStr {
    if key.contains(['/', '$']) {
        key.replace(['/', '$'], ".").into()
    } else {
        key.into()
    }
}

#[cfg(test)]
mod tests {
    use vlie_core::TargetPlatform;

    use super::*;

    /// A binary name reads as `classpath_types` spells the type, and the
    /// Kotlin name of a mapped type leads to it.
    #[test]
    fn a_symbol_key_reads_as_the_source_name() {
        assert_eq!(source_name("java/util/Map$Entry"), "java.util.Map.Entry");
        assert_eq!(source_name("Plain"), "Plain");
        assert_eq!(
            vlie_declaration_types::jvm_mapped_name(
                "kotlin.collections.Map.Entry",
                TargetPlatform::Jvm
            ),
            "java.util.Map.Entry"
        );
        assert_eq!(
            SymbolId::library_type_key("java/util/Map@library"),
            Some("java/util/Map")
        );
        assert_eq!(SymbolId::library_type_key("java/util/Map#get():1@x"), None);
        assert_eq!(SymbolId::library_type_key("p/Mine"), None);
    }
}
