// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Import-aliased uses of symbols in Kotlin files.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_item_tree::{ClassItem, ImportItem, Item, ItemTree, MemberItem, TypeAliasItem, TypeRef};
use vlie_hir_queries::{DefKind, Expr};
use vlie_salsa::{Db, TypeId};
use vlie_syntax_kind::SyntaxKind;

use super::{NameRole, Spellings, name_token, resolutions};

/// The uses of `symbol` in the Kotlin `file` by the names its imports give
/// it, `fill` for `import p.pad as fill`, which spell the symbol nowhere.
pub fn aliased_uses(
    db: &dyn Db,
    file: vlie_salsa::SourceFile,
    symbol: &DefKind<'_>,
) -> Vec<rowan::TextRange> {
    if !file.language(db).is_kotlin() {
        return Vec::new();
    }
    let view = crate::navigation::view_of(db, file);
    let Some(spellings) = Spellings::of_in(db, view, symbol) else {
        return Vec::new();
    };
    let aliases: Vec<Spellings> = vlie_item_tree::queries::item_tree(db, file)
        .imports
        .iter()
        .filter_map(|import| match import {
            vlie_item_tree::ImportItem::Named {
                path,
                alias: Some(alias),
                ..
            } if path
                .last()
                .is_some_and(|name| spellings.spells(name.as_str())) =>
            {
                Some(Spellings {
                    own: alias.as_str().into(),
                    projected: Vec::new(),
                    properties: Vec::new(),
                    library_name: None,
                })
            }
            _ => None,
        })
        .collect();
    if aliases.is_empty() {
        return Vec::new();
    }
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let text = file.content(db);
    let mut uses = Vec::new();
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let inference = vlie_inference_bodies::inference(db, func);
        for (ptr, &expr) in body.source_map.expr_sources() {
            if !resolutions(db, view, &body.body, &inference, expr).contains(symbol) {
                continue;
            }
            if ptr.kind() == SyntaxKind::STRING_REF {
                let range = ptr.file_range(body_base);
                if let Some(raw) = text.get(std::ops::Range::<usize>::from(range)) {
                    let name = vlie_parse_queries::identifier_name(raw);
                    if aliases.iter().any(|alias| alias.spells(name)) {
                        uses.push(range);
                    }
                }
                continue;
            }
            let Some(node) = ptr.node_in_file(&root, body_base) else {
                continue;
            };
            uses.extend(
                aliases
                    .iter()
                    .filter_map(|alias| name_token(&node, alias, NameRole::Use))
                    .map(|token| token.text_range()),
            );
        }
    }
    uses.sort_by_key(|range| range.start());
    uses.dedup();
    uses
}

/// The names of the typealiases in the workspace that can stand for `class`,
/// through others and import aliases too. Names alone decide, so one of a
/// typealias of another class of the same name is among them.
pub fn typealias_names(db: &dyn Db, class: TypeId<'_>) -> Vec<SmolStr> {
    let (Some(workspace), Some(own)) = (db.workspace(), class.fqn_ref(db).class_path.last()) else {
        return Vec::new();
    };
    // Each other name with the one that it stands for.
    let mut pairs: Vec<(SmolStr, SmolStr)> = Vec::new();
    for &file in workspace.files(db).iter() {
        db.unwind_if_revision_cancelled();
        let kotlin = |file: &vlie_salsa::SourceFile| file.language(db).is_kotlin();
        let Some(file) = db.lookup_file(file).filter(kotlin) else {
            continue;
        };
        let tree = vlie_item_tree::queries::item_tree(db, file);
        pairs.extend(tree.imports.iter().filter_map(|import| match import {
            ImportItem::Named {
                path,
                alias: Some(alias),
            } => Some((alias.as_str().into(), path.last()?.as_str().into())),
            _ => None,
        }));
        pairs.extend(typealiases(tree).into_iter().filter_map(|alias| {
            match alias.aliased_type.unannotated() {
                TypeRef::Named { name, .. } => {
                    Some((alias.name.as_str().into(), name.as_str().into()))
                }
                _ => None,
            }
        }));
    }
    let mut seen = FxHashSet::from_iter([own.clone()]);
    let mut names = Vec::new();
    let mut pending = vec![own.clone()];
    while let Some(name) = pending.pop() {
        for (alias, _) in pairs.iter().filter(|(_, aliased)| *aliased == name) {
            if seen.insert(alias.clone()) {
                names.push(alias.clone());
                pending.push(alias.clone());
            }
        }
    }
    names
}

/// The typealiases that a file declares, those in its classes too.
fn typealiases(tree: &ItemTree) -> Vec<&TypeAliasItem> {
    let mut found = Vec::new();
    let mut classes: Vec<&ClassItem> = Vec::new();
    for item in tree.items.iter() {
        match item {
            Item::TypeAlias(alias) => found.push(alias),
            Item::Class(class) => classes.push(class),
            _ => {}
        }
    }
    while let Some(class) = classes.pop() {
        for member in class.members.iter() {
            match member {
                MemberItem::TypeAlias(alias) => found.push(alias),
                MemberItem::Nested(class) => classes.push(class),
                _ => {}
            }
        }
    }
    found
}

/// The calls and callable references in the Kotlin `file` that name the
/// constructor `symbol` by one of `names`, those that [`typealias_names`]
/// gives for its class.
pub fn typealiased_uses(
    db: &dyn Db,
    file: vlie_salsa::SourceFile,
    symbol: &DefKind<'_>,
    names: &[SmolStr],
) -> Vec<rowan::TextRange> {
    if !file.language(db).is_kotlin() {
        return Vec::new();
    }
    let view = crate::navigation::view_of(db, file);
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let mut uses = Vec::new();
    for func in crate::navigation::file_bodies(db, file) {
        db.unwind_if_revision_cancelled();
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        for (ptr, &expr) in body.source_map.expr_sources() {
            let (Expr::Call { method_name, .. } | Expr::MethodRef { method_name, .. }) =
                &body.body.exprs[expr]
            else {
                continue;
            };
            if !names.contains(method_name) {
                continue;
            }
            let inference = vlie_inference_bodies::inference(db, func);
            if !resolutions(db, view, &body.body, &inference, expr).contains(symbol) {
                continue;
            }
            let written = Spellings {
                own: method_name.clone(),
                projected: Vec::new(),
                properties: Vec::new(),
                library_name: None,
            };
            uses.extend(
                ptr.node_in_file(&root, body_base)
                    .and_then(|node| name_token(&node, &written, NameRole::Use))
                    .map(|token| token.text_range()),
            );
        }
    }
    uses.sort_by_key(|range| range.start());
    uses.dedup();
    uses
}
