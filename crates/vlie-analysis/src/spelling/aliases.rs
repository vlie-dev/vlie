// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Import-aliased uses of symbols in Kotlin files.

use vlie_common::SyntaxKind;
use vlie_hir::DefKind;
use vlie_salsa::Db;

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
    let aliases: Vec<Spellings> = vlie_def::queries::item_tree(db, file)
        .imports
        .iter()
        .filter_map(|import| match import {
            vlie_def::ImportItem::Named {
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
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let text = file.content(db);
    let mut uses = Vec::new();
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        let body_base = vlie_hir::body_base_offset(db, func);
        let inference = vlie_infer::inference(db, func);
        for (ptr, &expr) in body.source_map.expr_sources() {
            if !resolutions(db, view, &body.body, &inference, expr).contains(symbol) {
                continue;
            }
            if ptr.kind() == SyntaxKind::STRING_REF {
                let range = ptr.file_range(body_base);
                if let Some(raw) = text.get(std::ops::Range::<usize>::from(range)) {
                    let name = vlie_parser::identifier_name(raw);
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
