// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Java syntax the inference walk's diagnostics read, recorded from a
//! lowered body by the `body_sites` query, so inference reads owned ranges
//! and never the syntax tree (ADR-0862).

mod declarations;
mod invocation;
mod named_class;

use smol_str::SmolStr;
use text_size::{TextRange, TextSize};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::{
    catch_clause_header, javac_tree_position, member_selection, significant_range,
};
use vlie_syntax_kind::SyntaxKind;

use crate::{BindingId, Body, BodySourceMap, Expr, ExprId, PatId, Stmt};
use crate::{
    CaseLabelRange, CaseLabelSite, CatchSite, CreationSite, IntersectionCastSite, JavaSites,
    JavacSite, MethodRefSite, SwitchCaseSite,
};

use self::declarations::{
    follows_a_declarator, implicit_variable, inferred_type_variables, local_class,
    local_header_start, safe_varargs, sole_declarator,
};
use self::invocation::{record_invocation, record_type_arguments};
use self::named_class::record_named_classes;

/// The Java sites of `body`, read from `root`, the syntax tree of its file.
pub fn record<'db>(
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
    body_base: TextSize,
) -> JavaSites<'db> {
    let node =
        |id: ExprId<'db>| -> Option<SyntaxNode> { source_map.expr_node(id, root, body_base) };
    let mut sites = JavaSites::default();
    for (&id, &name) in &source_map.member_names {
        let name = crate::source_map::to_file_range(name, body_base);
        let selection = member_selection(root, name);
        if selection != name {
            sites.member_selections.insert(id, selection);
        }
    }
    for (id, expr) in body.exprs.iter() {
        if matches!(
            expr,
            Expr::New { .. }
                | Expr::NewAnonymous { .. }
                | Expr::ArrayNew { .. }
                | Expr::Cast { .. }
                | Expr::TypeCheck { .. }
                | Expr::ClassLiteral(_)
                | Expr::MethodRef { receiver: None, .. }
        ) && let Some(written) = node(id)
        {
            record_named_classes(&mut sites, root, id, &written);
        }
        match expr {
            Expr::Path(_) => {
                let name = source_map.expr_diagnostic_range_at(body, id, body_base);
                let selection = member_selection(root, name);
                if selection != name {
                    sites.member_selections.insert(id, selection);
                }
                if let Some(names) = node(id).and_then(|n| dotted_names(&n)) {
                    sites.dotted_names.insert(id, names);
                }
            }
            Expr::FieldAccess { receiver, .. } => {
                // A pure name chain is an access whose receiver is a name or
                // such a chain: a receiver is lowered, so allocated, before
                // its access. A recovered access with no name of its own
                // breaks the chain.
                if source_map.member_names.contains_key(&id)
                    && (matches!(body.exprs[*receiver], Expr::Path(_))
                        || sites.is_name_chain(receiver))
                {
                    sites.record_name_chain(id);
                }
            }
            Expr::Call { args, .. } => {
                let call = node(id);
                record_invocation(
                    &mut sites,
                    source_map,
                    root,
                    id,
                    call.as_ref(),
                    args,
                    body_base,
                );
                record_type_arguments(&mut sites, root, id, call.as_ref());
            }
            Expr::New { args, .. } | Expr::NewAnonymous { args, .. } => {
                let created = node(id);
                record_invocation(
                    &mut sites,
                    source_map,
                    root,
                    id,
                    created.as_ref(),
                    args,
                    body_base,
                );
                record_type_arguments(&mut sites, root, id, created.as_ref());
                if let Some(created) = created.filter(|n| n.kind() == SyntaxKind::NEW_EXPR) {
                    sites.creations.insert(id, creation(root, &created));
                }
            }
            Expr::Return { value: Some(_), .. } => {
                if let Some(value) = node(id).and_then(|n| n.children().next()) {
                    sites
                        .return_value_positions
                        .insert(id, javac_tree_position(&value));
                }
            }
            Expr::Throw(_) => {
                if let Some(statement) = node(id) {
                    sites
                        .throw_positions
                        .insert(id, javac_tree_position(&statement));
                }
            }
            Expr::MethodRef { .. } => {
                let Some(reference) = node(id) else {
                    continue;
                };
                record_type_arguments(&mut sites, root, id, Some(&reference));
                sites.method_refs.insert(id, method_ref(root, &reference));
            }
            Expr::Cast { .. } => {
                let Some(cast) = node(id) else {
                    continue;
                };
                if cast_type_annotated(&cast) {
                    sites.annotated_casts.insert(id);
                }
                let components: Box<[JavacSite]> = cast
                    .children_with_tokens()
                    .take_while(|e| e.kind() != SyntaxKind::R_PAREN)
                    .filter_map(|e| e.into_node())
                    .filter(|t| super::kind::is_java_type(t.kind()))
                    .map(|t| javac_site(root, &t))
                    .collect();
                let open = cast
                    .children_with_tokens()
                    .find(|e| e.kind() == SyntaxKind::L_PAREN);
                if let Some(open) = open
                    && components.len() > 1
                {
                    let site = IntersectionCastSite {
                        open: open.text_range().start(),
                        components,
                    };
                    sites.intersection_casts.insert(id, site);
                }
            }
            Expr::ClassLiteral(_) => {
                let literal = source_map.expr_diagnostic_range_at(body, id, body_base);
                let last_name = root
                    .text_range()
                    .contains_range(literal)
                    .then(|| root.covering_element(literal).into_node())
                    .flatten()
                    .and_then(|n| {
                        n.descendants_with_tokens()
                            .filter_map(|e| e.into_token())
                            .filter(|t| t.kind() == SyntaxKind::IDENT)
                            .last()
                    })
                    .map(|t| t.text_range());
                if let Some(name) = last_name {
                    sites
                        .class_literal_names
                        .insert(id, member_selection(root, name));
                }
            }
            Expr::Try { catches, .. } => {
                for clause in catches.iter() {
                    let site = catch_site(
                        source_map,
                        root,
                        clause.binding,
                        node(clause.body),
                        body_base,
                    );
                    if site.header.is_some() || !site.alternatives.is_empty() {
                        sites.catch_clauses.insert(clause.body, site);
                    }
                }
            }
            Expr::Lambda { .. } => {
                let Some(lambda) = node(id) else {
                    continue;
                };
                match lambda.children().last().map(|b| b.kind()) {
                    Some(SyntaxKind::TERNARY_EXPR | SyntaxKind::SWITCH_EXPR) => {
                        sites.conditional_lambda_bodies.insert(id);
                    }
                    Some(SyntaxKind::PAREN_EXPR) => {
                        sites.parenthesized_lambda_bodies.insert(id);
                    }
                    _ => {}
                }
                let mut outer = lambda;
                while let Some(paren) = outer
                    .parent()
                    .filter(|p| p.kind() == SyntaxKind::PAREN_EXPR)
                {
                    outer = paren;
                }
                if outer.parent().is_some_and(|parent| match parent.kind() {
                    SyntaxKind::ARG_LIST => true,
                    // Before Java 14, the argument list of the ambiguous
                    // `yield(...)` call is a PAREN_EXPR in the CST.
                    SyntaxKind::YIELD_STMT => source_map
                        .expr_for_node(&parent, body_base)
                        .is_some_and(|call| {
                            matches!(&body.exprs[call],
                            Expr::Call { args, .. } if args.contains(&id))
                        }),
                    _ => false,
                }) {
                    sites.argument_lambdas.insert(id);
                }
            }
            Expr::Match { .. } => {
                if let Some(cases) =
                    node(id).and_then(|switch| switch_cases(source_map, &switch, body_base))
                {
                    sites.switch_cases.insert(id, cases);
                }
            }
            _ => {}
        }
    }
    for (_, stmt) in body.stmts.iter() {
        let Stmt::Let {
            pat,
            type_ref,
            initializer,
            ..
        } = stmt
        else {
            continue;
        };
        // Whether a declared type asks for the initializer's type, as `var`
        // and a processor plugin's `val` do, depends on the release and the
        // plugins, so every local's header is recorded.
        if let Some(start) = local_header_start(source_map, root, *pat, body_base) {
            sites.local_header_starts.insert(*pat, start);
        }
        let typed = type_ref.as_ref().is_some_and(|t| !t.is_var());
        if typed && initializer.is_some() && sole_declarator(source_map, root, *pat, body_base) {
            sites.sole_declarators.insert(*pat);
        }
        let var = type_ref
            .as_ref()
            .is_some_and(|t| t.innermost_element().is_var());
        if var && follows_a_declarator(source_map, root, *pat, body_base) {
            sites.later_var_declarators.insert(*pat);
        }
    }
    for (binding, _) in body.bindings.iter() {
        if let Some(variable) = implicit_variable(source_map, root, binding, body_base) {
            sites.implicit_variables.insert(binding, variable);
        }
    }
    sites.inferred_type_variables =
        inferred_type_variables(body, source_map, root, body_base).into();
    sites.safe_varargs = safe_varargs(body, source_map, root, body_base);
    sites.local_classes = body
        .local_classes
        .iter()
        .map(|class| local_class(root, &class.declaration_site, body_base))
        .collect();
    sites
}

/// Where javac reports about `node`: its range without its surrounding
/// trivia, and its tree's position.
fn javac_site(root: &SyntaxNode, node: &SyntaxNode) -> JavacSite {
    JavacSite {
        range: significant_range(root, node.text_range()),
        at: javac_tree_position(node),
    }
}

fn creation(root: &SyntaxNode, node: &SyntaxNode) -> CreationSite {
    let class_body = node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY);
    CreationSite {
        new_keyword: node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::NEW_KW)
            .map(|t| t.text_range()),
        arguments_end: node
            .children()
            .find(|c| c.kind() == SyntaxKind::ARG_LIST)
            .map(|args| args.text_range().end()),
        class_type: node
            .children()
            .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
            .map(|t| javac_site(root, &t)),
        class_body: class_body.as_ref().map(|body| {
            let first = body
                .first_token()
                .map_or(body.text_range().start(), |t| t.text_range().start());
            (significant_range(root, body.text_range()), first)
        }),
        class_body_brace: class_body.and_then(|body| {
            body.children_with_tokens()
                .find(|e| e.kind() == SyntaxKind::L_BRACE)
                .map(|e| e.text_range())
        }),
    }
}

/// The method reference written as `node`, which is a method reference
/// expression or lies in one.
fn method_ref(root: &SyntaxNode, node: &SyntaxNode) -> MethodRefSite {
    let qualifier = node.children().find(|c| c.kind() != SyntaxKind::ANNOTATION);
    let class_type = qualifier
        .as_ref()
        .and_then(|q| {
            if q.kind() == SyntaxKind::NAME_EXPR {
                q.children()
                    .find(|c| matches!(c.kind(), SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE))
            } else {
                Some(q.clone())
            }
        })
        .and_then(|ty| match ty.kind() {
            SyntaxKind::CLASS_TYPE => Some(ty),
            SyntaxKind::ARRAY_TYPE => ty.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE),
            _ => None,
        });
    let qualifier_type_args = class_type
        .as_ref()
        .is_some_and(|ty| ty.children().any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST));
    let method_type_args = node
        .children_with_tokens()
        .skip_while(|element| element.kind() != SyntaxKind::COLON_COLON)
        .any(|element| element.kind() == SyntaxKind::TYPE_ARG_LIST);
    MethodRefSite {
        qualifier: qualifier.as_ref().map(|q| javac_site(root, q)),
        class_type_qualifier: class_type.is_some(),
        qualifier_type_args,
        method_type_args,
    }
}

fn cast_type_annotated(cast: &SyntaxNode) -> bool {
    cast.children_with_tokens()
        .take_while(|e| e.kind() != SyntaxKind::R_PAREN)
        .filter_map(|e| e.into_node())
        .any(|t| t.descendants().any(|d| d.kind() == SyntaxKind::ANNOTATION))
}

fn catch_site<'db>(
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
    binding: BindingId<'db>,
    block: Option<SyntaxNode>,
    body_base: TextSize,
) -> CatchSite {
    let header = block
        .and_then(|b| b.ancestors().find(|n| n.kind() == SyntaxKind::CATCH_CLAUSE))
        .map(|clause| catch_clause_header(&clause));
    let alternatives: Box<[TextRange]> = source_map
        .catch_keyword_at(&binding, body_base)
        .and_then(|keyword| {
            vlie_parse_queries::positioning::token_at_offset(root, keyword.start())
                .right_biased()
                .and_then(|t| t.parent())
                .filter(|p| p.kind() == SyntaxKind::CATCH_CLAUSE)
        })
        .map(|clause| {
            clause
                .children()
                .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                .map(|c| c.text_range())
                .collect::<Vec<_>>()
        })
        .filter(|ranges| ranges.len() > 1)
        .unwrap_or_default()
        .into();
    CatchSite {
        header,
        alternatives,
    }
}

/// The first node after a case's `when`, its guard.
fn guard_node(case: &SyntaxNode) -> Option<SyntaxNode> {
    let mut after_when = false;
    for e in case.children_with_tokens() {
        match e {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT && t.text() == "when" => {
                after_when = true;
            }
            rowan::NodeOrToken::Token(t)
                if matches!(t.kind(), SyntaxKind::COLON | SyntaxKind::ARROW) =>
            {
                return None;
            }
            rowan::NodeOrToken::Node(n) if after_when => return Some(n),
            _ => {}
        }
    }
    None
}

fn switch_cases<'db>(
    source_map: &BodySourceMap<'db>,
    switch: &SyntaxNode,
    body_base: TextSize,
) -> Option<Box<[SwitchCaseSite<'db>]>> {
    let body = switch
        .children()
        .find(|c| c.kind() == SyntaxKind::SWITCH_BODY)?;
    let pat_at =
        |node: &SyntaxNode| -> Option<PatId<'db>> { source_map.pat_for_node(node, body_base) };
    let cases = body
        .children()
        .filter(|c| matches!(c.kind(), SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE))
        .map(|case| {
            let guard = guard_node(&case);
            let mut labels = Vec::new();
            for e in case.children_with_tokens() {
                match e.kind() {
                    SyntaxKind::ARROW | SyntaxKind::COLON => break,
                    SyntaxKind::IDENT if e.as_token().is_some_and(|t| t.text() == "when") => break,
                    SyntaxKind::DEFAULT_KW => {
                        labels.push(CaseLabelSite::Default(CaseLabelRange(e.text_range())));
                    }
                    SyntaxKind::RECORD_PATTERN | SyntaxKind::UNNAMED_PATTERN => {}
                    SyntaxKind::TYPE_PATTERN => {
                        if let Some(node) = e.as_node()
                            && let Some(pat) = pat_at(node)
                        {
                            labels.push(CaseLabelSite::TypePattern(
                                pat,
                                CaseLabelRange(node.text_range()),
                            ));
                        }
                    }
                    _ => {
                        if let Some(node) = e.as_node()
                            && let Some(pat) = pat_at(node)
                        {
                            labels.push(CaseLabelSite::Other(pat));
                        }
                    }
                }
            }
            SwitchCaseSite {
                case_keyword: case
                    .children_with_tokens()
                    .find(|e| e.kind() == SyntaxKind::CASE_KW)
                    .map(|e| e.text_range()),
                guarded: guard.is_some(),
                guard: guard.and_then(|g| source_map.expr_for_node(&g, body_base)),
                labels: labels.into(),
            }
        })
        .collect();
    Some(cases)
}

/// The names of the field access chain the simple name `base` is the
/// receiver of, `base`'s own first.
fn dotted_names(base: &SyntaxNode) -> Option<Box<[(SmolStr, TextRange)]>> {
    let parent = base.parent()?;
    if parent.kind() != SyntaxKind::FIELD_ACCESS_EXPR {
        return None;
    }
    let mut segments = vec![name_ref_ident(base)?];
    let mut cur = parent;
    loop {
        if let Some(segment) = name_ref_ident(&cur) {
            segments.push(segment);
        }
        match cur.parent() {
            Some(p) if p.kind() == SyntaxKind::FIELD_ACCESS_EXPR => cur = p,
            _ => break,
        }
    }
    Some(segments.into())
}

/// The last `NAME_REF` identifier `(text, range)` directly under `node`.
fn name_ref_ident(node: &SyntaxNode) -> Option<(SmolStr, TextRange)> {
    let name_ref = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .last()?;
    let token = name_ref
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)?;
    Some((SmolStr::new(token.text()), token.text_range()))
}
