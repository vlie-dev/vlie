// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where declarations start, and which words are contextual keywords there.

use std::cell::RefCell;

use rustc_hash::FxHashMap;
use vlie_common::SyntaxKind;

use super::{
    TypeArgs, annotation_end, annotations_end, dimensions_end, element_type_end,
    is_modifier_keyword, is_name_like, is_primitive, scan_element_type, type_args_end, type_end,
    unclosed_type_args_at,
};
use crate::parser::core::Parser;

/// The offset after the modifiers at `at`: annotations, modifier keywords,
/// `sealed` and `non-sealed`. `None` when an annotation has no name or never
/// ends.
pub(crate) fn modifiers_end(p: &Parser, at: usize) -> Option<usize> {
    scan_modifiers(p, at).ok()
}

/// What [`scan_modifiers`] answers at each modifier after the first of a run,
/// by its position. A parse that gives up on the first goes on at the next.
#[derive(Default)]
pub(super) struct ModifierMemo(RefCell<FxHashMap<usize, Result<usize, usize>>>);

/// Like [`modifiers_end`], with the offset of an annotation that has no name or
/// never ends as the error.
fn scan_modifiers(p: &Parser, at: usize) -> Result<usize, usize> {
    let cursor = p.current_pos();
    if let Some(found) = p.scans.modifiers.0.borrow().get(&(cursor + at)) {
        return found.map(|end| end - cursor).map_err(|end| end - cursor);
    }
    let mut later = Vec::new();
    let mut end = at;
    let found = loop {
        if end > at {
            later.push(cursor + end);
        }
        let kind = p.nth(end);
        if p.nth_is_lost(end) {
            end += if p.nth(end + 1) == SyntaxKind::EOF {
                1
            } else {
                2
            };
        } else if kind == SyntaxKind::AT && p.nth(end + 1) != SyntaxKind::INTERFACE_KW {
            match annotation_end(p, end) {
                Some(after) => end = after,
                None => break Err(end),
            }
        } else if is_modifier_keyword(kind) {
            end += 1;
        } else if let Some(length) = contextual_modifier_at(p, end, Scope::Member) {
            end += length;
        } else {
            break Ok(end);
        }
    };
    // The last look is at the token after the run.
    later.pop();
    if !later.is_empty() {
        let absolute = found.map(|end| cursor + end).map_err(|end| cursor + end);
        let mut memo = p.scans.modifiers.0.borrow_mut();
        memo.extend(later.into_iter().map(|position| (position, absolute)));
    }
    found
}

/// Where a declaration with a contextual keyword may stand.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// At the top of a compilation unit, a compact one included.
    Unit,
    /// In the body of a type.
    Member,
    /// Before a statement, where an access modifier declares nothing.
    Local,
}

/// How many tokens the contextual modifier at `at` has: 1 for `sealed`, 3 for
/// `non-sealed`, `None` when the word there is a name.
///
/// Both words are modifiers only before what continues a declaration (JLS
/// 3.9), which `JavacParser.allowedAfterSealedOrNonSealed` decides: an
/// annotation, another modifier that may stand there, or `class`, `interface`
/// or `enum`. So `sealed = 1`, `sealed int x` and `sealed record R()` start
/// with a name. `non - sealed` reads as the modifier too, which the syntax
/// analysis reports.
pub(crate) fn contextual_modifier_at(p: &Parser, at: usize, scope: Scope) -> Option<usize> {
    let length = contextual_word_at(p, at)?;
    let next = at + length;
    let modifies = match p.nth(next) {
        SyntaxKind::AT => p.nth(next + 1) != SyntaxKind::INTERFACE_KW || length > 1,
        SyntaxKind::CLASS_KW
        | SyntaxKind::INTERFACE_KW
        | SyntaxKind::ENUM_KW
        | SyntaxKind::ABSTRACT_KW
        | SyntaxKind::FINAL_KW
        | SyntaxKind::STRICTFP_KW => true,
        SyntaxKind::PUBLIC_KW
        | SyntaxKind::PROTECTED_KW
        | SyntaxKind::PRIVATE_KW
        | SyntaxKind::STATIC_KW => scope != Scope::Local,
        SyntaxKind::IDENT => scope != Scope::Local && contextual_word_at(p, next).is_some(),
        _ => false,
    };
    modifies.then_some(length)
}

/// How many tokens spell `sealed` or `non-sealed` at `at`.
fn contextual_word_at(p: &Parser, at: usize) -> Option<usize> {
    if p.nth_is_ident(at, "sealed") {
        return Some(1);
    }
    (p.nth_is_ident(at, "non")
        && p.nth(at + 1) == SyntaxKind::MINUS
        && p.nth_is_ident(at + 2, "sealed"))
    .then_some(3)
}

/// Whether a record declaration's `record` stands at `at`: the word is a name
/// unless another name follows it (JLS 3.9), as javac's `isRecordStart` reads
/// it.
///
/// Below Java 16 `record` may also name a type, whose fields and local
/// variables, `record r;` and `record r = null;`, start the same way. No record
/// header has a `;`, `=`, `,` or `[` after its name, so they are variables at
/// every release, and a check reports the missing header where `record` is
/// restricted. No unit declares a variable outside a type at a release that
/// lets `record` name one.
pub(crate) fn record_decl_at(p: &Parser, at: usize, scope: Scope) -> bool {
    p.nth_is_ident(at, "record")
        && p.nth(at + 1) == SyntaxKind::IDENT
        && (scope == Scope::Unit
            || !matches!(
                p.nth(at + 2),
                SyntaxKind::SEMICOLON | SyntaxKind::EQ | SyntaxKind::COMMA | SyntaxKind::L_BRACKET
            ))
}

/// Whether a type declaration's keyword stands at `at`.
pub(crate) fn type_decl_keyword_at(p: &Parser, at: usize, scope: Scope) -> bool {
    matches!(
        p.nth(at),
        SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW
    ) || (p.nth(at) == SyntaxKind::AT && p.nth(at + 1) == SyntaxKind::INTERFACE_KW)
        || record_decl_at(p, at, scope)
}

/// Whether the modifiers at the cursor are the last tokens of the construct
/// around them: only a `}` or the end of the file follows, so they declare
/// nothing.
pub(crate) fn only_modifiers_before_close(p: &Parser) -> bool {
    modifiers_end(p, 0)
        .is_some_and(|end| end > 0 && matches!(p.nth(end), SyntaxKind::R_BRACE | SyntaxKind::EOF))
}

/// Whether a local type declaration starts at the cursor: one that a modifier
/// opens, as in `final class X {}`, or a bare `class`, `interface`, `enum`,
/// `record` or `@interface`.
///
/// `static` can't precede a local type, and `sealed` and `non-sealed` can't
/// either, but a type written with one parses as one, so the syntax analysis
/// reports the modifier (J14029).
pub(crate) fn looks_like_local_type_decl(p: &Parser) -> bool {
    let modifier = matches!(
        p.nth(0),
        SyntaxKind::FINAL_KW
            | SyntaxKind::ABSTRACT_KW
            | SyntaxKind::STATIC_KW
            | SyntaxKind::STRICTFP_KW
            | SyntaxKind::AT
    ) || contextual_modifier_at(p, 0, Scope::Local).is_some();
    if !modifier {
        return type_decl_keyword_at(p, 0, Scope::Local);
    }
    modifiers_end(p, 0).is_some_and(|end| type_decl_keyword_at(p, end, Scope::Local))
}

/// Whether a local variable declaration starts at the cursor: a modifier, or a
/// type with a name after it. Array dimensions make a type even with the name
/// missing, unless a class literal or a method reference takes them.
pub(crate) fn looks_like_local_var(p: &Parser) -> bool {
    match p.nth(0) {
        SyntaxKind::FINAL_KW | SyntaxKind::AT => return true,
        kind if is_primitive(kind) => {
            return !names_type_operand(p, dimensions_end(p, 1));
        }
        SyntaxKind::VOID_KW => return p.nth(1) == SyntaxKind::IDENT,
        SyntaxKind::IDENT => {}
        _ => return false,
    }
    if p.nth_is_ident(0, "var") && matches!(p.nth(1), SyntaxKind::IDENT | SyntaxKind::LT) {
        return true;
    }
    let Some(name) = element_type_end(p, 0, TypeArgs::Tolerant) else {
        // `Map<String y;`: no expression has two names side by side.
        return unclosed_type_args_at(p, 1);
    };
    let end = dimensions_end(p, name);
    if end > name {
        return !names_type_operand(p, end);
    }
    is_name_like(p.nth(end)) || p.nth(end) == SyntaxKind::AT
}

/// Whether what follows a type at `at` makes it an operand, as in
/// `int.class` and `int[]::new`.
fn names_type_operand(p: &Parser, at: usize) -> bool {
    matches!(p.nth(at), SyntaxKind::DOT | SyntaxKind::COLON_COLON)
}

/// Whether the header after `for (` is an enhanced one: `Type name : expr`,
/// with modifiers before the type and dimensions after the name or not (JLS
/// 14.14.2).
///
/// A header with its name missing, `for (T : list)`, or its `:`, `for (T t
/// list)`, is one too, so the fault is reported there and not as a missing
/// `;`.
pub(crate) fn looks_like_foreach(p: &Parser) -> bool {
    let mut start = 0;
    loop {
        if p.nth(start) == SyntaxKind::FINAL_KW {
            start += 1;
        } else {
            match annotations_end(p, start) {
                Some(end) if end > start => start = end,
                Some(_) => break,
                None => return false,
            }
        }
    }
    let Some(name) = type_end(p, start, TypeArgs::Tolerant) else {
        return false;
    };
    if p.nth(name) == SyntaxKind::COLON {
        return true;
    }
    is_name_like(p.nth(name)) && p.nth(dimensions_end(p, name + 1)) == SyntaxKind::COLON
}

/// Whether a module declaration starts at token `idx` of a descriptor: any
/// modifiers, then the `open` or `module` word.
pub(crate) fn module_decl_at(p: &Parser, idx: usize) -> bool {
    modifiers_end(p, idx)
        .is_some_and(|at| p.nth_is_ident(at, "open") || p.nth_is_ident(at, "module"))
}

/// The offset after the semicolons at the cursor, 0 when there are none.
pub(crate) fn semicolons_end(p: &Parser) -> usize {
    let mut end = 0;
    while p.nth(end) == SyntaxKind::SEMICOLON {
        end += 1;
    }
    end
}

/// Whether a module declaration starts at the current token of an ordinary
/// compilation unit: modifiers, then `open module Name` or `module Name`.
pub(crate) fn at_misplaced_module_decl(p: &Parser) -> bool {
    modifiers_end(p, 0).is_some_and(|idx| module_keyword_at(p, idx))
}

/// Whether `open module Name` or `module Name` starts at token `idx`.
pub(crate) fn module_keyword_at(p: &Parser, idx: usize) -> bool {
    let module = if p.nth_is_ident(idx, "open") {
        idx + 1
    } else {
        idx
    };
    p.nth_is_ident(module, "module") && p.nth(module + 1) == SyntaxKind::IDENT
}

/// What stands at one offset of a compilation unit, outside any type.
enum TopLevel {
    /// A method or a field, which only a compact unit declares (JLS 7.3).
    Member,
    /// Anything else, and the offset the next look starts at.
    Other { next: usize },
}

/// Whether the rest of the unit holds a method or a field outside any type,
/// which makes it a compact compilation unit (JLS 7.3).
///
/// A look that fails goes on where it stopped and not at the next token, so
/// however malformed the unit is, its tokens are read a fixed number of times.
pub(crate) fn unit_has_implicit_class_member(p: &Parser) -> bool {
    let mut at = 0;
    while p.nth(at) != SyntaxKind::EOF {
        match top_level_at(p, at) {
            TopLevel::Member => return true,
            TopLevel::Other { next } => at = next,
        }
    }
    false
}

/// Whether the declaration the parser actually reached is an implicit class member.
pub(crate) fn implicit_class_member_at(p: &Parser) -> bool {
    matches!(top_level_at(p, 0), TopLevel::Member)
}

/// Whether a primitive or array type in expression position has no name after it.
pub(crate) fn looks_like_type_without_name(p: &Parser) -> bool {
    let primitive = is_primitive(p.current());
    if !primitive && !p.at(SyntaxKind::IDENT) {
        return false;
    }
    let mut end = 1;
    while !primitive && p.nth(end) == SyntaxKind::DOT && p.nth(end + 1) == SyntaxKind::IDENT {
        end += 2;
    }
    let dimensions = dimensions_end(p, end);
    let is_type = primitive || dimensions > end;
    let next = p.nth(dimensions);
    let goes_on = matches!(
        next,
        SyntaxKind::IDENT
            | SyntaxKind::AT
            | SyntaxKind::DOT
            | SyntaxKind::COLON_COLON
            | SyntaxKind::L_BRACKET
    ) || crate::parser::java::declarations::keyword_as_name(next).is_some();
    is_type && !goes_on
}

fn top_level_at(p: &Parser, at: usize) -> TopLevel {
    let stopped = match scan_modifiers(p, at) {
        Ok(start) if type_decl_keyword_at(p, start, Scope::Unit) || module_keyword_at(p, start) => {
            return TopLevel::Other {
                next: type_decl_end(p, start),
            };
        }
        Ok(start) => match scan_implicit_class_member(p, start) {
            Ok(()) => return TopLevel::Member,
            Err(stopped) => stopped,
        },
        Err(annotation) => annotation,
    };
    TopLevel::Other {
        next: if stopped > at {
            stopped
        } else {
            malformed_top_level_end(p, at)
        },
    }
}

/// The offset after the type or module declaration whose keyword is at `at`, or
/// of the keyword of the next one when this one has no body.
pub(crate) fn type_decl_end(p: &Parser, at: usize) -> usize {
    // `@interface` is two tokens.
    let mut end = at + if p.nth(at) == SyntaxKind::AT { 2 } else { 1 };
    loop {
        match p.nth(end) {
            SyntaxKind::EOF
            | SyntaxKind::CLASS_KW
            | SyntaxKind::INTERFACE_KW
            | SyntaxKind::ENUM_KW => return end,
            SyntaxKind::L_PAREN => end = p.closing_paren(end).unwrap_or(end) + 1,
            SyntaxKind::L_BRACE => return braces_end(p, end),
            SyntaxKind::SEMICOLON => return end + 1,
            _ => end += 1,
        }
    }
}

/// The offset after a token that starts no top-level declaration, and after the
/// brackets it opens. A `catch`, `finally` or `else` goes with its block.
fn malformed_top_level_end(p: &Parser, at: usize) -> usize {
    match p.nth(at) {
        SyntaxKind::CATCH_KW | SyntaxKind::FINALLY_KW | SyntaxKind::ELSE_KW => {
            let mut end = at + 1;
            if p.nth(end) == SyntaxKind::L_PAREN {
                end = p.closing_paren(end).unwrap_or(end) + 1;
            }
            if p.nth(end) == SyntaxKind::L_BRACE {
                end = braces_end(p, end);
            }
            end
        }
        SyntaxKind::L_BRACE => braces_end(p, at),
        SyntaxKind::L_PAREN => p.closing_paren(at).unwrap_or(at) + 1,
        _ => at + 1,
    }
}

/// The offset after the block whose `{` is at `at`: the end of the file when
/// nothing closes it.
fn braces_end(p: &Parser, at: usize) -> usize {
    p.closing_brace(at)
        .map_or_else(|| p.tokens_left(), |close| close + 1)
}

/// Whether a method or field starts at `at`, after its modifiers: optional type
/// parameters, a type, a name, and what follows a name in either. The error is
/// the offset of the first token that doesn't fit.
fn scan_implicit_class_member(p: &Parser, at: usize) -> Result<(), usize> {
    let mut start = at;
    // A generic method opens with its type parameters, `<T> T first(...)`.
    if p.nth(start) == SyntaxKind::LT {
        start = type_args_end(p, start, TypeArgs::Tolerant).ok_or(start)?;
    }
    // A word that opens a declaration names no type here.
    if record_decl_at(p, start, Scope::Unit)
        || p.nth_is_ident(start, "module")
        || p.nth_is_ident(start, "open")
    {
        return Err(start);
    }
    let name = dimensions_end(p, scan_element_type(p, start, TypeArgs::Tolerant)?);
    let declares = p.nth(name) == SyntaxKind::IDENT
        && matches!(
            p.nth(name + 1),
            SyntaxKind::L_PAREN
                | SyntaxKind::EQ
                | SyntaxKind::SEMICOLON
                | SyntaxKind::COMMA
                | SyntaxKind::L_BRACKET
        );
    declares.then_some(()).ok_or(name)
}
