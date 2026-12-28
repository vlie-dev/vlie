// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolution, visible-names, and import-map stages for the gold writer.
//!
//! Ported from `crates/vlie-resolve/tests/common/mod.rs`.

use std::fmt::Write;

use vlie_common::Diagnostic;
use vlie_def::{Item, ItemLoc, ItemTree, MemberItem};
use vlie_hir::FunctionLoc;
use vlie_resolve::types::CompletionCandidateKind;
use vlie_resolve::types::{
    ImportTarget, Namespace, PathResolution, ResolvedName, StarImportSource,
};
use vlie_resolve::{
    FileImportMap, file_import_map, resolve_name_in_body, resolve_path, visible_names_at,
};
use vlie_salsa::{SourceFile, TestDb};

// ── Import map ───────────────────────────────────────────────────────────────

/// Run `file_import_map` on the primary file.
///
/// Returns the import-map diagnostics and the formatted `## FileImportMap` section.
/// Diagnostics are NOT included inline in the section — they go to the unified
/// `## Diagnostics` block via the caller.
pub fn run_import_map(db: &TestDb, sf: SourceFile) -> (Vec<Diagnostic>, String) {
    let map = file_import_map(db.db(), sf);
    let diags: Vec<Diagnostic> = map.diagnostics.clone();
    let section = format_import_map_section(db.db(), &map);
    (diags, section)
}

fn format_import_map_section(db: &dyn vlie_salsa::Db, map: &FileImportMap<'_>) -> String {
    let mut s = String::new();

    writeln!(s, "\n## FileImportMap").unwrap();
    writeln!(s, "language: {:?}", map.language).unwrap();
    let package_str = map
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_else(|| "<none>".to_string());
    writeln!(s, "package: {package_str}").unwrap();

    writeln!(s, "\nexplicit:").unwrap();
    let mut keys: Vec<&smol_str::SmolStr> = map.explicit.keys().collect();
    keys.sort();
    for key in keys {
        let targets = &map.explicit[key];
        for target in targets {
            writeln!(s, "  {key} -> {}", format_target(db, target)).unwrap();
        }
    }

    writeln!(s, "\non_demand:").unwrap();
    for star in &map.on_demand {
        writeln!(s, "  {}", format_star_source(&star.source)).unwrap();
    }

    s
}

fn format_target(db: &dyn vlie_salsa::Db, target: &ImportTarget<'_>) -> String {
    match target {
        ImportTarget::Type(_) => "Type(<resolved>)".to_string(),
        ImportTarget::Member {
            owner,
            member_index,
        } => {
            // A classpath (bytecode) owner's member ordering is JDK-build-specific
            // — the same import resolves to a different `member_index` under a
            // different JDK — so redact it to keep the gold portable. A source
            // owner's index is a stable item-tree ordinal, so keep it.
            if matches!(owner.origin(db), vlie_salsa::DeclOrigin::Source(_)) {
                format!("Member(<owner>, member_index: {member_index})")
            } else {
                "Member(<owner>, member_index: <classpath>)".to_string()
            }
        }
        ImportTarget::TypeAlias(_) => "TypeAlias(<resolved>)".to_string(),
        ImportTarget::Unresolved => "Unresolved".to_string(),
    }
}

fn format_star_source(source: &StarImportSource<'_>) -> String {
    match source {
        StarImportSource::Package(pkg) => {
            let joined = pkg
                .segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".");
            format!("Package({joined})")
        }
        StarImportSource::Type(_) => "Type(<resolved>)".to_string(),
        StarImportSource::Static(_) => "Static(<resolved>)".to_string(),
    }
}

// ── Resolution ───────────────────────────────────────────────────────────────

/// Resolve every `Expr::Path` and `Expr::FieldAccess` chain in the `test`
/// function/method of the primary file.
///
/// Returns the formatted `## Resolution` section.
pub fn run_resolution(db: &TestDb, sf: SourceFile, _source: &str) -> String {
    let tree = vlie_def::queries::item_tree(db.db(), sf);
    // The unified full-pipeline harness calls this for every fixture; only those
    // that declare a `test` member exercise resolution, so a fixture without one
    // contributes no `## Resolution` section rather than failing.
    let Some(member_idx) = find_member_named(tree, "test") else {
        return String::new();
    };
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc::top_level(0),
        member_idx,
    );
    let bws = vlie_hir::function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let mut s = String::new();
    writeln!(s, "\n## Resolution").unwrap();

    for (expr_id, expr) in bws.body.exprs.iter() {
        let scope = bws
            .scopes
            .expr_scopes
            .get(&expr_id)
            .copied()
            .unwrap_or(bws.scopes.root);

        match expr {
            vlie_hir::Expr::Path(p) if p.segments.len() == 1 => {
                let result = resolve_name_in_body(
                    db.db(),
                    &map,
                    func,
                    &bws,
                    scope,
                    &p.segments[0],
                    Namespace::Both,
                    &vlie_infer::InferredFacts,
                );
                writeln!(s, "{} -> {}", p.segments[0], format_resolved_list(&result)).unwrap();
            }
            vlie_hir::Expr::FieldAccess { receiver, name } => {
                if let Some(mut segments) = flatten_path(&bws.body, *receiver) {
                    segments.push(name.clone());
                    let joined = segments
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    let path = vlie_hir::Path {
                        segments: segments.into_boxed_slice(),
                    };
                    let result = resolve_path(
                        db.db(),
                        &map,
                        func,
                        &bws,
                        scope,
                        &path,
                        &vlie_infer::InferredFacts,
                    );
                    writeln!(s, "{joined} -> {}", format_path_resolution(&result)).unwrap();
                }
            }
            _ => {}
        }
    }

    s
}

// ── Visible names ─────────────────────────────────────────────────────────────

/// Collect visible names at the root scope of the `test` function/method.
///
/// Returns two sections: `## VisibleNames (Value)` and `## VisibleNames (Type)`.
pub fn run_visible_names(db: &TestDb, sf: SourceFile, _source: &str) -> Vec<String> {
    let tree = vlie_def::queries::item_tree(db.db(), sf);
    // As in `run_resolution`: a fixture without a `test` member contributes no
    // `## VisibleNames` sections rather than failing, so the unified harness can
    // call this for every fixture.
    let Some(member_idx) = find_member_named(tree, "test") else {
        return Vec::new();
    };
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc::top_level(0),
        member_idx,
    );
    let bws = vlie_hir::function_body(db.db(), func);
    [Namespace::Value, Namespace::Type]
        .into_iter()
        .map(|ns| {
            let mut section = String::new();
            writeln!(section, "\n## VisibleNames ({ns:?})").unwrap();
            for c in visible_names_at(
                db.db(),
                func,
                bws.scopes.root,
                ns,
                None,
                &vlie_infer::InferredFacts,
            )
            .iter()
            .filter(|c| !from_library(db.db(), &c.kind))
            {
                writeln!(section, "  {} ({})", c.name, format_candidate_kind(&c.kind)).unwrap();
            }
            section
        })
        .collect()
}

/// Whether a candidate is declared outside the workspace: a class file or a
/// modeled Kotlin builtin. Which of those a file sees depends on the JDK and
/// Kotlin standard library the machine has, so a dump lists the fixture's
/// own declarations only.
fn from_library(db: &dyn vlie_salsa::Db, kind: &CompletionCandidateKind<'_>) -> bool {
    let owner = match *kind {
        CompletionCandidateKind::Type(t) => t,
        CompletionCandidateKind::Member { owner, .. } => owner,
        CompletionCandidateKind::Extension { receiver, .. } => receiver,
        _ => return false,
    };
    matches!(
        owner.origin(db),
        vlie_salsa::DeclOrigin::Bytecode | vlie_salsa::DeclOrigin::Error
    )
}

// ── Shared helpers ────────────────────────────────────────────────────────────

fn find_member_named(tree: &ItemTree, name: &str) -> Option<u32> {
    let Item::Class(class) = tree.items.first()? else {
        return None;
    };
    class
        .members
        .iter()
        .position(|m| match m {
            MemberItem::Method(f) => f.name.as_str() == name,
            _ => false,
        })
        .map(|i| i as u32)
}

fn flatten_path(
    body: &vlie_hir::Body<'_>,
    expr_id: vlie_hir::ExprId<'_>,
) -> Option<Vec<smol_str::SmolStr>> {
    match &body.exprs[expr_id] {
        vlie_hir::Expr::Path(p) if p.segments.len() == 1 => Some(vec![p.segments[0].clone()]),
        vlie_hir::Expr::FieldAccess { receiver, name } => {
            let mut segments = flatten_path(body, *receiver)?;
            segments.push(name.clone());
            Some(segments)
        }
        _ => None,
    }
}

fn format_resolved_list(results: &[ResolvedName<'_>]) -> String {
    if results.is_empty() {
        return "<unresolved>".to_string();
    }
    results
        .iter()
        .map(format_resolved_name)
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_resolved_name(name: &ResolvedName<'_>) -> String {
    match name {
        ResolvedName::Local(_) => "Local".to_string(),
        ResolvedName::Captured { .. } => "Captured".to_string(),
        ResolvedName::Type(_) => "Type".to_string(),
        ResolvedName::Member { member_index, .. } => format!("Member(#{member_index})"),
        ResolvedName::Extension { member_index, .. } => format!("Extension(#{member_index})"),
        ResolvedName::ScriptProperty { item_index, .. } => format!("ScriptProperty(#{item_index})"),
        ResolvedName::TopLevelFn { item_index, .. } => format!("TopLevelFn(#{item_index})"),
        ResolvedName::Package(pkg) => {
            let joined = pkg
                .segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".");
            format!("Package({joined})")
        }
        ResolvedName::Error => "Error".to_string(),
    }
}

fn format_path_resolution(res: &PathResolution<'_>) -> String {
    match res {
        PathResolution::Resolved(candidates) => format_resolved_list(candidates),
        PathResolution::NeedsInference {
            resolved_prefix,
            remaining,
        } => {
            let remaining_str = remaining
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".");
            format!(
                "NeedsInference(prefix: {}, remaining: {remaining_str})",
                format_resolved_name(resolved_prefix)
            )
        }
        PathResolution::Unresolved => "<unresolved>".to_string(),
    }
}

fn format_candidate_kind(kind: &CompletionCandidateKind<'_>) -> String {
    match kind {
        CompletionCandidateKind::TopLevel { item_index, .. } => format!("TopLevel(#{item_index})"),
        CompletionCandidateKind::Local(_) => "Local".to_string(),
        CompletionCandidateKind::Captured { .. } => "Captured".to_string(),
        CompletionCandidateKind::Type(_) => "Type".to_string(),
        CompletionCandidateKind::Member { member_index, .. } => {
            format!("Member(#{member_index})")
        }
        CompletionCandidateKind::Package(pkg) => {
            let joined = pkg
                .segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".");
            format!("Package({joined})")
        }
        CompletionCandidateKind::Extension { member_index, .. } => {
            format!("Extension(#{member_index})")
        }
    }
}
