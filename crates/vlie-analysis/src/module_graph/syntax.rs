// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owned names and source ranges of Java module directives.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

/// The dot-separated source package declared by the root, if present.
pub(crate) fn file_package(root: &SyntaxNode) -> Option<SmolStr> {
    let pkg_decl = root
        .children()
        .find(|c| c.kind() == SyntaxKind::PACKAGE_DECL)?;
    let mut segs = Vec::new();
    for child in pkg_decl.children() {
        if child.kind() == SyntaxKind::NAME_REF
            && let Some(id) = nameref_ident(&child)
        {
            segs.push(id);
        }
    }
    if segs.is_empty() {
        // Fall back to reading raw IDENT tokens (some grammars flatten the name).
        for tok in pkg_decl
            .children_with_tokens()
            .filter_map(|c| c.into_token())
        {
            if tok.kind() == SyntaxKind::IDENT {
                segs.push(SmolStr::new(tok.text()));
            }
        }
    }
    if segs.is_empty() {
        None
    } else {
        Some(SmolStr::new(segs.join(".")))
    }
}

/// The dotted module name of a `MODULE_DECL` (the `NAME_REF`s before the body).
pub(super) fn module_name(node: &SyntaxNode) -> SmolStr {
    let mut segs = Vec::new();
    for child in node.children() {
        if child.kind() == SyntaxKind::MODULE_BODY {
            break;
        }
        if child.kind() == SyntaxKind::NAME_REF
            && let Some(id) = nameref_ident(&child)
        {
            segs.push(id);
        }
    }
    SmolStr::new(segs.join("."))
}

/// The `IDENT` of a `NAME_REF` node.
pub(super) fn nameref_ident(nr: &SyntaxNode) -> Option<SmolStr> {
    nr.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// The directive keyword and its dotted-name operands (each `NAME_REF` run
/// joined by `.`), ignoring `to`/`with`/modifier keywords.
///
/// Two things end an operand run: a keyword `IDENT` (`to`, `with`, a modifier)
/// and a `COMMA`. The comma matters because `to` and `with` take *lists* — JLS
/// §7.7.2 `exports PackageName to ModuleName {, ModuleName}`, §7.7.4
/// `provides TypeName with TypeName {, TypeName}`. Splitting on the keyword
/// alone folded every item of such a list into one dotted pseudo-name
/// (`exports p to b, c, d` yielded the single target `b.c.d`), so a qualified
/// export matched none of the modules it actually named and reported each of
/// them as unable to see the package.
pub(super) fn directive_operands(node: &SyntaxNode) -> (Option<SmolStr>, Vec<SmolStr>) {
    let (keyword, operands) = directive_operand_segments(node);
    let operands = operands
        .into_iter()
        .map(|segments| {
            let names: Vec<&str> = segments.iter().map(|(name, _)| name.as_str()).collect();
            SmolStr::new(names.join("."))
        })
        .collect();
    (keyword, operands)
}

/// The directive keyword and its operands as [`directive_operands`] splits
/// them, each operand as its segments with their ranges.
pub(super) fn directive_operand_segments(
    node: &SyntaxNode,
) -> (Option<SmolStr>, Vec<Vec<(SmolStr, rowan::TextRange)>>) {
    let mut keyword: Option<SmolStr> = None;
    let mut operands: Vec<Vec<(SmolStr, rowan::TextRange)>> = Vec::new();
    let mut current: Vec<(SmolStr, rowan::TextRange)> = Vec::new();
    for child in node.children_with_tokens() {
        if let Some(t) = child.as_token() {
            if t.kind() == SyntaxKind::IDENT || t.kind() == SyntaxKind::COMMA {
                if keyword.is_none() && t.kind() == SyntaxKind::IDENT {
                    keyword = Some(SmolStr::new(t.text()));
                }
                if !current.is_empty() {
                    operands.push(std::mem::take(&mut current));
                }
            }
        } else if let Some(n) = child.as_node()
            && n.kind() == SyntaxKind::NAME_REF
            && let Some(id) = nameref_ident(n)
        {
            current.push((id, n.text_range()));
        }
    }
    if !current.is_empty() {
        operands.push(current);
    }
    (keyword, operands)
}

/// Whether a directive carries the modifier `word` (`requires transitive m`):
/// a token of the directive itself, since every module name is a `NAME_REF`
/// node, so a module that happens to be named `transitive` isn't mistaken
/// for the modifier.
pub(super) fn directive_has_modifier(node: &SyntaxNode, word: &str) -> bool {
    node.children_with_tokens()
        .filter_map(|c| c.into_token())
        .any(|t| t.text() == word)
}

/// Split a directive's operands into its subject and following targets
/// (the `to` or `with` clause).
pub(super) fn split_operands(operands: &[SmolStr]) -> Option<(SmolStr, Vec<SmolStr>)> {
    let (subject, targets) = operands.split_first()?;
    Some((subject.clone(), targets.to_vec()))
}

/// The range of a directive's first operand, from its first name segment to
/// the last one before a `to` or `with`.
pub(super) fn first_operand_range(directive: &SyntaxNode) -> Option<rowan::TextRange> {
    let mut range: Option<rowan::TextRange> = None;
    let mut seen_keyword = false;
    for child in directive.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                if seen_keyword && range.is_some() {
                    break;
                }
                seen_keyword = true;
            }
            rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                let ident = n
                    .children_with_tokens()
                    .filter_map(|c| c.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)?;
                range = Some(match range {
                    Some(r) => r.cover(ident.text_range()),
                    None => ident.text_range(),
                });
            }
            _ => {}
        }
    }
    range
}

/// The target modules of an `exports ... to` or `opens ... to`, each with
/// its range.
pub(super) fn qualified_targets(directive: &SyntaxNode) -> Vec<(SmolStr, rowan::TextRange)> {
    let mut targets: Vec<(Vec<SmolStr>, rowan::TextRange)> = Vec::new();
    let mut listing = false;
    let mut open = false;
    for child in directive.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT && t.text() == "to" => {
                listing = true;
            }
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COMMA => open = false,
            rowan::NodeOrToken::Node(n) if listing && n.kind() == SyntaxKind::NAME_REF => {
                let Some(ident) = nameref_ident(&n) else {
                    continue;
                };
                match targets.last_mut() {
                    Some((segments, range)) if open => {
                        segments.push(ident);
                        *range = range.cover(n.text_range());
                    }
                    _ => {
                        targets.push((vec![ident], n.text_range()));
                        open = true;
                    }
                }
            }
            _ => {}
        }
    }
    targets
        .into_iter()
        .map(|(segments, range)| (SmolStr::new(segments.join(".")), range))
        .collect()
}

/// The range of a module declaration's `module` keyword, where javac
/// reports what it finds wrong with the declaration as a whole.
pub(super) fn module_keyword_range(module_decl: &SyntaxNode) -> rowan::TextRange {
    module_decl
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT && t.text() == "module")
        .map_or_else(|| module_decl.text_range(), |t| t.text_range())
}
