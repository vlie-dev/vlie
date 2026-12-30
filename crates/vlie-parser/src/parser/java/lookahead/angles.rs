// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type arguments and comparisons: what each `<` opens.

use std::cell::RefCell;

use rustc_hash::FxHashMap;
use vlie_common::SyntaxKind;

use super::{annotation_end, is_primitive};
use crate::parser::core::Parser;

/// Whether `kind` closes at least one type argument list.
pub(crate) fn is_closing_angle(kind: SyntaxKind) -> bool {
    closing_angles(kind) > 0
}

/// How many type argument lists `kind` closes: `>>` lexes as one token.
fn closing_angles(kind: SyntaxKind) -> usize {
    match kind {
        SyntaxKind::GT => 1,
        SyntaxKind::GT_GT => 2,
        SyntaxKind::GT_GT_GT => 3,
        _ => 0,
    }
}

/// Which tokens a scan of a type argument list passes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TypeArgs {
    /// Only those a type argument can hold (JLS 4.5.1), where a `<` may
    /// compare instead.
    Strict,
    /// Any but `;`, a brace and the end of the file, where the grammar
    /// admits a type, so a malformed argument stays inside the list.
    Tolerant,
}

/// What a scan found for one `<`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Angle {
    /// The position after the token that closes the list, and whether that
    /// token closes no enclosing list with it.
    close: Option<(usize, bool)>,
    /// Whether a name stands right after another one or after an inner list, as
    /// it does where the closer is missing: `List<Integer value`.
    adjacent_names: bool,
}

/// What the scans have found, by the position of the `<`. One scan answers
/// for every `<` it passes, so a list of comparisons, `f(a < b, a < c, ...)`,
/// is read once and not once for each operator.
#[derive(Debug, Default)]
pub(crate) struct AngleMemo(RefCell<FxHashMap<(usize, TypeArgs), Angle>>);

/// The offset after the type argument list whose `<` is at `at`. A closer
/// that ends the list may close enclosing ones with it.
pub(crate) fn type_args_end(p: &Parser, at: usize, tokens: TypeArgs) -> Option<usize> {
    let (end, _) = angle_at(p, at, tokens)?.close?;
    Some(end - p.current_pos())
}

/// Whether the `<` at the cursor opens type arguments where the grammar
/// admits them. Two names side by side count as a list with its closer
/// missing, which the parse of the list reports.
pub(crate) fn type_args_ahead(p: &Parser) -> bool {
    angle_at(p, 0, TypeArgs::Tolerant)
        .is_some_and(|angle| angle.close.is_some() || angle.adjacent_names)
}

/// Whether the `<` at `at` opens type arguments whose closer is missing before
/// a name, where a statement may start with a type or an expression.
pub(crate) fn unclosed_type_args_at(p: &Parser, at: usize) -> bool {
    angle_at(p, at, TypeArgs::Strict)
        .is_some_and(|angle| angle.close.is_none() && angle.adjacent_names)
}

/// Whether the `<` at `at`, after a name in an expression, opens the type
/// arguments of a method reference's type (JLS 15.13) rather than comparing.
/// Extra closing angles keep a shift possible, so the closer must be exact.
pub(crate) fn parameterized_type_operand_at(p: &Parser, at: usize) -> bool {
    let Some((end, true)) = angle_at(p, at, TypeArgs::Strict).and_then(|angle| angle.close) else {
        return false;
    };
    matches!(
        p.nth(end - p.current_pos()),
        SyntaxKind::DOT | SyntaxKind::L_BRACKET | SyntaxKind::COLON_COLON
    )
}

fn angle_at(p: &Parser, at: usize, tokens: TypeArgs) -> Option<Angle> {
    if p.nth(at) != SyntaxKind::LT {
        return None;
    }
    let key = (p.current_pos() + at, tokens);
    let mut memo = p.scans.angles.0.borrow_mut();
    if !memo.contains_key(&key) {
        scan_angles(p, at, tokens, &mut memo);
    }
    memo.get(&key).copied()
}

/// Resolve the `<` at `at` and every one passed on the way to its closer.
fn scan_angles(
    p: &Parser,
    at: usize,
    tokens: TypeArgs,
    memo: &mut FxHashMap<(usize, TypeArgs), Angle>,
) {
    let start = p.current_pos();
    let mut open = Vec::new();
    let mut last_adjacent_names = None;
    let mut next = at;
    loop {
        let kind = p.nth(next);
        let mut resolve = |opened: usize, close: Option<(usize, bool)>| {
            memo.insert(
                (start + opened, tokens),
                Angle {
                    close,
                    adjacent_names: last_adjacent_names.is_some_and(|names| names > opened),
                },
            );
        };
        match kind {
            SyntaxKind::LT => open.push(next),
            SyntaxKind::GT | SyntaxKind::GT_GT | SyntaxKind::GT_GT_GT => {
                let closes = closing_angles(kind);
                for closed in 1..=closes {
                    if let Some(opened) = open.pop() {
                        resolve(opened, Some((start + next + 1, closed == closes)));
                    }
                }
                if open.is_empty() {
                    return;
                }
                if p.nth(next + 1) == SyntaxKind::IDENT {
                    last_adjacent_names = Some(next);
                }
            }
            SyntaxKind::AT => {
                match annotation_end(p, next) {
                    Some(after) => next = after,
                    None => next += 1,
                }
                continue;
            }
            SyntaxKind::IDENT => {
                if p.nth(next + 1) == SyntaxKind::IDENT {
                    last_adjacent_names = Some(next);
                }
            }
            _ => {
                let ends = matches!(
                    kind,
                    SyntaxKind::SEMICOLON
                        | SyntaxKind::L_BRACE
                        | SyntaxKind::R_BRACE
                        | SyntaxKind::EOF
                ) || (tokens == TypeArgs::Strict && !is_type_argument_token(kind));
                if ends {
                    for opened in open {
                        resolve(opened, None);
                    }
                    return;
                }
            }
        }
        next += 1;
    }
}

/// Whether `kind`, besides an angle bracket and an annotation, can stand in a
/// type argument.
fn is_type_argument_token(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::IDENT
            | SyntaxKind::QUESTION
            | SyntaxKind::EXTENDS_KW
            | SyntaxKind::SUPER_KW
            | SyntaxKind::DOT
            | SyntaxKind::L_BRACKET
            | SyntaxKind::R_BRACKET
            | SyntaxKind::COMMA
    ) || is_primitive(kind)
}

#[cfg(test)]
mod tests {
    use crate::lexer;
    use crate::parser::ParseMode;
    use crate::parser::core::Parser;
    use crate::parser::token_source::TokenSource;

    use super::parameterized_type_operand_at;

    #[test]
    fn type_arguments_need_an_exact_closer_and_a_suffix() {
        // javac 25 compiles the references, shifts, and lone comparison.
        // It parses the comparison chains as operators and rejects a
        // relational operator's boolean left operand during attribution.
        for (source, matched) in [
            ("Box<T>::new", true),
            ("Box<List<T>>::new", true),
            ("Box<List<List<T>>>::new", true),
            ("a < b > c", false),
            ("a < b >> c[0]", false),
            ("a < b >>> c[0]", false),
            ("a < b < c >> d", false),
            ("a < b < c < d >>> e", false),
            ("a < b", false),
            // A comparison ahead of a reference in one argument list: the
            // scan of the first `<` answers for the second too.
            ("a < b, Box<T>::new", false),
        ] {
            let lex = lexer::java::token_stream(source);
            let tokens = TokenSource::new(&lex.tokens, source);
            let parser = Parser::new(tokens, ParseMode::Full);
            assert_eq!(
                parameterized_type_operand_at(&parser, 1),
                matched,
                "{source}"
            );
        }
    }
}
