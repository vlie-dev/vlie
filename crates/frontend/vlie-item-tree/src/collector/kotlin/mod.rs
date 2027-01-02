// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin ItemTree extraction.

use std::sync::Arc;

use rowan::NodeOrToken;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::ImportSpan;
use crate::collector::{
    ImportItem, Item, ItemTreeCollector, Name, PackageName, collect_qualified_name, types,
};

pub(in crate::collector) mod annot;
pub(super) mod decl;
pub(super) mod modifiers;
mod synthetic;

use self::annot::kt_annotation_entries;
use self::decl::{
    collect_class, collect_function, collect_object, collect_property, collect_typealias,
};

/// Walk a Kotlin `KT_SOURCE_FILE` CST root and populate the collector.
pub(super) fn collect_kotlin(col: &mut ItemTreeCollector, root: &SyntaxNode) {
    for child in root.children() {
        match child.kind() {
            // Only the annotations with the target `file` stand alone.
            SyntaxKind::KT_ANNOTATION => {
                col.file_annotations.extend(kt_annotation_entries(&child));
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
                if let Some(item) = collect_object(col, &child) {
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
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) => {
                let name = types::ident_text(&n).map(Name::new);
                match n.kind() {
                    SyntaxKind::KT_NAME_REF => path_segs.extend(name),
                    SyntaxKind::KT_NAME => alias = name,
                    _ => {}
                }
            }
            NodeOrToken::Token(t) => is_star |= t.kind() == SyntaxKind::STAR,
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
