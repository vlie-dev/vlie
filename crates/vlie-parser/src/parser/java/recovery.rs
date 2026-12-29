// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resynchronization after a syntax error (ADR-0404).
//!
//! When a construct ends inside a fault, the loop that reads the next one
//! skips tokens, reporting none, up to a token that can start what the loop
//! reads. javac's parser recovers this way, so the tokens of one fault give
//! one error.

use vlie_common::{DiagnosticKind, SyntaxKind};

use crate::parser::core::Parser;

/// The tokens a resynchronizing loop stops at, besides `;`, which ends the
/// skip after it, and the tokens every loop stops at: `public`, `final`,
/// `abstract`, `@`, `class`, `interface`, `enum` and the end of the file.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResyncStops {
    /// `import`, at the top of a compilation unit before its first type.
    pub(crate) import: bool,
    /// A token that starts a member: a brace, another modifier, `<`, a
    /// primitive type or `void`.
    pub(crate) member: bool,
    /// An identifier, which may start a type.
    pub(crate) identifier: bool,
    /// A keyword that starts a statement.
    pub(crate) statement: bool,
}

impl ResyncStops {
    /// A class, interface, record or enum body between members.
    pub(crate) const MEMBERS: ResyncStops = ResyncStops {
        import: false,
        member: true,
        identifier: true,
        statement: false,
    };

    /// A class body whose `{` is missing.
    pub(crate) const BODY_OPEN: ResyncStops = ResyncStops {
        import: false,
        member: true,
        identifier: false,
        statement: false,
    };

    /// A compilation unit between its type declarations.
    pub(crate) const TYPE_DECLARATIONS: ResyncStops = ResyncStops {
        import: false,
        member: false,
        identifier: false,
        statement: false,
    };

    /// A block between statements.
    pub(crate) const STATEMENTS: ResyncStops = ResyncStops {
        import: false,
        member: true,
        identifier: true,
        statement: true,
    };

    fn stops_at(self, kind: SyntaxKind) -> bool {
        match kind {
            SyntaxKind::PUBLIC_KW
            | SyntaxKind::FINAL_KW
            | SyntaxKind::ABSTRACT_KW
            | SyntaxKind::AT
            | SyntaxKind::EOF
            | SyntaxKind::CLASS_KW
            | SyntaxKind::INTERFACE_KW
            | SyntaxKind::ENUM_KW => true,
            SyntaxKind::IMPORT_KW => self.import,
            SyntaxKind::L_BRACE
            | SyntaxKind::R_BRACE
            | SyntaxKind::PRIVATE_KW
            | SyntaxKind::PROTECTED_KW
            | SyntaxKind::STATIC_KW
            | SyntaxKind::TRANSIENT_KW
            | SyntaxKind::NATIVE_KW
            | SyntaxKind::VOLATILE_KW
            | SyntaxKind::SYNCHRONIZED_KW
            | SyntaxKind::STRICTFP_KW
            | SyntaxKind::LT
            | SyntaxKind::BYTE_KW
            | SyntaxKind::SHORT_KW
            | SyntaxKind::CHAR_KW
            | SyntaxKind::INT_KW
            | SyntaxKind::LONG_KW
            | SyntaxKind::FLOAT_KW
            | SyntaxKind::DOUBLE_KW
            | SyntaxKind::BOOLEAN_KW
            | SyntaxKind::VOID_KW => self.member,
            SyntaxKind::IDENT => self.identifier,
            SyntaxKind::CASE_KW
            | SyntaxKind::DEFAULT_KW
            | SyntaxKind::IF_KW
            | SyntaxKind::FOR_KW
            | SyntaxKind::WHILE_KW
            | SyntaxKind::DO_KW
            | SyntaxKind::TRY_KW
            | SyntaxKind::SWITCH_KW
            | SyntaxKind::RETURN_KW
            | SyntaxKind::THROW_KW
            | SyntaxKind::BREAK_KW
            | SyntaxKind::CONTINUE_KW
            | SyntaxKind::ELSE_KW
            | SyntaxKind::FINALLY_KW
            | SyntaxKind::CATCH_KW
            | SyntaxKind::THIS_KW
            | SyntaxKind::SUPER_KW
            | SyntaxKind::NEW_KW
            | SyntaxKind::ASSERT_KW => self.statement,
            _ => false,
        }
    }
}

/// When the parser stands inside the last fault, skip to the next token in
/// `stops`, past a `;` that comes first, wrapping what it skips in one
/// `ERROR` node and reporting nothing. One skip passes at most
/// `MAX_RECOVERY_TOKENS` tokens.
pub(crate) fn resync_after_fault(p: &mut Parser, stops: ResyncStops) {
    if !p.inside_fault() {
        return;
    }
    let mut after_semicolon = false;
    p.skip_to_recovery_point(|p| {
        if after_semicolon || stops.stops_at(p.current()) {
            return true;
        }
        after_semicolon = p.at(SyntaxKind::SEMICOLON);
        false
    });
}

/// Where a Java member body ends in full and diet mode.
pub(crate) struct MemberBodyEnd {
    /// Absolute position of the first token outside the body.
    pub(crate) position: usize,
    /// The modifier that forced the body to end.
    pub(crate) stray_modifier: Option<StrayModifier>,
}

/// A modifier that starts no statement, at which a body ends so that it and
/// what follows read as the next member.
#[derive(Copy, Clone)]
pub(crate) struct StrayModifier {
    /// The error it is reported as.
    pub(crate) error: DiagnosticKind,
    /// Its start offset.
    pub(crate) start: u32,
    /// Its end offset.
    pub(crate) end: u32,
    /// The start and the end of the annotations before it, when nothing else
    /// stands between the body's end and it.
    pub(crate) annotations: Option<(u32, u32)>,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Brace {
    Block,
    Array,
}

/// Whether the `static` at `index` and the modifiers after it precede a type
/// declaration.
fn static_declares_type(p: &Parser, index: usize) -> bool {
    let mut next = index;
    while super::declarations::is_modifier_keyword(p.nth(next)) {
        next += 1;
    }
    matches!(
        p.nth(next),
        SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW
    ) || p.nth_is_ident(next, "record") && p.nth(next + 1) == SyntaxKind::IDENT
}

/// Find the end of a member body starting at the current opening brace.
///
/// `static` before a type declaration ends the body where a statement would
/// start. An access modifier can recover through an unfinished expression, including
/// an array initializer. Nested blocks, balanced parentheses, and the modifier
/// prefix of an `instanceof` pattern keep their contents in the body. Complete
/// annotations and modifiers ahead of a recovery boundary belong to the
/// following member.
pub(crate) fn member_body_end(p: &Parser) -> MemberBodyEnd {
    use SyntaxKind as K;

    let start = p.current_pos();
    let mut index = 1;
    let mut braces = Vec::new();
    let mut block_depth = 0;
    let mut paren_depth = 0usize;
    let mut annotation_depth = None;
    let mut pending = None;
    let mut prefix = None;
    let mut previous = K::L_BRACE;
    loop {
        let kind = p.nth(index);
        if kind == K::EOF || kind == K::R_BRACE && braces.is_empty() {
            if let Some((_, end)) = pending {
                return end;
            }
            return MemberBodyEnd {
                position: start + index + usize::from(kind == K::R_BRACE),
                stray_modifier: None,
            };
        }
        // javac's parser finds no statement at `static` and leaves the body
        // there. Before a type declaration, that makes it a member.
        if kind == K::STATIC_KW
            && block_depth == 0
            && paren_depth == 0
            && braces.is_empty()
            && matches!(previous, K::L_BRACE | K::R_BRACE | K::SEMICOLON)
            && static_declares_type(p, index)
        {
            return MemberBodyEnd {
                position: start + index,
                stray_modifier: Some(StrayModifier {
                    error: DiagnosticKind::JUnexpectedInStatement,
                    start: p.nth_token_start(index),
                    end: p.nth_token_end(index),
                    annotations: None,
                }),
            };
        }
        if block_depth == 0 && matches!(kind, K::PUBLIC_KW | K::PROTECTED_KW | K::PRIVATE_KW) {
            let beginning = if annotation_depth.is_none() {
                prefix.unwrap_or(index)
            } else {
                index
            };
            if p.nth(beginning - 1) != K::INSTANCEOF_KW {
                let end = MemberBodyEnd {
                    position: start + beginning,
                    stray_modifier: Some(StrayModifier {
                        error: DiagnosticKind::JExpectedRBrace,
                        start: p.nth_token_start(index),
                        end: p.nth_token_end(index),
                        annotations: (beginning < index
                            && super::expressions::skip_type_annotations(p, beginning) == index)
                            .then(|| (p.nth_token_start(beginning), p.nth_token_end(index - 1))),
                    }),
                };
                if paren_depth == 0 {
                    return end;
                }
                // A later matching ')' proves this token was inside the body.
                pending.get_or_insert((paren_depth, end));
            }
        }

        if block_depth == 0 && annotation_depth.is_none() {
            if kind == K::AT
                && let Some(after_name) = super::declarations::annotation_name_end(p, index)
            {
                prefix.get_or_insert(index);
                index = after_name;
                if p.nth(index) == K::L_PAREN {
                    paren_depth += 1;
                    annotation_depth = Some(paren_depth);
                    previous = K::L_PAREN;
                    index += 1;
                } else {
                    previous = K::IDENT;
                }
                continue;
            }
            if super::declarations::is_modifier_keyword(kind) || p.nth_is_ident(index, "sealed") {
                prefix.get_or_insert(index);
            } else if p.nth_is_ident(index, "non")
                && p.nth(index + 1) == K::MINUS
                && p.nth_is_ident(index + 2, "sealed")
            {
                prefix.get_or_insert(index);
                index += 3;
                previous = K::IDENT;
                continue;
            } else {
                prefix = None;
            }
        }

        if block_depth == 0 {
            match kind {
                K::L_PAREN => paren_depth += 1,
                K::R_PAREN => {
                    if annotation_depth == Some(paren_depth) {
                        annotation_depth = None;
                    }
                    paren_depth = paren_depth.saturating_sub(1);
                    if pending
                        .as_ref()
                        .is_some_and(|(depth, _)| *depth > paren_depth)
                    {
                        pending = None;
                    }
                }
                _ => {}
            }
        }

        if kind == K::L_BRACE {
            let array = matches!(previous, K::EQ | K::R_BRACKET)
                || annotation_depth.is_some() && previous == K::L_PAREN
                || braces.last() == Some(&Brace::Array)
                    && matches!(previous, K::L_BRACE | K::COMMA);
            if array {
                braces.push(Brace::Array);
            } else {
                braces.push(Brace::Block);
                block_depth += 1;
            }
        } else if kind == K::R_BRACE && braces.pop() == Some(Brace::Block) {
            block_depth -= 1;
        }
        previous = kind;
        index += 1;
    }
}
