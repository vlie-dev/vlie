// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The syntax a declaration's item-tree entry summarizes, found again from
//! the declaration's node.
//!
//! The item tree records that a declaration has annotations, parameters, a
//! default value or a body, and never where they are written, because a
//! source offset shifts with every edit above it. A reader that needs the
//! syntax itself takes the declaration's node from
//! [`crate::declaration_node`] and finds it here. The collector reads each
//! declaration through these same functions, so the nodes found here are the
//! ones its entry summarizes, in its order.

use rowan::NodeOrToken;
use text_size::TextRange;
use vlie_core::Language;
use vlie_parse_queries::ast::java::{ParamList, modifier_annotations};
use vlie_parse_queries::ast::kotlin::{HasParams, KtParamList, KtPrimaryConstructor};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use crate::ClassParameterRole;

/// All Kotlin annotations attached to `node`, in source order, whether inside
/// a `KT_MODIFIER_LIST` (declarations, accessors, parameters) or as direct
/// `KT_ANNOTATION` children (annotated expressions and statements). A type's
/// annotations can also be direct children of the declaration, after its
/// signature begins, and aren't among them.
pub fn kotlin_node_annotations(node: &SyntaxNode) -> Box<[crate::Annotation]> {
    node.children_with_tokens()
        .take_while(|part| {
            part.kind().is_trivia()
                || matches!(
                    part.kind(),
                    SyntaxKind::KT_ANNOTATION
                        | SyntaxKind::KT_MODIFIER_LIST
                        | SyntaxKind::KT_CONTEXT_RECEIVER_LIST
                )
        })
        .filter_map(NodeOrToken::into_node)
        .flat_map(|part| match part.kind() {
            SyntaxKind::KT_MODIFIER_LIST => part.children().collect(),
            _ => vec![part],
        })
        .filter(|child| child.kind() == SyntaxKind::KT_ANNOTATION)
        .flat_map(|group| crate::collector::kotlin_annotation_entries(&group))
        .collect()
}

/// The modifier lists in a Kotlin declaration's prefix, including lists
/// on either side of a context clause. A type's modifiers can also be
/// direct children of the declaration, after its signature begins.
pub(crate) fn kotlin_declaration_modifier_lists(
    decl: &SyntaxNode,
) -> impl Iterator<Item = SyntaxNode> {
    decl.children_with_tokens()
        .take_while(|part| {
            part.kind().is_trivia()
                || matches!(
                    part.kind(),
                    SyntaxKind::KT_MODIFIER_LIST | SyntaxKind::KT_CONTEXT_RECEIVER_LIST
                )
        })
        .filter_map(NodeOrToken::into_node)
        .filter(|node| node.kind() == SyntaxKind::KT_MODIFIER_LIST)
}

/// The annotation nodes written as modifiers of the declaration `decl`, in
/// source order: Java `ANNOTATION` nodes, and Kotlin `KT_ANNOTATION_ENTRY`
/// nodes, one per annotation of a `@[A B]` group. A Java record component
/// holds its declaration annotations before the type, with no modifier
/// list.
pub fn annotation_nodes(decl: &SyntaxNode, language: Language) -> Vec<SyntaxNode> {
    match language {
        Language::Java if decl.kind() == SyntaxKind::RECORD_COMPONENT => decl
            .children()
            .take_while(|c| c.kind() == SyntaxKind::ANNOTATION)
            .collect(),
        Language::Java => modifier_annotations(decl)
            .map(|a| a.syntax().clone())
            .collect(),
        Language::Kotlin | Language::KotlinScript => kotlin_declaration_modifier_lists(decl)
            .flat_map(|list| list.children())
            .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION)
            .flat_map(|annotation| annotation.children())
            .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION_ENTRY)
            .collect(),
        _ => Vec::new(),
    }
}

/// The annotation nodes a Kotlin class parameter declared by `val` or `var`
/// has as `role`, in source order.
pub fn class_parameter_annotation_nodes(
    parameter: &SyntaxNode,
    role: ClassParameterRole,
) -> Vec<SyntaxNode> {
    annotation_nodes(parameter, Language::Kotlin)
        .into_iter()
        .filter(|entry| {
            let target = entry
                .parent()
                .and_then(|group| crate::collector::kotlin_use_site_target(&group));
            role.has(target.as_ref().map(crate::Name::as_str))
        })
        .collect()
}

/// Whether the Java `PARAM` node `param` is a receiver parameter, `A this` or
/// `Outer Outer.this`, which no call passes an argument for (JLS 8.4).
pub fn is_receiver_parameter(param: &SyntaxNode) -> bool {
    param
        .children_with_tokens()
        .any(|child| child.kind() == SyntaxKind::THIS_KW)
}

/// The parameter nodes of the declaration `decl`, in source order: a Java
/// method's or constructor's `PARAM` nodes or a record's
/// `RECORD_COMPONENT` nodes, and a Kotlin function's or constructor's
/// `KT_PARAM` nodes or a primary constructor's `KT_CLASS_PARAM` nodes.
/// Empty for a declaration with no parameter list. A Java receiver parameter
/// isn't a formal parameter, so it isn't one of them.
pub fn parameter_nodes(decl: &SyntaxNode, language: Language) -> Vec<SyntaxNode> {
    match language {
        Language::Java => {
            let Some(list) = decl.children().find(|c| c.kind() == SyntaxKind::PARAM_LIST) else {
                return Vec::new();
            };
            if decl.kind() == SyntaxKind::RECORD_DECL {
                // A record's list holds `RECORD_COMPONENT` children, not
                // `PARAM` ones.
                return list
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::RECORD_COMPONENT)
                    .collect();
            }
            ParamList::cast(list)
                .map(|list| {
                    list.params()
                        .map(|p| p.syntax().clone())
                        .filter(|p| !is_receiver_parameter(p))
                        .collect()
                })
                .unwrap_or_default()
        }
        Language::Kotlin | Language::KotlinScript => {
            if let Some(primary) = KtPrimaryConstructor::cast(decl.clone()) {
                return primary
                    .class_param_list()
                    .map(|list| list.class_params().map(|p| p.syntax().clone()).collect())
                    .unwrap_or_default();
            }
            decl.children()
                .find(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
                .and_then(KtParamList::cast)
                .map(|list| list.params().map(|p| p.syntax().clone()).collect())
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// The default value the declaration `decl` gives: the value a Java
/// annotation interface's element writes after `default`, `E.X` in
/// `E e() default E.X;`, or the value a Kotlin parameter writes after `=`.
/// `None` when it gives none.
pub fn default_value_node(decl: &SyntaxNode, language: Language) -> Option<SyntaxNode> {
    let introducer = match language {
        Language::Java => SyntaxKind::DEFAULT_KW,
        Language::Kotlin | Language::KotlinScript => SyntaxKind::EQ,
        _ => return None,
    };
    let mut introduced = false;
    for child in decl.children_with_tokens() {
        match child {
            NodeOrToken::Token(t) if t.kind() == introducer => introduced = true,
            NodeOrToken::Node(n) if introduced => return Some(n),
            _ => {}
        }
    }
    None
}

/// How a Kotlin function declaration writes its body.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum KotlinBody {
    /// A block, `{ ... }`.
    Block,
    /// An expression body, `= expr`, covering `TextRange`.
    Expression(TextRange),
}

/// The body the Kotlin function declaration `fun_decl` writes, `None` for
/// an abstract or interface function with none.
pub(crate) fn kotlin_body(fun_decl: &SyntaxNode) -> Option<KotlinBody> {
    let child = |kind| fun_decl.children().find(|c| c.kind() == kind);
    if let Some(stub) = child(SyntaxKind::EXPRESSION_BODY_STUB) {
        return Some(KotlinBody::Expression(stub.text_range()));
    }
    let eq = fun_decl
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .take_while(|t| t.kind() != SyntaxKind::L_BRACE)
        .filter(|t| t.kind() == SyntaxKind::EQ)
        .last();
    if let Some(eq) = eq {
        // The diet stub owns the trivia before its `=`. In a full parse
        // that trivia belongs directly to the function declaration.
        let mut body_start = eq.text_range().start();
        let mut previous = eq.prev_sibling_or_token();
        while let Some(trivia) = previous.filter(|part| part.kind().is_trivia()) {
            body_start = trivia.text_range().start();
            previous = trivia.prev_sibling_or_token();
        }
        let body_end = fun_decl
            .children()
            .find(|c| c.text_range().start() >= eq.text_range().end() && !is_signature(c.kind()))
            .map_or(fun_decl.text_range().end(), |body| body.text_range().end());
        return Some(KotlinBody::Expression(TextRange::new(body_start, body_end)));
    }
    child(SyntaxKind::BLOCK_STUB)
        .or_else(|| child(SyntaxKind::KT_BLOCK))
        .map(|_| KotlinBody::Block)
}

/// The range a Kotlin function declaration's expression body covers, which
/// a diagnostic about the type the body infers reports at. `None` for a
/// function with a block body or none.
pub fn kt_expression_body_range(fun_decl: &SyntaxNode) -> Option<TextRange> {
    match kotlin_body(fun_decl)? {
        KotlinBody::Expression(range) => Some(range),
        KotlinBody::Block => None,
    }
}

/// Whether a node of `kind` is part of a Kotlin function's signature, which
/// an expression body never is.
fn is_signature(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_MODIFIER_LIST
            | SyntaxKind::KT_NAME
            | SyntaxKind::KT_TYPE_PARAM_LIST
            | SyntaxKind::KT_PARAM_LIST
            | SyntaxKind::KT_USER_TYPE
            | SyntaxKind::KT_TYPE_CONSTRAINT_LIST
            | SyntaxKind::KT_RECEIVER_TYPE
            | SyntaxKind::KT_BLOCK
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declaration_nodes;
    use vlie_parse_queries::ParseMode;

    fn root(text: &str, language: Language, mode: ParseMode) -> SyntaxNode {
        match language {
            Language::Java => vlie_parse_queries::parse_java(text, mode).tree().syntax().clone(),
            _ => vlie_parse_queries::parse_kotlin(text, mode)
                .tree()
                .syntax()
                .clone(),
        }
    }

    /// Each node's text without the leading trivia a node owns.
    fn texts(nodes: &[SyntaxNode]) -> Vec<String> {
        nodes
            .iter()
            .map(|n| n.text().to_string().trim_start().to_owned())
            .collect()
    }

    #[test]
    fn java_declarations_find_their_annotations_parameters_and_defaults() {
        let java = "@A(1) class C { @B @D(x = 2) void m(C this, @E int p, int q) {} }\n\
                    record R(@F int x, @H String @G ... y) {}\n\
                    @interface Ann { int v() default 3; String w(); }";
        let root = root(java, Language::Java, ParseMode::Diet);
        let nodes = declaration_nodes(&root, Language::Java);
        let [class, method, record, ann, v, w] = &nodes[..] else {
            panic!("unexpected declarations: {nodes:?}");
        };
        assert_eq!(texts(&annotation_nodes(class, Language::Java)), ["@A(1)"]);
        assert_eq!(
            texts(&annotation_nodes(method, Language::Java)),
            ["@B", "@D(x = 2)"]
        );
        let parameters = parameter_nodes(method, Language::Java);
        assert_eq!(parameters.len(), 2);
        assert_eq!(
            texts(&annotation_nodes(&parameters[0], Language::Java)),
            ["@E"]
        );
        let components = parameter_nodes(record, Language::Java);
        assert_eq!(components.len(), 2);
        assert_eq!(
            texts(&annotation_nodes(&components[0], Language::Java)),
            ["@F"]
        );
        assert_eq!(
            texts(&annotation_nodes(&components[1], Language::Java)),
            ["@H"]
        );
        assert!(parameter_nodes(ann, Language::Java).is_empty());
        let default = default_value_node(v, Language::Java).map(|n| texts(&[n]).concat());
        assert_eq!(default.as_deref(), Some("3"));
        assert!(default_value_node(w, Language::Java).is_none());
        assert!(default_value_node(method, Language::Java).is_none());
    }

    #[test]
    fn kotlin_declarations_find_their_annotations_parameters_and_defaults() {
        let kotlin = "@A class C(@B val a: Int = 1, b: Int) {\n\
                      \x20 @[D E(2)] fun f(x: Int = 3, y: Int) {}\n\
                      }";
        let root = root(kotlin, Language::Kotlin, ParseMode::Diet);
        let nodes = declaration_nodes(&root, Language::Kotlin);
        let [class, primary, property, f] = &nodes[..] else {
            panic!("unexpected declarations: {nodes:?}");
        };
        assert_eq!(property.kind(), SyntaxKind::KT_CLASS_PARAM);
        assert_eq!(texts(&annotation_nodes(class, Language::Kotlin)), ["A"]);
        assert_eq!(texts(&annotation_nodes(f, Language::Kotlin)), ["D", "E(2)"]);
        let parameters = parameter_nodes(primary, Language::Kotlin);
        assert_eq!(parameters.len(), 2);
        assert_eq!(
            texts(&annotation_nodes(&parameters[0], Language::Kotlin)),
            ["B"]
        );
        let default =
            |p: &SyntaxNode| default_value_node(p, Language::Kotlin).map(|n| texts(&[n]).concat());
        assert_eq!(default(&parameters[0]).as_deref(), Some("1"));
        assert_eq!(default(&parameters[1]), None);
        let parameters = parameter_nodes(f, Language::Kotlin);
        assert_eq!(default(&parameters[0]).as_deref(), Some("3"));
        assert_eq!(default(&parameters[1]), None);
    }

    #[test]
    fn kotlin_declaration_annotations_exclude_type_modifiers() {
        let kotlin = "typealias A = @Use () -> Unit\n\
                      @Decl typealias B = @Use suspend () -> Unit\n\
                      context(x: Int) @Decl fun f(): @Use () -> Unit = {}";
        for mode in [ParseMode::Diet, ParseMode::Full] {
            let root = root(kotlin, Language::Kotlin, mode);
            let nodes = declaration_nodes(&root, Language::Kotlin);
            let [a, b, f] = &nodes[..] else {
                panic!("unexpected declarations: {nodes:?}");
            };
            assert!(annotation_nodes(a, Language::Kotlin).is_empty());
            assert_eq!(texts(&annotation_nodes(b, Language::Kotlin)), ["Decl"]);
            assert_eq!(texts(&annotation_nodes(f, Language::Kotlin)), ["Decl"]);
        }
    }

    /// The annotations a node carries itself, in source order. A type's are
    /// the type's own, also where they are children of the declaration.
    #[test]
    fn kotlin_node_annotations_leave_out_those_of_its_type() {
        let names = |node: &SyntaxNode| -> Vec<String> {
            (kotlin_node_annotations(node).iter())
                .map(|annotation| annotation.name.as_str().to_owned())
                .collect()
        };
        let kotlin = "@A context(x: Int) @B val p: @Use Int = 1\n\
                      fun f(@C q: @Use Int, r: List<out @Use Int>) { @D @E q }";
        let root = root(kotlin, Language::Kotlin, ParseMode::Full);
        let find = |kind| root.descendants().filter(move |n| n.kind() == kind);
        let of = |kind| find(kind).map(|n| names(&n)).collect::<Vec<_>>();
        assert_eq!(of(SyntaxKind::KT_PROPERTY_DECL), [["A", "B"]]);
        assert_eq!(of(SyntaxKind::KT_PARAM)[1..], [vec!["C"], vec![]]);
        assert_eq!(of(SyntaxKind::KT_TYPE_PROJECTION), [["Use"]]);
        assert_eq!(of(SyntaxKind::KT_ANNOTATED_EXPR), [["D", "E"]]);
    }

    /// A diet and a full parse give an expression body one range, so a
    /// diagnostic reported at it doesn't depend on which tree read it.
    #[test]
    fn kotlin_expression_body_range_is_one_range_in_both_parses() {
        let kotlin = "fun a() = listOf(1, 2).sum()\nfun b() { }\nfun c(): Int\n";
        let ranges = |mode| {
            declaration_nodes(&root(kotlin, Language::Kotlin, mode), Language::Kotlin)
                .iter()
                .map(|n| (kotlin_body(n), kt_expression_body_range(n)))
                .collect::<Vec<_>>()
        };
        let diet = ranges(ParseMode::Diet);
        assert_eq!(diet, ranges(ParseMode::Full));
        let [
            (a_body, Some(a)),
            (Some(KotlinBody::Block), None),
            (None, None),
        ] = &diet[..]
        else {
            panic!("unexpected bodies: {diet:?}");
        };
        assert_eq!(*a_body, Some(KotlinBody::Expression(*a)));
        assert_eq!(
            &kotlin[usize::from(a.start())..usize::from(a.end())],
            " = listOf(1, 2).sum()"
        );

        for (source, body) in [
            ("fun f()=1", "=1"),
            ("fun f()   =1", "   =1"),
            ("fun f() /* comment */ =1", " /* comment */ =1"),
            ("fun f(): Τ=1", "=1"),
        ] {
            for mode in [ParseMode::Diet, ParseMode::Full] {
                let root = root(source, Language::Kotlin, mode);
                let nodes = declaration_nodes(&root, Language::Kotlin);
                let range = kt_expression_body_range(&nodes[0]).expect("expression body");
                assert_eq!(
                    source.get(usize::from(range.start())..usize::from(range.end())),
                    Some(body),
                    "{source}, {mode:?}"
                );
            }
        }
    }
}
