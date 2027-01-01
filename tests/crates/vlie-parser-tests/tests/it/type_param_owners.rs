// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Every type parameter list the parsers build, in every diagnostics and
//! layer fixture, well-formed or recovered, sits under a node kind
//! `SyntaxKind::owns_type_param_list` names, so a scope walk that tests only
//! those ancestors misses none (`REQ-8530`).

use std::path::{Path, PathBuf};

use vlie_parse_queries::{AstNode, ParseMode, SyntaxNode, parse_java, parse_kotlin};
use vlie_syntax_kind::SyntaxKind;

/// Every `.java`, `.kt` and `.kts` file under `dir`.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("java" | "kt" | "kts")
        ) {
            out.push(path);
        }
    }
}

/// Each type parameter list in `root` whose parent kind is not an owner.
fn strays(root: &SyntaxNode) -> Vec<(SyntaxKind, SyntaxKind)> {
    root.descendants()
        .filter(|node| {
            matches!(
                node.kind(),
                SyntaxKind::TYPE_PARAM_LIST | SyntaxKind::KT_TYPE_PARAM_LIST
            )
        })
        .filter_map(|list| {
            let parent = list.parent()?.kind();
            (!parent.owns_type_param_list()).then_some((list.kind(), parent))
        })
        .collect()
}

#[test]
fn every_type_param_list_has_an_owning_parent() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut paths = Vec::new();
    for dir in ["tests/diagnostics", "tests/layers"] {
        sources(&root.join(dir), &mut paths);
    }
    assert!(
        paths.len() > 1_000,
        "the fixtures went missing: {}",
        paths.len()
    );
    let mut lists = 0;
    for path in paths {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let tree = match path.extension().and_then(|e| e.to_str()) {
            Some("java") => parse_java(&text, ParseMode::Full).tree().syntax().clone(),
            _ => parse_kotlin(&text, ParseMode::Full).tree().syntax().clone(),
        };
        lists += tree
            .descendants()
            .filter(|node| {
                matches!(
                    node.kind(),
                    SyntaxKind::TYPE_PARAM_LIST | SyntaxKind::KT_TYPE_PARAM_LIST
                )
            })
            .count();
        assert_eq!(strays(&tree), [], "{}", path.display());
    }
    assert!(
        lists > 100,
        "the fixtures hold few type parameter lists: {lists}"
    );
}
