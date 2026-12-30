// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;
use vlie_parser::lexer::kotlin_literal::kotlin_integer_value;

use crate::source_map::CstPtr;

pub(crate) fn child_node(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxNode> {
    node.children().find(|c| c.kind() == kind)
}

pub(crate) fn child_nodes(node: &SyntaxNode, kind: SyntaxKind) -> Vec<SyntaxNode> {
    node.children().filter(|c| c.kind() == kind).collect()
}

/// The left spine of the left-associative operator chain rooted at `node`,
/// outermost first: `node`, then each first child of `node`'s kind, while
/// `operator` reads an operator off it. Empty when `node` itself has none.
///
/// The parser builds `a + b + c` as `((a + b) + c)`, so a chain of `n`
/// operands nests `n - 1` levels down its first children. Lowering walks
/// this list instead of recursing down the spine, so a chain of any length
/// takes one level of the recursion budget, not one per operand.
pub(crate) fn left_spine<Op>(
    node: &SyntaxNode,
    operator: impl Fn(&SyntaxNode) -> Option<Op>,
) -> Vec<(SyntaxNode, Op)> {
    let mut spine = Vec::new();
    let mut next = Some(node.clone());
    while let Some(link) = next.take() {
        let Some(op) = operator(&link) else {
            break;
        };
        next = link.first_child().filter(|c| c.kind() == node.kind());
        spine.push((link, op));
    }
    spine
}

/// Whether a `TYPE_PATTERN` declares its variable `final`
/// (`o instanceof final String s`).
///
/// A pattern variable is otherwise an ordinary, mutable local: JEP 394 made
/// pattern matching for `instanceof` final in Java 16 and dropped the implicit
/// finality the earlier previews gave these, so `if (o instanceof Obj x) { x =
/// other; }` compiles. Treating every pattern variable as `final` reported
/// J21006 on it.
pub(crate) fn pattern_is_final(type_pattern: &SyntaxNode) -> bool {
    child_node(type_pattern, SyntaxKind::MODIFIER_LIST).is_some_and(|ml| {
        ml.children_with_tokens()
            .any(|it| matches!(it, rowan::NodeOrToken::Token(t) if t.text() == "final"))
    })
}

/// The value expression of a `KT_VALUE_ARG`. For a named argument `name = expr`
/// the leading `name` is a `KT_NAME_REF` label node — skip it so we lower the
/// actual expression. A value expression is never itself a `KT_NAME_REF`.
pub(crate) fn kt_value_arg_expr(arg: &SyntaxNode) -> Option<SyntaxNode> {
    arg.children().find(|c| c.kind() != SyntaxKind::KT_NAME_REF)
}

/// The `name` label of a `KT_VALUE_ARG` (`name = expr`), or `None` for a
/// positional argument. See [`kt_value_arg_expr`] for the label/value split.
pub(crate) fn kt_value_arg_name(arg: &SyntaxNode) -> Option<SmolStr> {
    arg.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
        .and_then(|n| node_ident_text(&n))
}

pub(crate) fn node_ident_text(node: &SyntaxNode) -> Option<SmolStr> {
    // A name may be wrapped in a NAME / NAME_REF (Java) or KT_NAME / KT_NAME_REF
    // (Kotlin) node; fall back to a bare IDENT token.
    if let Some(name) = node
        .children()
        .find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::NAME
                    | SyntaxKind::NAME_REF
                    | SyntaxKind::KT_NAME
                    | SyntaxKind::KT_NAME_REF
            )
        })
        .and_then(|n| {
            n.children_with_tokens().find_map(|it| match it {
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                    Some(SmolStr::new(vlie_parser::identifier_name(t.text())))
                }
                _ => None,
            })
        })
    {
        return Some(name);
    }
    node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
            Some(SmolStr::new(vlie_parser::identifier_name(t.text())))
        }
        _ => None,
    })
}

/// The range of the identifier [`node_ident_text`] reads.
pub(crate) fn node_ident_range(node: &SyntaxNode) -> Option<rowan::TextRange> {
    let ident = |n: &SyntaxNode| {
        n.children_with_tokens().find_map(|it| match it {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some(t.text_range()),
            _ => None,
        })
    };
    node.children()
        .find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::NAME
                    | SyntaxKind::NAME_REF
                    | SyntaxKind::KT_NAME
                    | SyntaxKind::KT_NAME_REF
            )
        })
        .and_then(|n| ident(&n))
        .or_else(|| ident(node))
}

/// An integer literal's digits as an unsigned number, whether it was written
/// in decimal, and whether it carries an `L` suffix. Underscores are dropped
/// and a leading `0` before more digits reads as octal (JLS 3.10.1).
fn integer_literal_digits(text: &str) -> (u64, bool, bool) {
    let is_long = text.ends_with(['l', 'L']);
    let digits = text.trim_end_matches(['l', 'L']).replace('_', "");
    let (body, radix) = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        (hex, 16)
    } else if let Some(bin) = digits
        .strip_prefix("0b")
        .or_else(|| digits.strip_prefix("0B"))
    {
        (bin, 2)
    } else if let Some(oct) = digits.strip_prefix('0').filter(|s| !s.is_empty()) {
        (oct, 8)
    } else {
        (digits.as_str(), 10)
    };
    let value = u64::from_str_radix(body, radix).unwrap_or(0);
    (value, radix == 10, is_long)
}

/// The value of a Java integer literal (JLS 3.10.1). A hexadecimal, octal or
/// binary literal denotes its bits as a two's-complement `int`, or `long` with
/// an `L` suffix, so `0xFFFFFFFF` is `-1`; a decimal one is its magnitude,
/// which a unary minus may negate.
pub(crate) fn parse_java_int_literal(text: &str) -> i64 {
    match integer_literal_digits(text) {
        // JLS 3.10.1 permits 2^63 as the operand of unary minus. Preserve
        // its bits so Java's wrapping negation produces Long.MIN_VALUE.
        (value, true, true) if value == i64::MIN.unsigned_abs() => i64::MIN,
        (value, true, _) => i64::try_from(value).unwrap_or(0),
        (bits, false, true) => bits as i64,
        (bits, false, false) => i64::from(bits as u32 as i32),
    }
}

/// The value of a signed Kotlin integer literal. One past `Long`'s range,
/// which Kotlin rejects (K00016), saturates, so no check reads it as zero.
pub(crate) fn parse_kotlin_int_literal(text: &str) -> i64 {
    kotlin_integer_value(text)
        .and_then(|value| i64::try_from(value).ok())
        .unwrap_or(i64::MAX)
}

/// The value of an unsigned Kotlin integer literal. One past 64 bits, which
/// Kotlin rejects (K00016), saturates.
pub(crate) fn parse_kotlin_unsigned_literal(text: &str) -> u64 {
    kotlin_integer_value(text).unwrap_or(u64::MAX)
}

pub(crate) fn ptr_of(node: &SyntaxNode) -> CstPtr {
    CstPtr::new(node.text_range(), node.kind())
}

#[cfg(test)]
mod tests {
    use super::{parse_java_int_literal, parse_kotlin_int_literal, parse_kotlin_unsigned_literal};

    #[test]
    fn java_non_decimal_int_literals_denote_their_bits() {
        assert_eq!(parse_java_int_literal("0xFFFFFFFF"), -1);
        assert_eq!(parse_java_int_literal("0xFFFF_FFFF_FFFF_FFFFL"), -1);
        assert_eq!(parse_java_int_literal("0b1010_1010"), 0xaa);
        assert_eq!(parse_java_int_literal("0_17"), 15);
        assert_eq!(parse_java_int_literal("0"), 0);
        assert_eq!(parse_java_int_literal("1_000"), 1000);
        assert_eq!(parse_java_int_literal("2147483648"), 2_147_483_648);
    }

    #[test]
    fn kotlin_int_literals_keep_their_magnitude() {
        assert_eq!(parse_kotlin_int_literal("0xFFFFFFFF"), 4_294_967_295);
        assert_eq!(parse_kotlin_int_literal("0xFFFF_FFFF_FFFF_FFFF"), i64::MAX);
        assert_eq!(parse_kotlin_int_literal("99999999999999999999"), i64::MAX);
        assert_eq!(
            parse_kotlin_unsigned_literal("99999999999999999999u"),
            u64::MAX
        );
        assert_eq!(parse_kotlin_int_literal("0b1010_1010"), 0xaa);
        assert_eq!(parse_kotlin_int_literal("1_000L"), 1000);
        assert_eq!(
            parse_kotlin_int_literal("0123"),
            123,
            "Kotlin has no octal literals"
        );
        assert_eq!(parse_kotlin_int_literal("9223372036854775807L"), i64::MAX);
    }

    #[test]
    fn kotlin_unsigned_literals_keep_all_64_bits() {
        assert_eq!(parse_kotlin_unsigned_literal("1u"), 1);
        assert_eq!(
            parse_kotlin_unsigned_literal("0xFFFF_FFFF_FFFF_FFFFuL"),
            u64::MAX
        );
        assert_eq!(parse_kotlin_unsigned_literal("4294967296U"), 4_294_967_296);
        assert_eq!(parse_kotlin_unsigned_literal("0b1u"), 1);
    }
}

/// A left-associative operator chain lowers without a native frame per
/// operand, in Java and in Kotlin.
#[cfg(test)]
mod left_spine_tests {
    use vlie_common::SyntaxKind;
    use vlie_parser::SyntaxNode;

    use crate::lower::LoweringCtx;
    use vlie_common::depth;

    use crate::lower::test_support::{
        left_chain, outer_binary_with_operator_less_lhs, right_chain, with_ctx,
    };
    use crate::{BinaryOp, Expr, ExprId, Literal, LiteralKind};

    type Lower = for<'a> fn(&mut LoweringCtx<'a>, &SyntaxNode) -> ExprId<'a>;

    /// Operand counts either side of the recursion limit (`MAX_DEPTH = 2_000`),
    /// and one well past it.
    const OPERANDS: [usize; 3] = [2_000, 2_001, 5_000];

    #[test]
    fn long_java_left_associative_chain_lowers_in_full() {
        for operands in OPERANDS {
            let node = left_chain(SyntaxKind::BINARY_EXPR, SyntaxKind::LITERAL_EXPR, operands);
            check_chain(&node, operands, crate::lower::lower_java::expr::lower_expr);
        }
    }

    #[test]
    fn long_kotlin_left_associative_chain_lowers_in_full() {
        for operands in OPERANDS {
            let node = left_chain(
                SyntaxKind::KT_BINARY_EXPR,
                SyntaxKind::KT_LITERAL_EXPR,
                operands,
            );
            check_chain(
                &node,
                operands,
                crate::lower::lower_kotlin::expr::lower_expr,
            );
        }
    }

    /// A right-nested chain lowers on an explicit heap stack, so chains at and
    /// well past `MAX_DEPTH` lower in full on a 2 MiB default-size stack with
    /// zero lowering diagnostics and no `Expr::Missing` (`REQ-9889`).
    #[test]
    fn long_right_nested_chain_lowers_in_full_on_default_stack() {
        let cases: [(SyntaxKind, SyntaxKind, Lower); 2] = [
            (
                SyntaxKind::BINARY_EXPR,
                SyntaxKind::LITERAL_EXPR,
                crate::lower::lower_java::expr::lower_expr,
            ),
            (
                SyntaxKind::KT_BINARY_EXPR,
                SyntaxKind::KT_LITERAL_EXPR,
                crate::lower::lower_kotlin::expr::lower_expr,
            ),
        ];
        let limit = depth::MAX_DEPTH as usize;
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                for (binary, literal, lower) in cases {
                    for operands in [limit, limit + 1, limit * 2] {
                        let node = right_chain(binary, literal, operands);
                        with_ctx(|ctx| {
                            lower(ctx, &node);
                            assert!(
                                ctx.source_map.diagnostics.is_empty(),
                                "{operands} operands: {:?}",
                                ctx.source_map.diagnostics
                            );
                            assert!(
                                !ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)),
                                "{operands} operands: unexpected Missing"
                            );
                            assert_eq!(ctx.exprs.len(), 2 * operands - 1);
                        });
                    }
                }
            })
            .expect("spawn the lowering thread")
            .join()
            .expect("the lowering completed");
    }

    /// `node` lowers to a left-leaning `BinaryOp` spine of `operands - 1` nodes
    /// over `operands` literals, allocated in source order, each mapped to its
    /// syntax node, with no `Missing` and no lowering diagnostic.
    fn check_chain(node: &SyntaxNode, operands: usize, lower: Lower) {
        with_ctx(|ctx| {
            let root = lower(ctx, node);
            assert!(ctx.source_map.diagnostics.is_empty(), "{operands} operands");
            assert!(
                !ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)),
                "{operands} operands"
            );
            assert_eq!(ctx.exprs.len(), 2 * operands - 1);
            let mut spine = Vec::new();
            let mut cur = root;
            while let Expr::BinaryOp { lhs, rhs, op } = &ctx.exprs[cur] {
                assert_eq!(*op, BinaryOp::Add);
                assert!(matches!(ctx.exprs[*rhs], Expr::Literal(_)));
                spine.push(cur);
                cur = *lhs;
            }
            assert_eq!(spine.len(), operands - 1);
            assert!(matches!(
                ctx.exprs[cur],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(1)
                })
            ));
            // Left to right: the innermost operand first, then each right
            // operand before the node that joins it.
            let mut order = vec![cur];
            for &id in spine.iter().rev() {
                let Expr::BinaryOp { rhs, .. } = ctx.exprs[id] else {
                    unreachable!("the spine holds binary nodes");
                };
                order.extend([rhs, id]);
            }
            assert!(order.windows(2).all(|w| w[0] < w[1]), "allocation order");
            // Each node keeps its own source pointer.
            let mut syntax = Some(node.clone());
            for &id in &spine {
                let link = syntax.take().expect("a syntax node per binary node");
                let ptr = ctx.source_map.expr_map_back[id]
                    .as_ref()
                    .expect("a binary node carries a CstPtr");
                assert_eq!(ptr.range, link.text_range());
                assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&id));
                syntax = link.first_child();
            }
        });
    }

    /// An interior spine link without a recognized operator ends the spine and
    /// lowers as an ordinary operand to `Expr::Missing`, without leaking its
    /// own operands into the arena, while the enclosing binary expression keeps
    /// its operator, right operand, and source pointers.
    #[test]
    fn interior_operator_less_spine_node_lowers_to_missing_operand() {
        let cases: [(SyntaxKind, SyntaxKind, Lower); 2] = [
            (
                SyntaxKind::BINARY_EXPR,
                SyntaxKind::LITERAL_EXPR,
                crate::lower::lower_java::expr::lower_expr,
            ),
            (
                SyntaxKind::KT_BINARY_EXPR,
                SyntaxKind::KT_LITERAL_EXPR,
                crate::lower::lower_kotlin::expr::lower_expr,
            ),
        ];
        for (binary, literal, lower) in cases {
            let outer = outer_binary_with_operator_less_lhs(binary, literal);
            let inner = outer.first_child().expect("inner operator-less binary");
            with_ctx(|ctx| {
                let root = lower(ctx, &outer);
                assert!(ctx.source_map.diagnostics.is_empty(), "{binary:?}");
                assert_eq!(
                    ctx.exprs.len(),
                    3,
                    "{binary:?} should allocate only inner Missing, outer rhs, and outer BinaryOp"
                );
                let Expr::BinaryOp { lhs, rhs, op } = ctx.exprs[root] else {
                    panic!("{binary:?} outer did not lower to BinaryOp");
                };
                assert_eq!(op, BinaryOp::Add);
                assert!(matches!(ctx.exprs[lhs], Expr::Missing), "{binary:?}");
                assert!(
                    matches!(
                        ctx.exprs[rhs],
                        Expr::Literal(Literal {
                            kind: LiteralKind::Int(3)
                        })
                    ),
                    "{binary:?}"
                );
                let inner_ptr = ctx.source_map.expr_map_back[lhs]
                    .as_ref()
                    .expect("inner Missing carries a CstPtr");
                assert_eq!(inner_ptr.range, inner.text_range());
                assert_eq!(ctx.source_map.expr_map.get(inner_ptr), Some(&lhs));
                let outer_ptr = ctx.source_map.expr_map_back[root]
                    .as_ref()
                    .expect("outer BinaryOp carries a CstPtr");
                assert_eq!(outer_ptr.range, outer.text_range());
                assert_eq!(ctx.source_map.expr_map.get(outer_ptr), Some(&root));
            });
        }
    }

    /// Build a synthetic Java `WHILE_STMT` chain nested `depth` levels deep
    /// ending in `return 42;`.
    fn synthetic_java_nested_while(depth: usize) -> SyntaxNode {
        use rowan::{GreenNodeBuilder, Language};
        use vlie_parser::VlieLang;
        let mut b = GreenNodeBuilder::new();
        for _ in 0..depth {
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::WHILE_STMT));
            b.token(VlieLang::kind_to_raw(SyntaxKind::WHILE_KW), "while");
            b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::LITERAL_EXPR));
            b.token(VlieLang::kind_to_raw(SyntaxKind::BOOL_LITERAL), "true");
            b.finish_node();
            b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
        }
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::RETURN_STMT));
        b.token(VlieLang::kind_to_raw(SyntaxKind::RETURN_KW), "return");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::LITERAL_EXPR));
        b.token(VlieLang::kind_to_raw(SyntaxKind::INT_LITERAL), "42");
        b.finish_node();
        b.token(VlieLang::kind_to_raw(SyntaxKind::SEMICOLON), ";");
        b.finish_node();
        for _ in 0..depth {
            b.finish_node();
        }
        SyntaxNode::new_root(b.finish())
    }

    /// Build a synthetic Kotlin `KT_WHILE_STMT` chain nested `depth` levels
    /// deep ending in `42`.
    fn synthetic_kotlin_nested_while(depth: usize) -> SyntaxNode {
        use rowan::{GreenNodeBuilder, Language};
        use vlie_parser::VlieLang;
        let mut b = GreenNodeBuilder::new();
        for _ in 0..depth {
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_WHILE_STMT));
            b.token(VlieLang::kind_to_raw(SyntaxKind::KT_WHILE_KW), "while");
            b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_LITERAL_EXPR));
            b.token(VlieLang::kind_to_raw(SyntaxKind::KT_TRUE_KW), "true");
            b.finish_node();
            b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
        }
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_LITERAL_EXPR));
        b.token(VlieLang::kind_to_raw(SyntaxKind::INT_LITERAL), "42");
        b.finish_node();
        for _ in 0..depth {
            b.finish_node();
        }
        SyntaxNode::new_root(b.finish())
    }

    /// Build a synthetic Java `IF_STMT` whose condition is
    /// `o instanceof R(R(...(int leaf)...))` nested `depth` levels deep and
    /// whose then-branch is `return leaf;`.
    fn synthetic_java_nested_record_pattern_if(depth: usize) -> SyntaxNode {
        use rowan::{GreenNodeBuilder, Language};
        use vlie_parser::VlieLang;
        let mut b = GreenNodeBuilder::new();
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::IF_STMT));
        b.token(VlieLang::kind_to_raw(SyntaxKind::IF_KW), "if");
        b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::INSTANCEOF_EXPR));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_EXPR));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_REF));
        b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "o");
        b.finish_node();
        b.finish_node();
        b.token(
            VlieLang::kind_to_raw(SyntaxKind::INSTANCEOF_KW),
            "instanceof",
        );
        for _ in 0..depth {
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::RECORD_PATTERN));
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::CLASS_TYPE));
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_REF));
            b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "R");
            b.finish_node();
            b.finish_node();
            b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
        }
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::TYPE_PATTERN));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::PRIMITIVE_TYPE));
        b.token(VlieLang::kind_to_raw(SyntaxKind::INT_KW), "int");
        b.finish_node();
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME));
        b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "leaf");
        b.finish_node();
        b.finish_node();
        for _ in 0..depth {
            b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
            b.finish_node();
        }
        b.finish_node(); // INSTANCEOF_EXPR
        b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::RETURN_STMT));
        b.token(VlieLang::kind_to_raw(SyntaxKind::RETURN_KW), "return");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_EXPR));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_REF));
        b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "leaf");
        b.finish_node();
        b.finish_node();
        b.token(VlieLang::kind_to_raw(SyntaxKind::SEMICOLON), ";");
        b.finish_node(); // RETURN_STMT
        b.finish_node(); // IF_STMT
        SyntaxNode::new_root(b.finish())
    }

    /// Build a synthetic Java colon `SWITCH_STMT` with `cases` non-empty groups.
    fn synthetic_java_colon_switch(cases: usize) -> SyntaxNode {
        use rowan::{GreenNodeBuilder, Language};
        use vlie_parser::VlieLang;
        let mut b = GreenNodeBuilder::new();
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::SWITCH_STMT));
        b.token(VlieLang::kind_to_raw(SyntaxKind::SWITCH_KW), "switch");
        b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_EXPR));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_REF));
        b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "x");
        b.finish_node();
        b.finish_node();
        b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::SWITCH_BODY));
        b.token(VlieLang::kind_to_raw(SyntaxKind::L_BRACE), "{");
        for i in 0..cases {
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::SWITCH_CASE));
            b.token(VlieLang::kind_to_raw(SyntaxKind::CASE_KW), "case");
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::LITERAL_EXPR));
            b.token(
                VlieLang::kind_to_raw(SyntaxKind::INT_LITERAL),
                &i.to_string(),
            );
            b.finish_node();
            b.token(VlieLang::kind_to_raw(SyntaxKind::COLON), ":");
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::EMPTY_STMT));
            b.token(VlieLang::kind_to_raw(SyntaxKind::SEMICOLON), ";");
            b.finish_node();
            b.finish_node();
        }
        b.token(VlieLang::kind_to_raw(SyntaxKind::R_BRACE), "}");
        b.finish_node();
        b.finish_node();
        SyntaxNode::new_root(b.finish())
    }

    /// Build a synthetic Java `BLOCK` with a local variable carrying `depth`
    /// nested `@A(@A(...(42)...))` annotations.
    fn synthetic_java_nested_annotation_local(depth: usize) -> SyntaxNode {
        use rowan::{GreenNodeBuilder, Language};
        use vlie_parser::VlieLang;
        let mut b = GreenNodeBuilder::new();
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::BLOCK));
        b.token(VlieLang::kind_to_raw(SyntaxKind::L_BRACE), "{");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::LOCAL_VAR_DECL));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::MODIFIER_LIST));
        for _ in 0..depth {
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::ANNOTATION));
            b.token(VlieLang::kind_to_raw(SyntaxKind::AT), "@");
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_REF));
            b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "A");
            b.finish_node();
            b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::ANNOTATION_ELEM));
        }
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::LITERAL_EXPR));
        b.token(VlieLang::kind_to_raw(SyntaxKind::INT_LITERAL), "42");
        b.finish_node();
        for _ in 0..depth {
            b.finish_node(); // ANNOTATION_ELEM
            b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
            b.finish_node(); // ANNOTATION
        }
        b.finish_node(); // MODIFIER_LIST
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::PRIMITIVE_TYPE));
        b.token(VlieLang::kind_to_raw(SyntaxKind::INT_KW), "int");
        b.finish_node();
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::DECLARATOR));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME));
        b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "v");
        b.finish_node();
        b.finish_node();
        b.token(VlieLang::kind_to_raw(SyntaxKind::SEMICOLON), ";");
        b.finish_node(); // LOCAL_VAR_DECL
        b.token(VlieLang::kind_to_raw(SyntaxKind::R_BRACE), "}");
        b.finish_node(); // BLOCK
        SyntaxNode::new_root(b.finish())
    }

    /// Build a synthetic Kotlin `KT_BLOCK` containing nested annotated local
    /// properties whose annotation values are themselves `KT_BLOCK`s nested
    /// `depth` levels deep.
    fn synthetic_kotlin_nested_annotation_blocks(depth: usize) -> SyntaxNode {
        use rowan::{GreenNodeBuilder, Language};
        use vlie_parser::VlieLang;
        let mut b = GreenNodeBuilder::new();
        for _ in 0..depth {
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_BLOCK));
            b.token(VlieLang::kind_to_raw(SyntaxKind::L_BRACE), "{");
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_PROPERTY_DECL));
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_MODIFIER_LIST));
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_ANNOTATION));
            b.token(VlieLang::kind_to_raw(SyntaxKind::AT), "@");
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_ANNOTATION_ENTRY));
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_NAME_REF));
            b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "A");
            b.finish_node();
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_VALUE_ARG_LIST));
            b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_VALUE_ARG));
        }
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_LITERAL_EXPR));
        b.token(VlieLang::kind_to_raw(SyntaxKind::INT_LITERAL), "42");
        b.finish_node();
        for _ in 0..depth {
            b.finish_node(); // KT_VALUE_ARG
            b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
            b.finish_node(); // KT_VALUE_ARG_LIST
            b.finish_node(); // KT_ANNOTATION_ENTRY
            b.finish_node(); // KT_ANNOTATION
            b.finish_node(); // KT_MODIFIER_LIST
            b.token(VlieLang::kind_to_raw(SyntaxKind::KT_VAL_KW), "val");
            b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_NAME));
            b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "v");
            b.finish_node();
            b.finish_node(); // KT_PROPERTY_DECL
            b.token(VlieLang::kind_to_raw(SyntaxKind::R_BRACE), "}");
            b.finish_node(); // KT_BLOCK
        }
        SyntaxNode::new_root(b.finish())
    }

    /// Deep synthetic CSTs past `MAX_DEPTH` for statements, record patterns
    /// with introduced bindings, colon switches, and nested annotation values
    /// lower in full on a 2 MiB default-size stack (`REQ-9889`).
    #[test]
    fn deep_synthetic_statements_patterns_annotations_and_switch_lower_on_default_stack() {
        let deep = depth::MAX_DEPTH as usize + 200;
        let kt_ann_depth = 500usize;
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                // 1. Java nested statements past MAX_DEPTH.
                let java_while = synthetic_java_nested_while(deep);
                with_ctx(|ctx| {
                    let root = crate::lower::lower_java::driver::run_stmt_or_expr(ctx, &java_while);
                    assert!(ctx.source_map.diagnostics.is_empty());
                    assert!(!ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)));
                    let mut count = 0usize;
                    let mut cur = root;
                    while let Expr::Loop { body, .. } = ctx.exprs[cur] {
                        count += 1;
                        let Expr::Block {
                            ref stmts, tail, ..
                        } = ctx.exprs[body]
                        else {
                            panic!("expected Expr::Block inside while loop");
                        };
                        cur = tail
                            .or_else(|| {
                                stmts.iter().rev().find_map(|&s| match ctx.stmts[s] {
                                    crate::Stmt::Expr(e) => Some(e),
                                    _ => None,
                                })
                            })
                            .expect("while body expression");
                    }
                    assert_eq!(count, deep);
                    assert!(matches!(
                        ctx.exprs[cur],
                        Expr::Return { value: Some(_), .. }
                    ));
                });

                // 2. Kotlin nested statements past MAX_DEPTH.
                let kt_while = synthetic_kotlin_nested_while(deep);
                with_ctx(|ctx| {
                    let root = crate::lower::lower_kotlin::driver::run_stmt_or_expr(ctx, &kt_while);
                    assert!(ctx.source_map.diagnostics.is_empty());
                    assert!(!ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)));
                    let mut count = 0usize;
                    let mut cur = root;
                    while let Expr::Loop { body, .. } = ctx.exprs[cur] {
                        count += 1;
                        let Expr::Block {
                            ref stmts, tail, ..
                        } = ctx.exprs[body]
                        else {
                            panic!("expected Expr::Block inside while loop");
                        };
                        cur = tail
                            .or_else(|| {
                                stmts.iter().rev().find_map(|&s| match ctx.stmts[s] {
                                    crate::Stmt::Expr(e) => Some(e),
                                    _ => None,
                                })
                            })
                            .expect("while body expression");
                    }
                    assert_eq!(count, deep);
                    assert!(matches!(
                        ctx.exprs[cur],
                        Expr::Literal(Literal {
                            kind: LiteralKind::Int(42)
                        })
                    ));
                });

                // 3. Java nested record pattern past MAX_DEPTH with introduced binding.
                let java_pat_if = synthetic_java_nested_record_pattern_if(deep);
                with_ctx(|ctx| {
                    let root =
                        crate::lower::lower_java::driver::run_stmt_or_expr(ctx, &java_pat_if);
                    assert!(ctx.source_map.diagnostics.is_empty());
                    assert!(!ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)));
                    let Expr::If {
                        condition,
                        then_branch,
                        ..
                    } = ctx.exprs[root]
                    else {
                        panic!("expected Expr::If");
                    };
                    let Expr::TypeCheck {
                        pattern: Some(mut pat),
                        ..
                    } = ctx.exprs[condition]
                    else {
                        panic!("expected Expr::TypeCheck with pattern");
                    };
                    let mut pat_depth = 0usize;
                    while let crate::Pat::Destructure { ref fields, .. } = ctx.pats[pat] {
                        pat_depth += 1;
                        pat = fields[0];
                    }
                    assert_eq!(pat_depth, deep);
                    let leaf_binding = match ctx.pats[pat] {
                        crate::Pat::TypeTest {
                            binding: Some(b), ..
                        }
                        | crate::Pat::Bind { binding: b, .. } => b,
                        ref other => panic!("expected leaf pattern binding, got {other:?}"),
                    };
                    assert_eq!(ctx.bindings[leaf_binding].name, "leaf");
                    // `return leaf;` in the `then` branch must preserve the `leaf` reference.
                    let Expr::Return {
                        value: Some(ret_val),
                        ..
                    } = ctx.exprs[then_branch]
                    else {
                        panic!("expected Expr::Return in if then_branch");
                    };
                    assert!(matches!(
                        &ctx.exprs[ret_val],
                        Expr::Path(p) if p.segments.last().is_some_and(|s| s.as_str() == "leaf")
                    ));
                });

                // 4. Java colon switch with MAX_DEPTH + 200 cases (driver/switch.rs regression).
                let java_switch = synthetic_java_colon_switch(deep);
                with_ctx(|ctx| {
                    let root =
                        crate::lower::lower_java::driver::run_stmt_or_expr(ctx, &java_switch);
                    assert!(ctx.source_map.diagnostics.is_empty());
                    assert!(!ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)));
                    let Expr::Match { ref arms, .. } = ctx.exprs[root] else {
                        panic!("expected Expr::Match");
                    };
                    assert_eq!(arms.len(), deep);
                });

                // 5. Java nested annotations on local var past MAX_DEPTH.
                let java_ann = synthetic_java_nested_annotation_local(deep);
                with_ctx(|ctx| {
                    let _ =
                        crate::lower::lower_java::driver::run_block_inserting(ctx, &java_ann, None);
                    assert!(ctx.source_map.diagnostics.is_empty());
                    assert_eq!(ctx.annotation_values.len(), 1);
                    assert!(matches!(
                        ctx.exprs[ctx.annotation_values[0]],
                        Expr::Literal(Literal {
                            kind: LiteralKind::Int(42)
                        })
                    ));
                });

                // 6. Kotlin nested annotation-block reentry (3,500 CST nodes deep).
                let kt_ann = synthetic_kotlin_nested_annotation_blocks(kt_ann_depth);
                with_ctx(|ctx| {
                    let _ = crate::lower::lower_kotlin::driver::run_block(ctx, &kt_ann);
                    assert!(ctx.source_map.diagnostics.is_empty());
                    assert!(!ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)));
                    assert_eq!(ctx.annotation_values.len(), kt_ann_depth);
                });
            })
            .expect("spawn deep synthetic lowering thread")
            .join()
            .expect("deep synthetic lowering completed without stack overflow");
    }
}
