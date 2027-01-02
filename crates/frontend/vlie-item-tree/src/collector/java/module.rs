// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java module-info extraction (Java 9+).

use rowan::NodeOrToken;
use vlie_parse_queries::AstNode;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::ast::java::{ModuleDecl, ModuleDirective};
use vlie_syntax_kind::SyntaxKind;

use super::name_node_text;
use crate::collector::{
    ItemTreeCollector, Modifiers, ModuleExports, ModuleItem, ModuleOpens, ModuleProvides,
    ModuleRequires, Name, PackageName, TypeRef, child_nodes, types,
};

pub(super) fn collect_module(col: &mut ItemTreeCollector, node: &SyntaxNode) -> Option<ModuleItem> {
    let ast_id = col.alloc_id();
    col.file_annotations
        .extend(super::attr::java_annotations(node));
    let name_segs = collect_name_ref_segments(node);
    let name = if name_segs.is_empty() {
        Name::new("")
    } else {
        Name::new(
            name_segs
                .iter()
                .map(|n| n.as_str())
                .collect::<Vec<_>>()
                .join("."),
        )
    };

    let mut requires = Vec::new();
    let mut exports = Vec::new();
    let mut opens = Vec::new();
    let mut uses = Vec::new();
    let mut provides = Vec::new();

    // Directives live inside the MODULE_BODY wrapper.
    let body = ModuleDecl::cast(node.clone()).and_then(|d| d.module_body());
    let directive_parent = body.as_ref().map(|b| b.syntax()).unwrap_or(node);
    for directive in child_nodes(directive_parent, SyntaxKind::MODULE_DIRECTIVE) {
        let first_token_text = directive.children_with_tokens().find_map(|c| match c {
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some(t.text().to_owned()),
            _ => None,
        });
        match first_token_text.as_deref() {
            Some("requires") => {
                if let Some(r) = parse_requires(&directive) {
                    requires.push(r);
                }
            }
            Some("exports") => {
                if let Some(e) = parse_exports(&directive) {
                    exports.push(e);
                }
            }
            Some("opens") => {
                if let Some(o) = parse_opens(&directive) {
                    opens.push(o);
                }
            }
            Some("uses") => {
                uses.push(
                    qualified_type_ref(collect_name_ref_segments(&directive))
                        .unwrap_or(TypeRef::Error),
                );
            }
            Some("provides") => {
                if let Some(p) = parse_provides(&directive) {
                    provides.push(p);
                }
            }
            _ => {}
        }
    }

    Some(ModuleItem {
        ast_id,
        name,
        requires: requires.into_boxed_slice(),
        exports: exports.into_boxed_slice(),
        opens: opens.into_boxed_slice(),
        uses: uses.into_boxed_slice(),
        provides: provides.into_boxed_slice(),
    })
}

/// Collect the segments wrapped in direct `NAME_REF` children of `node`,
/// skipping bare contextual keyword tokens (`open`, `module`, `uses`).
fn collect_name_ref_segments(node: &SyntaxNode) -> Vec<Name> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .filter_map(|n| name_node_text(&n))
        .collect()
}

fn parse_requires(node: &SyntaxNode) -> Option<ModuleRequires> {
    let mut modifiers = Modifiers::EMPTY;
    if ModuleDirective::cast(node.clone())
        .and_then(|d| d.static_token())
        .is_some()
    {
        modifiers |= Modifiers::STATIC;
    }
    // The parser wraps every segment of the module's name in a `NAME_REF`
    // node and leaves the modifier `transitive` a bare token, which tells
    // `requires transitive;`, of a module named `transitive`, from it.
    if types::has_ident_token(node, "transitive") {
        modifiers |= Modifiers::TRANSITIVE;
    }
    Some(ModuleRequires {
        module_name: PackageName(nonempty(collect_name_ref_segments(node))?),
        modifiers,
    })
}

fn parse_exports(node: &SyntaxNode) -> Option<ModuleExports> {
    let (package, to) = package_and_targets(node)?;
    Some(ModuleExports { package, to })
}

fn parse_opens(node: &SyntaxNode) -> Option<ModuleOpens> {
    let (package, to) = package_and_targets(node)?;
    Some(ModuleOpens { package, to })
}

/// The package an `exports` or `opens` directive names and the modules after
/// its `to`.
fn package_and_targets(node: &SyntaxNode) -> Option<(PackageName, Box<[PackageName]>)> {
    let (package, targets) = name_and_targets(node, "to");
    Some((
        PackageName(nonempty(package)?),
        targets
            .into_iter()
            .filter_map(nonempty)
            .map(PackageName)
            .collect(),
    ))
}

fn parse_provides(node: &SyntaxNode) -> Option<ModuleProvides> {
    let (service, impls) = name_and_targets(node, "with");
    Some(ModuleProvides {
        service: qualified_type_ref(service)?,
        impls: impls.into_iter().filter_map(qualified_type_ref).collect(),
    })
}

/// The segments of the name a directive starts with, and of each name of the
/// comma-separated list after its bare `separator` word. A name that isn't
/// written has no segment.
fn name_and_targets(node: &SyntaxNode, separator: &str) -> (Vec<Name>, Vec<Vec<Name>>) {
    let mut name = Vec::new();
    let mut targets: Vec<Vec<Name>> = Vec::new();
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                let segments = targets.last_mut().unwrap_or(&mut name);
                segments.extend(name_node_text(&n));
            }
            NodeOrToken::Token(t)
                if t.kind() == SyntaxKind::COMMA
                    || (t.kind() == SyntaxKind::IDENT && t.text() == separator) =>
            {
                targets.push(Vec::new());
            }
            _ => {}
        }
    }
    (name, targets)
}

fn nonempty(segments: Vec<Name>) -> Option<Box<[Name]>> {
    (!segments.is_empty()).then(|| segments.into_boxed_slice())
}

/// The type named by the dotted segments of a module directive, its last
/// segment the simple name and the rest its qualifier; `None` when a recovered
/// directive carries no name segment.
fn qualified_type_ref(mut segs: Vec<Name>) -> Option<TypeRef> {
    let name = segs.pop()?;
    Some(TypeRef::Named {
        qualifier: segs.into_boxed_slice(),
        name,
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: vlie_type_model::Nullability::NotNull,
    })
}
