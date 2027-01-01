// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java invocation and explicit type argument diagnostic sites.

use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::javac_tree_position;
use vlie_syntax_kind::SyntaxKind;

use crate::{BodySourceMap, ExprId};
use crate::{ExplicitTypeArgument, JavaSites};

use super::javac_site;

/// Where javac's trees for the invocation `id`, written as `node`, and for
/// each of its arguments, with the parentheses around it, stand.
pub(super) fn record_invocation<'db>(
    sites: &mut JavaSites<'db>,
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
    id: ExprId<'db>,
    node: Option<&SyntaxNode>,
    args: &[ExprId<'db>],
    body_base: text_size::TextSize,
) {
    if args.is_empty() {
        return;
    }
    if let Some(node) = node {
        let position = if node.kind() == SyntaxKind::YIELD_STMT {
            source_map
                .invocation_site_at(&id, body_base)
                .map_or_else(|| javac_tree_position(node), |range| range.start())
        } else {
            javac_tree_position(node)
        };
        sites.invocation_positions.insert(id, position);
    }
    for &arg in args {
        let Some(mut node) = source_map
            .expr_map_back
            .get(arg)
            .and_then(|p| p.as_ref())
            .and_then(|p| p.node_in_file(root, body_base))
        else {
            continue;
        };
        while let Some(paren) = node.parent().filter(|p| p.kind() == SyntaxKind::PAREN_EXPR) {
            // The outer parentheses of a legacy yield call are its
            // argument list, not parentheses written around its argument.
            if paren
                .parent()
                .is_some_and(|p| p.kind() == SyntaxKind::YIELD_STMT)
            {
                break;
            }
            node = paren;
        }
        sites.argument_sites.insert(arg, javac_site(root, &node));
    }
}

/// The explicit type arguments `node` writes in a type argument list of
/// its own.
pub(super) fn record_type_arguments<'db>(
    sites: &mut JavaSites<'db>,
    root: &SyntaxNode,
    id: ExprId<'db>,
    node: Option<&SyntaxNode>,
) {
    let Some(list) =
        node.and_then(|n| n.children().find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST))
    else {
        return;
    };
    let arguments: Box<[ExplicitTypeArgument]> = list
        .children()
        .filter(|c| c.kind() == SyntaxKind::TYPE_ARG)
        .enumerate()
        .filter_map(|(index, arg)| {
            let type_node = arg.children().next()?;
            Some(ExplicitTypeArgument {
                index,
                type_ref: vlie_item_tree::java_type_ref(&type_node),
                site: javac_site(root, &type_node),
            })
        })
        .collect();
    if !arguments.is_empty() {
        sites.explicit_type_arguments.insert(id, arguments);
    }
}
