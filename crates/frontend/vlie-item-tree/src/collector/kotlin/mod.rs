// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin ItemTree extraction.

use std::sync::Arc;

use rowan::NodeOrToken;
use vlie_parse_queries::AstNode;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::ast::kotlin::{KtName, KtNameRef};
use vlie_syntax_kind::SyntaxKind;

use crate::ImportSpan;
use crate::collector::{
    ClassKind, ImportItem, Item, ItemTreeCollector, Name, PackageName, collect_qualified_name,
};

pub(in crate::collector) mod annot;
pub(super) mod decl;
pub(super) mod modifiers;
mod synthetic;

use self::annot::*;
use self::decl::*;

/// Walk a Kotlin `KT_SOURCE_FILE` CST root and populate the collector.
pub(super) fn collect_kotlin(col: &mut ItemTreeCollector, root: &SyntaxNode) {
    for child in root.children() {
        match child.kind() {
            SyntaxKind::KT_ANNOTATION if is_file_target(&child) => {
                for entry in kt_annotation_entries(&child) {
                    col.file_annotations.push(entry);
                }
            }
            SyntaxKind::KT_PACKAGE_DIRECTIVE => collect_package(col, &child),
            SyntaxKind::KT_IMPORT_DIRECTIVE => collect_import(col, &child),
            SyntaxKind::KT_CLASS_DECL => {
                if let Some(item) = collect_class(col, &child) {
                    col.items.push(Item::Class(Arc::new(item)));
                }
            }
            // Companion objects are KT_OBJECT_DECL nodes; collect_object upgrades the
            // ClassKind to CompanionObject when the `companion` modifier is present.
            SyntaxKind::KT_OBJECT_DECL => {
                if let Some(item) = collect_object(col, &child, ClassKind::Object) {
                    col.items.push(Item::Class(Arc::new(item)));
                }
            }
            SyntaxKind::KT_FUN_DECL => {
                if let Some(item) = collect_function(col, &child) {
                    col.items.push(Item::Function(item));
                }
            }
            SyntaxKind::KT_PROPERTY_DECL => {
                if let Some(item) = collect_property(col, &child) {
                    col.items.push(Item::Property(item));
                }
            }
            SyntaxKind::KT_TYPEALIAS_DECL => {
                if let Some(item) = collect_typealias(col, &child) {
                    col.items.push(Item::TypeAlias(item));
                }
            }
            _ => {}
        }
    }
}

// ── Package ──────────────────────────────────────────────────────────────────

fn collect_package(col: &mut ItemTreeCollector, node: &SyntaxNode) {
    let segs = collect_qualified_name(node);
    if !segs.is_empty() {
        col.package = Some(PackageName(segs));
    }
}

// ── Imports ──────────────────────────────────────────────────────────────────

fn collect_import(col: &mut ItemTreeCollector, node: &SyntaxNode) {
    if let Some((item, _)) = import_directive(node) {
        col.imports.push(item);
    }
}

/// The import the `KT_IMPORT_DIRECTIVE` node `node` declares and where it is
/// written, or `None` when it names no path.
pub(crate) fn import_directive(node: &SyntaxNode) -> Option<(ImportItem, ImportSpan)> {
    let mut path_segs: Vec<Name> = Vec::new();
    let mut is_star = false;
    let mut alias: Option<Name> = None;
    let mut after_as = false;
    let mut first_ident = true;

    // Path segments are wrapped in KT_NAME_REF nodes; the alias is a KT_NAME node.
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_NAME_REF => {
                if let Some(name) = KtNameRef::cast(n)
                    .and_then(|nr| nr.ident_token())
                    .map(|t| Name::new(vlie_parse_queries::identifier_name(t.text())))
                {
                    path_segs.push(name);
                }
            }
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_NAME => {
                alias = KtName::cast(n)
                    .and_then(|nm| nm.ident_token())
                    .map(|t| Name::new(vlie_parse_queries::identifier_name(t.text())));
            }
            NodeOrToken::Token(t) => match t.kind() {
                // Un-wrapped fallback: bare IDENT path/alias segments.
                SyntaxKind::IDENT => {
                    if first_ident && t.text() == "import" {
                        first_ident = false;
                        continue;
                    }
                    first_ident = false;
                    if after_as {
                        alias = Some(Name::new(vlie_parse_queries::identifier_name(t.text())));
                        after_as = false;
                    } else {
                        path_segs.push(Name::new(vlie_parse_queries::identifier_name(t.text())));
                    }
                }
                SyntaxKind::KT_AS_KW => after_as = true,
                SyntaxKind::STAR => is_star = true,
                _ => {}
            },
            _ => {}
        }
    }

    if path_segs.is_empty() {
        return None;
    }

    let item = if is_star {
        ImportItem::Star {
            path: path_segs.into_boxed_slice(),
        }
    } else {
        ImportItem::Named {
            path: path_segs.into_boxed_slice(),
            alias,
        }
    };
    let span = node.text_range();
    Some((
        item,
        ImportSpan {
            span,
            selected_at: span.start(),
            selectors: Box::default(),
        },
    ))
}
