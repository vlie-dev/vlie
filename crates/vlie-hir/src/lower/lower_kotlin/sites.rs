// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin syntax the inference walk reads to classify a simple name,
//! recorded from a lowered body by the `body_sites` query, so inference
//! never reads the syntax tree (ADR-0862).

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use text_size::TextRange;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

use crate::source_map::KotlinSites;
use crate::source_map::LocalClassScope;
use crate::{Body, BodySourceMap, Expr, ExprId};

/// The Kotlin sites of `body`, read from `root`, the syntax tree of its file.
pub(crate) fn record<'db>(
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
) -> KotlinSites<'db> {
    let mut sites = KotlinSites::default();
    let node_of = |id| {
        source_map
            .expr_map_back
            .get(id)
            .and_then(|p| p.as_ref())
            .and_then(|p| p.to_node(root))
    };
    let template_of = |id| {
        let ptr = source_map.expr_map_back.get(id)?.as_ref()?;
        let within =
            ptr.kind == SyntaxKind::STRING_REF && root.text_range().contains_range(ptr.range);
        within
            .then(|| root.covering_element(ptr.range).into_token()?.parent())
            .flatten()
    };
    let mut context_parameters = ContextParameters::default();
    let mut implicit_lambdas = ImplicitLambdas::default();
    // A lambda literal with no parameter list may take the implicit `it`.
    for (id, expr) in body.exprs.iter() {
        if matches!(expr, Expr::Lambda { .. })
            && node_of(id).is_some_and(|node| declares_no_parameter_list(&node))
        {
            sites.implicit_parameter_lambdas.insert(id);
        }
    }
    // Inference classifies only a simple name from the syntax.
    for (id, expr) in body.exprs.iter() {
        // `it()` has no expression for its callee, so the call stands for it.
        if let Expr::Call {
            receiver: None,
            method_name,
            ..
        } = expr
            && method_name.as_str() == "it"
            && let Some(node) = node_of(id)
            && let Some(first) = implicit_lambdas.first_use(&node, id)
        {
            sites.implicit_it.insert(id, first);
        }
        let Expr::Path(path) = expr else {
            continue;
        };
        let [name] = &*path.segments else {
            continue;
        };
        // `"$name"` is a token of its template, no part of a dotted name.
        let written = node_of(id);
        let Some(node) = written.clone().or_else(|| template_of(id)) else {
            continue;
        };
        if let Some(node) = &written {
            if in_qualifier_position(node) {
                sites.qualifier_names.insert(id);
            }
            if let Some(names) = dotted_names(node) {
                sites.dotted_names.insert(id, names);
            }
        }
        if name.as_str() == "it"
            && let Some(first) = implicit_lambdas.first_use(&node, id)
        {
            sites.implicit_it.insert(id, first);
        }
        if context_parameters.names(&node, name.as_str()) {
            sites.context_parameter_names.insert(id);
        }
    }
    for (binding, ptr) in source_map.binding_map_back.iter() {
        let Some(ptr) = ptr.as_ref() else {
            continue;
        };
        if !matches!(
            ptr.kind,
            SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_PROPERTY_DECL
                | SyntaxKind::KT_DESTRUCTURING_COMPONENT
        ) {
            continue;
        }
        if let Some(block) = ptr.to_node(root).and_then(|node| {
            node.ancestors().skip(1).find(|parent| {
                matches!(
                    parent.kind(),
                    SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR
                )
            })
        }) {
            sites
                .local_declaration_blocks
                .insert(binding, block.text_range());
        }
    }
    sites.local_classes = body
        .local_classes
        .iter()
        .map(|class| {
            let node = class.declaration_site.to_node(root)?;
            Some(LocalClassScope {
                declared: node.text_range(),
                block: node.parent()?.text_range(),
            })
        })
        .collect();
    sites
}

/// Whether the name `node` is the receiver of a `.`, the callee of a call or
/// the left side of a callable reference, looking through the parentheses
/// that wrap it (`(Foo)::class`).
fn in_qualifier_position(node: &SyntaxNode) -> bool {
    let mut operand = node.clone();
    while let Some(parent) = operand.parent() {
        if parent.children().next().as_ref() != Some(&operand) {
            return false;
        }
        match parent.kind() {
            SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_CALL_EXPR | SyntaxKind::KT_CALLABLE_REF => {
                return true;
            }
            SyntaxKind::KT_PAREN_EXPR => operand = parent,
            _ => return false,
        }
    }
    false
}

/// The first `it` of each lambda that declares no parameter list, which
/// gives it the implicit parameter `it`, and `None` for a lambda that
/// declares one, read once per lambda: a lambda's children are read for its
/// first `it`, not again for each.
#[derive(Default)]
struct ImplicitLambdas<'db> {
    first: FxHashMap<SyntaxNode, Option<ExprId<'db>>>,
}

impl<'db> ImplicitLambdas<'db> {
    /// The first `it` of the nearest lambda around `node`, the name `id`,
    /// when that lambda declares no parameter list.
    fn first_use(&mut self, node: &SyntaxNode, id: ExprId<'db>) -> Option<ExprId<'db>> {
        let lambda = node
            .ancestors()
            .find(|a| a.kind() == SyntaxKind::KT_LAMBDA_EXPR)?;
        *self
            .first
            .entry(lambda)
            .or_insert_with_key(|lambda| declares_no_parameter_list(lambda).then_some(id))
    }
}

/// Whether `node` is a lambda literal written without a parameter list. An
/// explicit empty one, `{ -> x }`, is a `KT_LAMBDA_PARAM_LIST` of no
/// parameters, so it isn't.
fn declares_no_parameter_list(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::KT_LAMBDA_EXPR
        && !node
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_LAMBDA_PARAM_LIST)
}

/// The `context(...)` parameters each node around a name declares, read
/// once per node. A `KT_CONTEXT_RECEIVER_LIST` sits on the declaration,
/// directly or inside its parameter list, and holds one `KT_PARAM` per
/// parameter.
///
/// Every simple name of a body asks about each of its ancestors, the body's
/// block among them, so reading an ancestor's children per name made the
/// recording quadratic in a block's statements; memoized, each node's
/// children are read once and a name costs one lookup per ancestor.
#[derive(Default)]
struct ContextParameters {
    declared: FxHashMap<SyntaxNode, Box<[SmolStr]>>,
}

impl ContextParameters {
    /// Whether `name` names a `context(...)` parameter of a declaration
    /// around `node`.
    fn names(&mut self, node: &SyntaxNode, name: &str) -> bool {
        node.ancestors().any(|declaration| {
            self.declared
                .entry(declaration)
                .or_insert_with_key(declared_context_parameters)
                .iter()
                .any(|declared| declared == name)
        })
    }
}

/// The names of the `context(...)` parameters `declaration` declares.
fn declared_context_parameters(declaration: &SyntaxNode) -> Box<[SmolStr]> {
    let in_parameter_list = declaration
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
        .flat_map(|list| list.children());
    declaration
        .children()
        .chain(in_parameter_list)
        .filter(|c| c.kind() == SyntaxKind::KT_CONTEXT_RECEIVER_LIST)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_PARAM)
        .filter_map(|p| first_ident(&p))
        .collect()
}

/// The first `IDENT` token of a node, unwrapping a `KT_NAME` wrapper — the
/// simple name of a `KT_PARAM` (`a` in `a: String`).
fn first_ident(node: &SyntaxNode) -> Option<SmolStr> {
    if let Some(name) = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME) {
        return name
            .children_with_tokens()
            .filter_map(|c| c.into_token())
            .find(|t| t.kind() == SyntaxKind::IDENT)
            .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())));
    }
    node.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
}

/// The names of the dotted chain the name `node` heads as a `.`'s receiver,
/// `node`'s own first.
fn dotted_names(node: &SyntaxNode) -> Option<Box<[(SmolStr, TextRange)]>> {
    let parent = node.parent()?;
    if parent.kind() != SyntaxKind::KT_DOT_EXPR || parent.children().next().as_ref() != Some(node) {
        return None;
    }
    let mut segments = vec![segment_ident(node)?];
    let mut cur = parent;
    loop {
        if let Some(segment) = segment_ident(&cur) {
            segments.push(segment);
        }
        match cur.parent() {
            Some(p)
                if p.kind() == SyntaxKind::KT_DOT_EXPR
                    && p.children().next().as_ref() == Some(&cur) =>
            {
                cur = p;
            }
            _ => break,
        }
    }
    Some(segments.into())
}

/// The last `KT_NAME_REF` identifier `(text, range)` directly under `node`.
fn segment_ident(node: &SyntaxNode) -> Option<(SmolStr, TextRange)> {
    let name_ref = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
        .last()?;
    let token = name_ref
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)?;
    Some((
        SmolStr::new(vlie_parser::identifier_name(token.text())),
        token.text_range(),
    ))
}
