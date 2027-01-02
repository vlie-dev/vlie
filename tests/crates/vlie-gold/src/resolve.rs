// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolution, visible-names, and import-map stages for the gold writer.
//!
//! Shared fixture resolver for the gold and integration test crates.

use std::fmt::Write;

use vlie_declaration_index::{ClassViewKey, TypeAliasLoc};
use vlie_declaration_types::ItemLoc;
use vlie_declarations_kotlin::{AliasError, ExpandedAliasType, ExpandedTypeArg};
use vlie_diagnostics::Diagnostic;
use vlie_hir_queries::FunctionLoc;
use vlie_item_tree::{ClassItem, Item, ItemTree, MemberItem};
use vlie_name_completion::CompletionCandidateKind;
use vlie_name_completion::visible_names_at;
use vlie_name_resolution::types::{
    ImportTarget, Namespace, PathResolution, ResolvedName, StarImportSource,
};
use vlie_name_resolution::{FileImportMap, file_import_map, resolve_name_in_body, resolve_path};
use vlie_salsa::{SourceFile, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::Nullability;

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

    writeln!(s, "\n## FileImportMap").expect("rendering gold text into a String");
    writeln!(s, "language: {:?}", map.language).expect("rendering gold text into a String");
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
    writeln!(s, "package: {package_str}").expect("rendering gold text into a String");

    writeln!(s, "\nexplicit:").expect("rendering gold text into a String");
    let mut keys: Vec<&smol_str::SmolStr> = map.explicit.keys().collect();
    keys.sort();
    for key in keys {
        let targets = &map.explicit[key];
        for target in targets {
            writeln!(s, "  {key} -> {}", format_target(db, target))
                .expect("rendering gold text into a String");
        }
    }

    writeln!(s, "\non_demand:").expect("rendering gold text into a String");
    for star in &map.on_demand {
        writeln!(s, "  {}", format_star_source(&star.source))
            .expect("rendering gold text into a String");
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
            let index = shown_index(db, *owner, *member_index);
            format!("Member(<owner>, member_index: {index})")
        }
        ImportTarget::TypeAlias(_) => "TypeAlias(<resolved>)".to_string(),
        ImportTarget::Unresolved => "Unresolved".to_string(),
    }
}

/// A member's index in its owner, or `<classpath>` for a library's: the order
/// of a class file's members is that of the JDK or library build the machine
/// has, while a source owner's is that of the fixture's text.
fn shown_index(db: &dyn vlie_salsa::Db, owner: TypeId<'_>, member_index: u32) -> String {
    if is_library_type(db, owner) {
        "<classpath>".to_string()
    } else {
        member_index.to_string()
    }
}

/// Whether `owner` is declared outside the workspace: in a class file, or as a
/// modeled Kotlin builtin.
fn is_library_type(db: &dyn vlie_salsa::Db, owner: TypeId<'_>) -> bool {
    matches!(
        owner.origin(db),
        vlie_salsa::DeclOrigin::Bytecode | vlie_salsa::DeclOrigin::Error
    )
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
    let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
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
    let bws = vlie_hir_queries::function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let mut s = String::new();
    writeln!(s, "\n## Resolution").expect("rendering gold text into a String");

    for (expr_id, expr) in bws.body.exprs.iter() {
        let scope = bws
            .scopes
            .expr_scopes
            .get(&expr_id)
            .copied()
            .unwrap_or(bws.scopes.root);

        match expr {
            vlie_hir_queries::Expr::Path(p) if p.segments.len() == 1 => {
                let result = resolve_name_in_body(
                    db.db(),
                    &map,
                    func,
                    &bws,
                    scope,
                    &p.segments[0],
                    Namespace::Both,
                    &vlie_inference_bodies::InferredFacts,
                );
                let found = format_resolved_list(db.db(), &result);
                writeln!(s, "{} -> {found}", p.segments[0])
                    .expect("rendering gold text into a String");
            }
            vlie_hir_queries::Expr::FieldAccess { receiver, name } => {
                if let Some(mut segments) = flatten_path(&bws.body, *receiver) {
                    segments.push(name.clone());
                    let joined = segments
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    let path = vlie_hir_queries::Path {
                        segments: segments.into_boxed_slice(),
                    };
                    let result = resolve_path(
                        db.db(),
                        &map,
                        func,
                        &bws,
                        scope,
                        &path,
                        &vlie_inference_bodies::InferredFacts,
                    );
                    let found = format_path_resolution(db.db(), &result);
                    writeln!(s, "{joined} -> {found}").expect("rendering gold text into a String");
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
    let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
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
    let bws = vlie_hir_queries::function_body(db.db(), func);
    [Namespace::Value, Namespace::Type]
        .into_iter()
        .map(|ns| {
            let mut section = String::new();
            writeln!(section, "\n## VisibleNames ({ns:?})")
                .expect("rendering gold text into a String");
            for c in visible_names_at(
                db.db(),
                func,
                bws.scopes.root,
                ns,
                None,
                &vlie_inference_bodies::InferredFacts,
            )
            .iter()
            .filter(|c| !from_library(db.db(), &c.kind))
            {
                writeln!(section, "  {} ({})", c.name, format_candidate_kind(&c.kind))
                    .expect("rendering gold text into a String");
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
    is_library_type(db, owner)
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
    body: &vlie_hir_queries::Body<'_>,
    expr_id: vlie_hir_queries::ExprId<'_>,
) -> Option<Vec<smol_str::SmolStr>> {
    match &body.exprs[expr_id] {
        vlie_hir_queries::Expr::Path(p) if p.segments.len() == 1 => {
            Some(vec![p.segments[0].clone()])
        }
        vlie_hir_queries::Expr::FieldAccess { receiver, name } => {
            let mut segments = flatten_path(body, *receiver)?;
            segments.push(name.clone());
            Some(segments)
        }
        _ => None,
    }
}

fn format_resolved_list(db: &dyn vlie_salsa::Db, results: &[ResolvedName<'_>]) -> String {
    if results.is_empty() {
        return "<unresolved>".to_string();
    }
    results
        .iter()
        .map(|name| format_resolved_name(db, name))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_resolved_name(db: &dyn vlie_salsa::Db, name: &ResolvedName<'_>) -> String {
    match name {
        ResolvedName::Local(_) => "Local".to_string(),
        ResolvedName::Captured { .. } => "Captured".to_string(),
        ResolvedName::Type(_) => "Type".to_string(),
        ResolvedName::Member {
            owner,
            member_index,
        } => format!("Member(#{})", shown_index(db, *owner, *member_index)),
        ResolvedName::Extension {
            receiver,
            member_index,
        } => format!("Extension(#{})", shown_index(db, *receiver, *member_index)),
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

fn format_path_resolution(db: &dyn vlie_salsa::Db, res: &PathResolution<'_>) -> String {
    match res {
        PathResolution::Resolved(candidates) => format_resolved_list(db, candidates),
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
                format_resolved_name(db, resolved_prefix)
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
        CompletionCandidateKind::Extension { member_index, .. } => {
            format!("Extension(#{member_index})")
        }
    }
}

// ── Type aliases ─────────────────────────────────────────────────────────────

/// Render every top-level and member Kotlin `typealias` declared in `sf`,
/// showing its expanded right-hand side. Returns an empty string when `sf`
/// declares no typealiases, leaving non-typealias resolve golds untouched.
pub fn run_type_aliases(db: &TestDb, sf: SourceFile) -> String {
    let db = db.db();
    if !sf.language(db).is_kotlin() {
        return String::new();
    }
    let file_id = sf.file_id(db);
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let view = ClassViewKey::of_file(db, file_id);
    let package = tree
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();

    let mut lines: Vec<String> = Vec::new();
    for (item_index, item) in tree.items.iter().enumerate() {
        match item {
            Item::TypeAlias(alias) => {
                let loc = TypeAliasLoc::Source {
                    file: file_id,
                    item_index: item_index as u32,
                };
                lines.push(format_alias_line(
                    db,
                    file_id,
                    alias.name.as_str(),
                    &alias.type_params,
                    loc,
                ));
            }
            Item::Class(class) => {
                let Some(class_name) = class.name.as_ref() else {
                    continue;
                };
                let Some(owner) = vlie_declaration_index::resolve_type_id_from(
                    db,
                    file_id,
                    &package,
                    class_name.as_str(),
                ) else {
                    continue;
                };
                collect_class_aliases(
                    db,
                    view,
                    file_id,
                    owner,
                    class,
                    class_name.as_str(),
                    &mut lines,
                );
            }
            _ => {}
        }
    }

    if lines.is_empty() {
        return String::new();
    }
    let mut s = String::new();
    let _ = writeln!(s, "\n## TypeAliases");
    for line in lines {
        let _ = writeln!(s, "  {line}");
    }
    s
}

fn collect_class_aliases<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: ClassViewKey<'db>,
    file_id: vlie_salsa::FileId,
    owner: TypeId<'db>,
    class: &ClassItem,
    prefix: &str,
    out: &mut Vec<String>,
) {
    let mut stack: Vec<(TypeId<'db>, &ClassItem, String)> =
        vec![(owner, class, prefix.to_string())];
    while let Some((cur_owner, cur_class, cur_prefix)) = stack.pop() {
        let mut nested: Vec<(TypeId<'db>, &ClassItem, String)> = Vec::new();
        for (member_index, member) in cur_class.members.iter().enumerate() {
            match member {
                MemberItem::TypeAlias(alias) => {
                    let loc = TypeAliasLoc::Member {
                        owner: cur_owner,
                        index: member_index as u32,
                    };
                    let label = format!("{cur_prefix}.{}", alias.name.as_str());
                    out.push(format_alias_line(
                        db,
                        file_id,
                        &label,
                        &alias.type_params,
                        loc,
                    ));
                }
                MemberItem::Nested(child) => {
                    if let Some(name) = child.name.as_ref()
                        && let Some(child_id) = vlie_declaration_index::declared_nested_type_id_in(
                            db,
                            view,
                            cur_owner,
                            name.as_str(),
                        )
                    {
                        nested.push((child_id, child, format!("{cur_prefix}.{}", name.as_str())));
                    }
                }
                _ => {}
            }
        }
        stack.extend(nested.into_iter().rev());
    }
}

fn format_alias_line<'db>(
    db: &'db dyn vlie_salsa::Db,
    file_id: vlie_salsa::FileId,
    label: &str,
    params: &[vlie_item_tree::TypeParam],
    loc: TypeAliasLoc<'db>,
) -> String {
    let mut header = label.to_string();
    if !params.is_empty() {
        header.push('<');
        for (i, param) in params.iter().enumerate() {
            if i > 0 {
                header.push_str(", ");
            }
            header.push_str(param.name.as_str());
        }
        header.push('>');
    }
    let rhs = match vlie_declarations_kotlin::expanded_alias_decl(db, file_id, loc) {
        Some(expanded) => {
            let mut budget = 128usize;
            format_expanded_alias_type_bounded(db, &expanded.body, &mut budget).unwrap_or_else(
                || {
                    format!(
                        "<dag: {} nodes, depth {}>",
                        expanded.body.unique_node_count(),
                        expanded.body.max_depth()
                    )
                },
            )
        }
        None => "<none>".to_string(),
    };
    format!("{header} = {rhs}")
}

fn format_expanded_alias_type_bounded(
    db: &dyn vlie_salsa::Db,
    ty: &ExpandedAliasType<'_>,
    budget: &mut usize,
) -> Option<String> {
    *budget = budget.checked_sub(1)?;
    match ty {
        ExpandedAliasType::Class {
            type_id,
            args,
            outer,
            nullable,
        } => {
            let fqn = type_id.fqn(db);
            let mut out = String::new();
            if let Some(outer_ty) = outer {
                out.push('(');
                out.push_str(&format_expanded_alias_type_bounded(db, outer_ty, budget)?);
                out.push_str(").");
                if let Some(simple) = fqn.class_path.last() {
                    out.push_str(simple.as_str());
                }
            } else {
                if !fqn.package.is_empty() {
                    out.push_str(fqn.package.as_str());
                    out.push('.');
                }
                for (i, seg) in fqn.class_path.iter().enumerate() {
                    if i > 0 {
                        out.push('.');
                    }
                    out.push_str(seg.as_str());
                }
            }
            if !args.is_empty() {
                push_expanded_args(db, &mut out, args, budget)?;
            }
            if *nullable == Nullability::Nullable {
                out.push('?');
            }
            Some(out)
        }
        ExpandedAliasType::AliasParam { name, nullable, .. } => {
            let mut out = name.as_str().to_string();
            if *nullable == Nullability::Nullable {
                out.push('?');
            }
            Some(out)
        }
        ExpandedAliasType::EnclosingTypeParam {
            owner,
            name,
            nullable,
            ..
        } => {
            let fqn = owner.fqn(db);
            let mut out = String::new();
            if !fqn.package.is_empty() {
                out.push_str(fqn.package.as_str());
                out.push('.');
            }
            for (i, seg) in fqn.class_path.iter().enumerate() {
                if i > 0 {
                    out.push('.');
                }
                out.push_str(seg.as_str());
            }
            out.push_str("::");
            out.push_str(name.as_str());
            if *nullable == Nullability::Nullable {
                out.push('?');
            }
            Some(out)
        }
        ExpandedAliasType::Function(func) => {
            let mut out = String::new();
            if func.nullable == Nullability::Nullable {
                out.push('(');
            }
            if !func.context.is_empty() {
                out.push_str("context(");
                for (i, c) in func.context.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&format_expanded_alias_type_bounded(db, c, budget)?);
                }
                out.push_str(") ");
            }
            if func.suspend {
                out.push_str("suspend ");
            }
            if let Some(r) = &func.receiver {
                out.push_str(&format_expanded_alias_type_bounded(db, r, budget)?);
                out.push('.');
            }
            out.push('(');
            for (i, p) in func.params.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&format_expanded_alias_type_bounded(db, p, budget)?);
            }
            out.push_str(") -> ");
            out.push_str(&format_expanded_alias_type_bounded(db, &func.ret, budget)?);
            if func.nullable == Nullability::Nullable {
                out.push_str(")?");
            }
            Some(out)
        }
        ExpandedAliasType::Array { element, nullable } => {
            let mut out = format!(
                "{}[]",
                format_expanded_alias_type_bounded(db, element, budget)?
            );
            if *nullable == Nullability::Nullable {
                out.push('?');
            }
            Some(out)
        }
        ExpandedAliasType::Primitive(p) => Some(format!("{p:?}")),
        ExpandedAliasType::DefinitelyNonNull(inner) => Some(format!(
            "{} & Any",
            format_expanded_alias_type_bounded(db, inner, budget)?
        )),
        ExpandedAliasType::Intersection(parts) => {
            let mut rendered = Vec::with_capacity(parts.len());
            for p in parts.iter() {
                rendered.push(format_expanded_alias_type_bounded(db, p, budget)?);
            }
            Some(rendered.join(" & "))
        }
        ExpandedAliasType::Error(AliasError::Unresolved) => Some("<unresolved>".to_string()),
        ExpandedAliasType::Error(AliasError::Recursive) => Some("<recursive>".to_string()),
        ExpandedAliasType::Error(AliasError::LimitExceeded) => Some("<limit-exceeded>".to_string()),
    }
}

fn push_expanded_args(
    db: &dyn vlie_salsa::Db,
    out: &mut String,
    args: &[ExpandedTypeArg<'_>],
    budget: &mut usize,
) -> Option<()> {
    out.push('<');
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        match arg {
            ExpandedTypeArg::Invariant(ty) => {
                out.push_str(&format_expanded_alias_type_bounded(db, ty, budget)?);
            }
            ExpandedTypeArg::Covariant(ty) => {
                out.push_str("out ");
                out.push_str(&format_expanded_alias_type_bounded(db, ty, budget)?);
            }
            ExpandedTypeArg::Contravariant(ty) => {
                out.push_str("in ");
                out.push_str(&format_expanded_alias_type_bounded(db, ty, budget)?);
            }
            ExpandedTypeArg::Star => out.push('*'),
        }
    }
    out.push('>');
    Some(())
}
