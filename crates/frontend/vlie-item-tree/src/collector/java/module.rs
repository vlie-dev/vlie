// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java module-info extraction (Java 9+).

use rowan::NodeOrToken;
use vlie_parse_queries::AstNode;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::ast::java::{ModuleDecl, ModuleDirective};
use vlie_syntax_kind::SyntaxKind;

use super::class::is_java_type;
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
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                Some(vlie_parse_queries::identifier_token_name(&t).to_string())
            }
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
                let type_ref = directive
                    .children()
                    .find(|c| is_java_type(c.kind()))
                    .map(|n| types::java_type_ref(&n))
                    .or_else(|| qualified_type_ref(collect_name_ref_segments(&directive)))
                    .unwrap_or(TypeRef::Error);
                uses.push(type_ref);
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

/// Extract the identifier inside a `NAME_REF` node.
fn name_ref_ident(node: &SyntaxNode) -> Option<Name> {
    node.children_with_tokens().find_map(|c| match c {
        NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
            Some(Name::new(vlie_parse_queries::identifier_token_name(&t)))
        }
        _ => None,
    })
}

/// Collect the segments wrapped in direct `NAME_REF` children of `node`,
/// skipping bare contextual keyword tokens (`open`, `module`, `uses`).
fn collect_name_ref_segments(node: &SyntaxNode) -> Vec<Name> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .filter_map(|n| name_ref_ident(&n))
        .collect()
}

pub(super) fn parse_requires(node: &SyntaxNode) -> Option<ModuleRequires> {
    let mut modifiers = Modifiers::EMPTY;
    if ModuleDirective::cast(node.clone())
        .and_then(|d| d.static_token())
        .is_some()
    {
        modifiers |= Modifiers::STATIC;
    }
    let mut name_segs: Vec<Name> = Vec::new();
    for child in node.children_with_tokens() {
        match child {
            // The parser wraps every module-name segment in a `NAME_REF` node;
            // the contextual `transitive` modifier is bumped as a bare `IDENT`
            // token, so `requires transitive;` (a module literally named
            // `transitive`) stays unambiguous.
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                if let Some(name) = name_ref_ident(&n) {
                    name_segs.push(name);
                }
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                match vlie_parse_queries::identifier_token_name(&t).as_str() {
                    "transitive" if name_segs.is_empty() => modifiers |= Modifiers::TRANSITIVE,
                    "requires" => {}
                    s => name_segs.push(Name::new(s)),
                }
            }
            _ => {}
        }
    }
    if name_segs.is_empty() {
        return None;
    }
    Some(ModuleRequires {
        module_name: PackageName(name_segs.into_boxed_slice()),
        modifiers,
    })
}

pub(super) fn parse_exports(node: &SyntaxNode) -> Option<ModuleExports> {
    collect_module_package_and_to(node).map(|(pkg, to)| ModuleExports { package: pkg, to })
}

pub(super) fn parse_opens(node: &SyntaxNode) -> Option<ModuleOpens> {
    collect_module_package_and_to(node).map(|(pkg, to)| ModuleOpens { package: pkg, to })
}

pub(super) fn collect_module_package_and_to(
    node: &SyntaxNode,
) -> Option<(PackageName, Box<[PackageName]>)> {
    let mut segs: Vec<Name> = Vec::new();
    let mut in_to = false;
    let mut to_segs: Vec<Name> = Vec::new();
    let mut to_list: Vec<PackageName> = Vec::new();

    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                if let Some(name) = name_ref_ident(&n) {
                    if in_to {
                        to_segs.push(name);
                    } else {
                        segs.push(name);
                    }
                }
            }
            NodeOrToken::Token(t) => match t.kind() {
                SyntaxKind::IDENT => match vlie_parse_queries::identifier_token_name(&t).as_str() {
                    "to" if !in_to => in_to = true,
                    "exports" | "opens" => {}
                    s => {
                        if in_to {
                            to_segs.push(Name::new(s));
                        } else {
                            segs.push(Name::new(s));
                        }
                    }
                },
                SyntaxKind::COMMA if in_to && !to_segs.is_empty() => {
                    to_list.push(PackageName(std::mem::take(&mut to_segs).into_boxed_slice()));
                }
                _ => {}
            },
            _ => {}
        }
    }
    if in_to && !to_segs.is_empty() {
        to_list.push(PackageName(to_segs.into_boxed_slice()));
    }

    if segs.is_empty() {
        return None;
    }
    Some((
        PackageName(segs.into_boxed_slice()),
        to_list.into_boxed_slice(),
    ))
}

pub(super) fn parse_provides(node: &SyntaxNode) -> Option<ModuleProvides> {
    let mut service_segs: Vec<Name> = Vec::new();
    let mut in_with = false;
    let mut impl_segs: Vec<Name> = Vec::new();
    let mut impls: Vec<TypeRef> = Vec::new();

    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                if let Some(name) = name_ref_ident(&n) {
                    if in_with {
                        impl_segs.push(name);
                    } else {
                        service_segs.push(name);
                    }
                }
            }
            NodeOrToken::Token(t) => match t.kind() {
                SyntaxKind::IDENT => match vlie_parse_queries::identifier_token_name(&t).as_str() {
                    "provides" => {}
                    "with" if !in_with => in_with = true,
                    s => {
                        if in_with {
                            impl_segs.push(Name::new(s));
                        } else {
                            service_segs.push(Name::new(s));
                        }
                    }
                },
                SyntaxKind::COMMA if in_with => {
                    impls.extend(qualified_type_ref(std::mem::take(&mut impl_segs)));
                }
                _ => {}
            },
            _ => {}
        }
    }
    if in_with {
        impls.extend(qualified_type_ref(impl_segs));
    }

    let service = qualified_type_ref(service_segs)?;
    Some(ModuleProvides {
        service,
        impls: impls.into_boxed_slice(),
    })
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
