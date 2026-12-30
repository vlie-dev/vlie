// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin syntax the inference walk reads to classify names,
//! recorded from a lowered body by the `body_sites` query, so inference
//! never reads the syntax tree (ADR-0862).

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use text_size::TextRange;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

use crate::IMPLICIT_PARAMETER;
use crate::KotlinSites;
use crate::LocalClassScope;
use crate::ParameterlessLambda;
use crate::{Body, BodySourceMap, Expr, ExprId, InnerClass};

/// The Kotlin sites of `body`, read from `root`, the syntax tree of its file.
pub(crate) fn record<'db>(
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
    body_base: text_size::TextSize,
) -> KotlinSites<'db> {
    let mut sites = KotlinSites::default();
    let node_of = |id| {
        source_map
            .expr_map_back
            .get(id)
            .and_then(|p| p.as_ref())
            .and_then(|p| p.node_in_file(root, body_base))
    };
    let template_of = |id| {
        let ptr = source_map.expr_map_back.get(id)?.as_ref()?;
        let within = ptr.kind == SyntaxKind::STRING_REF
            && root.text_range().contains_range(ptr.file_range(body_base));
        within
            .then(|| {
                root.covering_element(ptr.file_range(body_base))
                    .into_token()?
                    .parent()
            })
            .flatten()
    };
    let mut context_parameters = ContextParameters::default();
    // A lambda literal with no parameter list may take the implicit `it`.
    let parameterless: Vec<(ExprId<'db>, SyntaxNode)> = body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::Lambda { .. }))
        .filter_map(|(id, _)| Some((id, node_of(id)?)))
        .filter(|(_, node)| declares_no_parameter_list(node))
        .collect();
    let mut lambdas = ParameterlessLambdas {
        own: parameterless
            .iter()
            .map(|(id, node)| (node.clone(), *id))
            .collect(),
        seen_inside: FxHashMap::default(),
    };
    for (id, node) in &parameterless {
        let around = lambdas.around(node);
        sites.implicit_parameter_lambdas.insert(*id, around);
    }
    // Both simple names and selections can stand in qualifier position.
    for (id, expr) in body.exprs.iter() {
        let written = match expr {
            Expr::Path(_) | Expr::FieldAccess { .. } => node_of(id),
            _ => None,
        };
        if let Some(node) = &written
            && in_qualifier_position(node)
        {
            sites.qualifier_names.insert(id);
        }
        let path = match expr {
            Expr::Path(path) => path,
            Expr::Call {
                receiver,
                method_name,
                ..
            } => {
                if receiver.is_some() && method_name.as_str() != IMPLICIT_PARAMETER {
                    continue;
                }
                // A safe call's inner call has only its member-name range.
                let node = node_of(id).or_else(|| {
                    let range = source_map.member_name_at(&id, body_base)?;
                    root.covering_element(range).into_token()?.parent()
                });
                if let Some(node) = node {
                    if method_name.as_str() == IMPLICIT_PARAMETER
                        && let Some(lambda) = lambdas.around(&node)
                    {
                        sites.implicit_it.insert(id, lambda);
                    }
                    if receiver.is_none() && context_parameters.names(&node, method_name.as_str()) {
                        sites.context_parameter_names.insert(id);
                    }
                }
                continue;
            }
            _ => continue,
        };
        let [name] = &*path.segments else {
            continue;
        };
        // `"$name"` is a token of its template, no part of a dotted name.
        let Some(node) = written.clone().or_else(|| template_of(id)) else {
            continue;
        };
        if let Some(node) = &written
            && let Some(names) = dotted_names(node)
        {
            sites.dotted_names.insert(id, names);
        }
        if name.as_str() == IMPLICIT_PARAMETER
            && let Some(lambda) = lambdas.around(&node)
        {
            sites.implicit_it.insert(id, lambda);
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
        if let Some(block) = ptr.node_in_file(root, body_base).and_then(|node| {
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
    let anonymous = (0..)
        .zip(&body.anonymous_classes)
        .filter_map(|(index, class)| {
            let node = class
                .declaration_site
                .as_ref()?
                .node_in_file(root, body_base)?;
            Some((InnerClass::Anonymous(index), node))
        });
    let local = (0..).zip(&body.local_classes).filter_map(|(index, class)| {
        let node = class.declaration_site.node_in_file(root, body_base)?;
        Some((InnerClass::Local(index), node))
    });
    sites.class_lambdas = anonymous
        .chain(local)
        .filter_map(|(class, node)| Some((class, lambdas.around(&node)?)))
        .collect();
    sites.local_classes = body
        .local_classes
        .iter()
        .map(|class| {
            let node = class.declaration_site.node_in_file(root, body_base)?;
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

/// The lambdas written without a parameter list around the nodes of a body.
///
/// The names and lambdas inside one lambda ask the same question, so its
/// answer is kept and each lambda's own ancestors are walked once.
struct ParameterlessLambdas<'db> {
    /// The body's own such lambdas.
    own: FxHashMap<SyntaxNode, ExprId<'db>>,
    /// The innermost such lambda a node directly inside each lambda sees,
    /// that lambda itself where it is one.
    seen_inside: FxHashMap<SyntaxNode, Option<ParameterlessLambda<'db>>>,
}

impl<'db> ParameterlessLambdas<'db> {
    /// The innermost lambda written without a parameter list that encloses
    /// `node`, `node` itself left out. A lambda that declares parameters, or
    /// an empty list, hides none of those around it.
    fn around(&mut self, node: &SyntaxNode) -> Option<ParameterlessLambda<'db>> {
        let mut passed = Vec::new();
        let mut found = None;
        for lambda in node
            .ancestors()
            .skip(1)
            .filter(|a| a.kind() == SyntaxKind::KT_LAMBDA_EXPR)
        {
            if let Some(&seen) = self.seen_inside.get(&lambda) {
                found = seen;
                break;
            }
            let parameterless = declares_no_parameter_list(&lambda);
            let own = self.own.get(&lambda).copied();
            passed.push(lambda);
            if parameterless {
                found = Some(own.map_or(ParameterlessLambda::Enclosing, ParameterlessLambda::Own));
                break;
            }
        }
        self.seen_inside
            .extend(passed.into_iter().map(|lambda| (lambda, found)));
        found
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
