// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java local-variable, parameter, and local-class declaration sites.

use smol_str::SmolStr;
use text_size::{TextRange, TextSize};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::significant_range;
use vlie_syntax_kind::SyntaxKind;

use crate::lower::ancestors_in_body;
use crate::{
    BindingId, Body, BodySourceMap, CstPtr, Expr, ImplicitVariable, LocalClassSite, Pat, PatId,
    SafeVarargsParameter,
};

/// The start of the header of the local variable `pat` names, from its
/// first modifier or its type, when one comes before the name.
pub(super) fn local_header_start<'db>(
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
    pat: PatId<'db>,
    body_base: TextSize,
) -> Option<TextSize> {
    let name = source_map
        .pat_map_back
        .get(pat)
        .and_then(|p| p.as_ref())
        .map(|p| p.file_range(body_base))?;
    if !root.text_range().contains_range(name) {
        return None;
    }
    let covering = match root.covering_element(name) {
        rowan::NodeOrToken::Node(node) => node,
        rowan::NodeOrToken::Token(token) => token.parent()?,
    };
    // A declaration lies within its block, so the walk stops there rather
    // than read the children of every statement's block per local.
    ancestors_in_body(&covering, body_base)
        .take_while(|a| a.kind() != SyntaxKind::BLOCK)
        .find_map(|decl| {
            decl.children()
                .find(|c| {
                    matches!(
                        c.kind(),
                        SyntaxKind::MODIFIER_LIST
                            | SyntaxKind::VAR_TYPE
                            | SyntaxKind::CLASS_TYPE
                            | SyntaxKind::PRIMITIVE_TYPE
                            | SyntaxKind::ARRAY_TYPE
                    )
                })
                .map(|first| first.text_range().start())
                .filter(|start| *start < name.start())
        })
}

/// The syntax the pattern `pat` was lowered from.
fn pattern_node<'db>(
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
    pat: PatId<'db>,
    body_base: TextSize,
) -> Option<SyntaxNode> {
    source_map
        .pat_source(pat)?
        .as_ref()?
        .node_in_file(root, body_base)
}

/// Whether the variable of `pat` is declared after another one by the same
/// declaration.
pub(super) fn follows_a_declarator<'db>(
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
    pat: PatId<'db>,
    body_base: TextSize,
) -> bool {
    pattern_node(source_map, root, pat, body_base).is_some_and(|declarator| {
        std::iter::successors(declarator.prev_sibling(), SyntaxNode::prev_sibling)
            .any(|before| before.kind() == SyntaxKind::DECLARATOR)
    })
}

/// Whether the local variable declaration that declares `pat` declares it
/// alone, without array brackets after its name, as `var` requires (JLS
/// 14.4).
pub(super) fn sole_declarator<'db>(
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
    pat: PatId<'db>,
    body_base: TextSize,
) -> bool {
    let Some(decl) = pattern_node(source_map, root, pat, body_base).and_then(|node| {
        node.ancestors()
            .find(|a| a.kind() == SyntaxKind::LOCAL_VAR_DECL)
    }) else {
        return false;
    };
    let declarators: Vec<_> = decl
        .children()
        .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
        .collect();
    matches!(declarators.as_slice(), [only] if !only
        .children_with_tokens()
        .take_while(|t| t.kind() != SyntaxKind::EQ)
        .any(|t| matches!(t.kind(), SyntaxKind::L_BRACKET | SyntaxKind::DIMENSIONS)))
}

/// The local variable, `for` variable or lambda parameter `binding` when
/// its declaration names no type, `var x` or a lambda's `x`.
pub(super) fn implicit_variable<'db>(
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
    binding: BindingId<'db>,
    body_base: TextSize,
) -> Option<ImplicitVariable> {
    // A `for` variable has no node of its own, only its name.
    let node = source_map
        .binding_map_back
        .get(binding)
        .and_then(|p| p.as_ref())
        .and_then(|p| p.node_in_file(root, body_base))
        .or_else(|| {
            let name = source_map.binding_name_range_at(binding, body_base)?;
            if !root.text_range().contains_range(name) {
                return None;
            }
            match root.covering_element(name) {
                rowan::NodeOrToken::Node(n) => Some(n),
                rowan::NodeOrToken::Token(t) => t.parent(),
            }
        })?;
    let decl = node.ancestors().find(|a| {
        matches!(
            a.kind(),
            SyntaxKind::LOCAL_VAR_DECL
                | SyntaxKind::PARAM
                | SyntaxKind::FOR_EACH_STMT
                | SyntaxKind::TYPE_PATTERN
                | SyntaxKind::RECORD_PATTERN
                | SyntaxKind::CATCH_CLAUSE
        )
    })?;
    if !matches!(
        decl.kind(),
        SyntaxKind::LOCAL_VAR_DECL | SyntaxKind::PARAM | SyntaxKind::FOR_EACH_STMT
    ) || !is_implicitly_typed(&decl)
    {
        return None;
    }
    let skip_header = decl.kind() == SyntaxKind::FOR_EACH_STMT;
    let first = decl
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .find(|t| !(skip_header && matches!(t.kind(), SyntaxKind::FOR_KW | SyntaxKind::L_PAREN)))?
        .text_range();
    if first.start() < body_base {
        return None;
    }
    let range = source_map
        .binding_name_range_at(binding, body_base)
        .map_or(first, |name| TextRange::new(first.start(), name.end()));
    let scope_start = ancestors_in_body(&decl, body_base)
        .nth(1)
        .map_or(range.start(), |p| {
            significant_range(root, p.text_range()).start()
        });
    Some(ImplicitVariable {
        first_token: first,
        scope_start,
    })
}

/// Whether the variable `decl` declares takes its type from inference: a
/// `var` declaration, or a lambda parameter with no type.
fn is_implicitly_typed(decl: &SyntaxNode) -> bool {
    let typed = decl.children().any(|c| {
        matches!(
            c.kind(),
            SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE | SyntaxKind::PRIMITIVE_TYPE
        )
    });
    let var = decl.children().any(|c| c.kind() == SyntaxKind::VAR_TYPE);
    match decl.kind() {
        SyntaxKind::PARAM => {
            var || (!typed
                && decl
                    .parent()
                    .and_then(|p| p.parent())
                    .is_some_and(|l| l.kind() == SyntaxKind::LAMBDA_EXPR))
        }
        _ => var,
    }
}

pub(super) fn inferred_type_variables<'db>(
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
    body_base: TextSize,
) -> Vec<(BindingId<'db>, TextRange)> {
    let mut variables = Vec::new();
    for (_, expr) in body.exprs.iter() {
        let Expr::Lambda {
            params,
            param_types,
            ..
        } = expr
        else {
            continue;
        };
        for (index, pat) in params.iter().enumerate() {
            let Pat::Bind { binding, .. } = body.pats[*pat] else {
                continue;
            };
            let Some(name) = source_map.binding_name_range_at(binding, body_base) else {
                continue;
            };
            let at = match param_types.get(index) {
                None | Some(None) => Some(name),
                Some(Some(declared)) if declared.is_var() => var_keyword(root, name),
                Some(Some(_)) => None,
            };
            if let Some(at) = at {
                variables.push((binding, at));
            }
        }
    }
    for (binding, _) in body.bindings.iter() {
        let Some(name) = source_map.binding_name_range_at(binding, body_base) else {
            continue;
        };
        let in_for_each = root.text_range().contains_range(name)
            && root
                .covering_element(name)
                .ancestors()
                .find(|n| n.kind() == SyntaxKind::NAME)
                .and_then(|n| n.parent())
                .is_some_and(|p| p.kind() == SyntaxKind::FOR_EACH_STMT);
        if in_for_each && let Some(at) = var_keyword(root, name) {
            variables.push((binding, at));
        }
    }
    variables
}

/// The `var` the variable whose name is at `name` is declared with: the
/// type node beside its name, a lambda parameter's or an enhanced `for`'s.
fn var_keyword(root: &SyntaxNode, name: TextRange) -> Option<TextRange> {
    if !root.text_range().contains_range(name) {
        return None;
    }
    let declaration = root
        .covering_element(name)
        .ancestors()
        .find(|n| matches!(n.kind(), SyntaxKind::PARAM | SyntaxKind::FOR_EACH_STMT))?;
    declaration
        .children()
        .take_while(|c| c.text_range().end() <= name.start())
        .last()
        .filter(|c| c.kind() == SyntaxKind::VAR_TYPE)
        .map(|c| c.text_range())
}

/// The body's own varargs parameter, its last, when its method or
/// constructor is annotated `@SafeVarargs`.
pub(super) fn safe_varargs<'db>(
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    root: &SyntaxNode,
    body_base: TextSize,
) -> Option<SafeVarargsParameter<'db>> {
    use vlie_parse_queries::AstNode;
    let &last = body.params.last()?;
    let Pat::Bind { binding, .. } = body.pats[last] else {
        return None;
    };
    let at = source_map.binding_range_at(binding, body_base);
    if at.is_empty() || !root.text_range().contains_range(at) {
        return None;
    }
    let param = root
        .covering_element(at)
        .ancestors()
        .find(|a| a.kind() == SyntaxKind::PARAM)?;
    if !param
        .children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::ELLIPSIS)
    {
        return None;
    }
    let decl = param.parent()?.parent()?;
    let constructor = match decl.kind() {
        SyntaxKind::CONSTRUCTOR_DECL => true,
        SyntaxKind::METHOD_DECL => false,
        _ => return None,
    };
    let annotated = vlie_parse_queries::ast::java::modifier_annotations(&decl).any(|a| {
        let segments: Vec<SmolStr> = a
            .syntax()
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .filter_map(|n| {
                n.descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| vlie_parse_queries::identifier_token_name(&t))
            })
            .collect();
        names_safe_varargs(&segments)
    });
    if !annotated {
        return None;
    }
    let modifier = |kind: SyntaxKind| {
        decl.children()
            .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .is_some_and(|m| m.children_with_tokens().any(|e| e.kind() == kind))
    };
    Some(SafeVarargsParameter {
        binding,
        constructor,
        is_static: modifier(SyntaxKind::STATIC_KW),
        is_final: modifier(SyntaxKind::FINAL_KW),
        is_private: modifier(SyntaxKind::PRIVATE_KW),
    })
}

/// Whether an annotation written as `segments` names `java.lang.SafeVarargs`
/// in one of the two forms javac accepts for it: the simple name, through
/// `java.lang`'s implicit import, or the fully qualified name.
///
/// Lowering sits below name resolution, so a simple name is matched by its
/// source form: a user type named `SafeVarargs` that shadows `java.lang`'s,
/// by a single-type import or a declaration in the same package, matches
/// too. Resolving it here would make every body depend on the package index.
fn names_safe_varargs(segments: &[SmolStr]) -> bool {
    let annotation = vlie_salsa::WellKnownAnnotation::SafeVarargs;
    let class_path = annotation.class_path();
    let Some(split) = segments.len().checked_sub(class_path.len()) else {
        return false;
    };
    let (qualifier, simple) = segments.split_at(split);
    simple.iter().zip(class_path).all(|(s, c)| s == c)
        && (qualifier.is_empty()
            || qualifier
                .iter()
                .map(SmolStr::as_str)
                .eq(annotation.package().split('.')))
}

pub(super) fn local_class(
    root: &SyntaxNode,
    declaration: &CstPtr,
    body_base: TextSize,
) -> Option<LocalClassSite> {
    let node = declaration.node_in_file(root, body_base)?;
    let annotations = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|m| m.children())
        .filter(|a| a.kind() == SyntaxKind::ANNOTATION)
        .map(|a| {
            a.descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .take_while(|t| t.kind() != SyntaxKind::L_PAREN)
                .filter(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| vlie_parse_queries::identifier_token_name(&t))
                .collect()
        })
        .collect();
    // A class declared in a switch block statement group is in scope to the
    // end of the group alone (JLS 6.3), as javac 25 reads it: the next
    // group's statements don't see it.
    Some(LocalClassSite {
        declared: node.text_range(),
        block: ancestors_in_body(&node, body_base)
            .skip(1)
            .find(|a| matches!(a.kind(), SyntaxKind::BLOCK | SyntaxKind::SWITCH_CASE))
            .map(|b| b.text_range()),
        annotations,
    })
}
