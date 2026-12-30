// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resynchronization after a syntax error.
//!
//! When a construct ends inside a fault, the loop that reads the next one
//! skips tokens, reporting none, up to a token that can start what the loop
//! reads. javac's parser recovers this way, so the tokens of one fault give
//! one error.

use std::cell::RefCell;

use rustc_hash::FxHashMap;
use vlie_common::{DiagnosticKind, SyntaxKind};

use super::lookahead;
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

/// When the parser stands inside the last fault in a switch body, skip,
/// reporting nothing, to the next `case` or `default` of that body or to its
/// `}`. One skip passes at most `MAX_RECOVERY_TOKENS` tokens.
pub(crate) fn resync_in_switch_body(p: &mut Parser) {
    if !p.inside_fault() {
        return;
    }
    let mut depth = 0u32;
    p.skip_to_recovery_point(|p| {
        match p.current() {
            SyntaxKind::CASE_KW | SyntaxKind::DEFAULT_KW | SyntaxKind::R_BRACE if depth == 0 => {
                return true;
            }
            SyntaxKind::L_BRACE => depth += 1,
            SyntaxKind::R_BRACE => depth -= 1,
            _ => {}
        }
        false
    });
}

/// Where a Java member body ends in full and diet mode.
#[derive(Copy, Clone)]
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

/// The end of each block found so far, by the position of its `{`. Bodies
/// nest, so one pass over a body answers for the bodies in it.
#[derive(Default)]
pub(in crate::parser) struct BodyEnds(RefCell<FxHashMap<usize, MemberBodyEnd>>);

/// Whether the `static` at `index` and the modifiers after it precede a type
/// declaration.
fn static_declares_type(p: &Parser, index: usize) -> bool {
    let mut next = index;
    while lookahead::is_modifier_keyword(p.nth(next)) {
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
    let start = p.current_pos();
    let mut ends = p.scans.bodies.0.borrow_mut();
    if !ends.contains_key(&start) {
        scan_body(p, &mut ends);
    }
    let limit = start + p.tokens_left();
    match ends.get(&start) {
        Some(end) if end.position <= limit => *end,
        // The body around this one ends before it does.
        _ => MemberBodyEnd {
            position: limit,
            stray_modifier: None,
        },
    }
}

/// A block a scan is in. The tokens of the blocks inside it are theirs alone.
struct OpenBlock {
    /// Absolute position of its `{`.
    start: usize,
    /// How many array initializers are open in it.
    arrays: usize,
    paren_depth: usize,
    /// The depth of the parentheses that hold an annotation's arguments.
    annotation_depth: Option<usize>,
    /// Where the modifiers just passed start.
    prefix: Option<usize>,
    previous: SyntaxKind,
    /// An end inside parentheses, whose `)` would prove it wrong.
    pending: Option<(usize, MemberBodyEnd)>,
    /// Where an access modifier ended the block.
    end: Option<MemberBodyEnd>,
}

impl OpenBlock {
    fn new(start: usize) -> OpenBlock {
        OpenBlock {
            start,
            arrays: 0,
            paren_depth: 0,
            annotation_depth: None,
            prefix: None,
            previous: SyntaxKind::L_BRACE,
            pending: None,
            end: None,
        }
    }

    /// Where the block ends, when nothing ends it before `position`.
    fn close(self, position: usize) -> MemberBodyEnd {
        self.end
            .or(self.pending.map(|(_, end)| end))
            .unwrap_or(MemberBodyEnd {
                position,
                stray_modifier: None,
            })
    }

    /// Whether a `{` after the last token opens an array initializer.
    fn opens_array(&self) -> bool {
        use SyntaxKind as K;
        matches!(self.previous, K::EQ | K::R_BRACKET)
            || self.annotation_depth.is_some() && self.previous == K::L_PAREN
            || self.arrays > 0 && matches!(self.previous, K::L_BRACE | K::COMMA)
    }

    /// End the block at the access modifier at `index`, or at the modifiers
    /// before it, unless it belongs to an `instanceof` pattern.
    fn end_at_access_modifier(&mut self, p: &Parser, index: usize) {
        let beginning = match self.prefix {
            Some(prefix) if self.annotation_depth.is_none() => prefix,
            _ => index,
        };
        if p.nth(beginning - 1) == SyntaxKind::INSTANCEOF_KW {
            return;
        }
        let end = MemberBodyEnd {
            position: p.current_pos() + beginning,
            stray_modifier: Some(StrayModifier {
                error: DiagnosticKind::JExpectedRBrace,
                start: p.nth_token_start(index),
                end: p.nth_token_end(index),
                annotations: (beginning < index
                    && lookahead::annotations_end(p, beginning) == Some(index))
                .then(|| (p.nth_token_start(beginning), p.nth_token_end(index - 1))),
            }),
        };
        if self.paren_depth == 0 {
            self.end.get_or_insert(end);
        } else {
            // A later matching ')' proves this token was inside the body.
            self.pending.get_or_insert((self.paren_depth, end));
        }
    }

    /// Pass the modifier or annotation at `index` as the start of what may be
    /// the next member, and return the offset after it. `None` when the token
    /// there is neither, or stands in an annotation's arguments.
    fn pass_modifier(&mut self, p: &Parser, index: usize) -> Option<usize> {
        use SyntaxKind as K;
        if self.annotation_depth.is_some() {
            return None;
        }
        let kind = p.nth(index);
        if kind == K::AT
            && let Some(after_name) = lookahead::annotation_name_end(p, index)
        {
            self.prefix.get_or_insert(index);
            self.previous = K::IDENT;
            if p.nth(after_name) != K::L_PAREN {
                return Some(after_name);
            }
            self.paren_depth += 1;
            self.annotation_depth = Some(self.paren_depth);
            self.previous = K::L_PAREN;
            return Some(after_name + 1);
        }
        if lookahead::is_modifier_keyword(kind) || p.nth_is_ident(index, "sealed") {
            self.prefix.get_or_insert(index);
            self.previous = kind;
            return Some(index + 1);
        }
        if p.nth_is_ident(index, "non")
            && p.nth(index + 1) == K::MINUS
            && p.nth_is_ident(index + 2, "sealed")
        {
            self.prefix.get_or_insert(index);
            self.previous = K::IDENT;
            return Some(index + 3);
        }
        self.prefix = None;
        None
    }

    fn close_paren(&mut self) {
        if self.annotation_depth == Some(self.paren_depth) {
            self.annotation_depth = None;
        }
        self.paren_depth = self.paren_depth.saturating_sub(1);
        if self
            .pending
            .as_ref()
            .is_some_and(|(depth, _)| *depth > self.paren_depth)
        {
            self.pending = None;
        }
    }
}

/// Find the end of the block whose `{` is at the cursor, and of each block
/// inside it.
fn scan_body(p: &Parser, ends: &mut FxHashMap<usize, MemberBodyEnd>) {
    use SyntaxKind as K;

    let cursor = p.current_pos();
    let mut outer = Vec::new();
    let mut block = OpenBlock::new(cursor);
    let mut index = 1;
    loop {
        let kind = p.nth(index);
        if matches!(kind, K::PUBLIC_KW | K::PROTECTED_KW | K::PRIVATE_KW) {
            block.end_at_access_modifier(p, index);
        } else if kind == K::STATIC_KW
            && block.arrays == 0
            && block.paren_depth == 0
            && matches!(block.previous, K::L_BRACE | K::R_BRACE | K::SEMICOLON)
            && static_declares_type(p, index)
        {
            block.end.get_or_insert(MemberBodyEnd {
                position: cursor + index,
                stray_modifier: Some(StrayModifier {
                    error: DiagnosticKind::JUnexpectedInStatement,
                    start: p.nth_token_start(index),
                    end: p.nth_token_end(index),
                    annotations: None,
                }),
            });
        }
        if let Some(next) = block.pass_modifier(p, index) {
            index = next;
            continue;
        }
        match kind {
            K::EOF => {
                for open in outer.into_iter().chain([block]) {
                    ends.insert(open.start, open.close(cursor + index));
                }
                return;
            }
            K::L_PAREN => block.paren_depth += 1,
            K::R_PAREN => block.close_paren(),
            K::L_BRACE if block.opens_array() => block.arrays += 1,
            K::L_BRACE => {
                outer.push(std::mem::replace(
                    &mut block,
                    OpenBlock::new(cursor + index),
                ));
                index += 1;
                continue;
            }
            K::R_BRACE if block.arrays > 0 => block.arrays -= 1,
            K::R_BRACE => {
                ends.insert(block.start, block.close(cursor + index + 1));
                let Some(around) = outer.pop() else {
                    return;
                };
                block = around;
            }
            _ => {}
        }
        block.previous = kind;
        index += 1;
    }
}
