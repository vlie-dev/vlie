// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The syntax of a reference in a documentation comment, such as
//! `java.util.List#add(int, Object)`: a module, a type, a member and the
//! member's parameter types, each read by Vlie's own Java grammar, as javac
//! reads each part with its Java parser.

use vlie_common::{DiagnosticKind, SyntaxKind};

use crate::lexer::java::token_stream;
use crate::parser::{SyntaxNode, parse_java_type};

/// What a tag lets its reference name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// A type only, as `@throws` takes.
    TypeOnly,
    /// A type, a member or both, as `@see` and `{@link}` take.
    TypeOrMember,
    /// A member, as `{@value}` takes.
    Member,
}

/// A problem in a reference, at a character index relative to the
/// reference's start, which javac can put one before it.
type Problem = (DiagnosticKind, isize);

fn find(sig: &[char], c: char, from: isize) -> Option<usize> {
    let from = from.max(0) as usize;
    sig.get(from..)?
        .iter()
        .position(|x| *x == c)
        .map(|i| i + from)
}

fn index(found: Option<usize>) -> isize {
    found.map_or(-1, |i| i as isize)
}

/// Checks the reference `sig` as javac's reference parser does, splitting
/// it at its first `/`, the `#` after that and the `(` after both.
pub(super) fn check_reference(sig: &[char], mode: Mode) -> Result<(), Problem> {
    let n = sig.len();
    let slash = find(sig, '/', 0);
    let after_slash = slash.map_or(0, |s| s + 1);
    let hash = find(sig, '#', after_slash as isize);
    let lparen = find(sig, '(', index(slash).max(index(hash)) + 1);

    match slash {
        Some(0) => return Err((DiagnosticKind::DocRefSyntaxError, 0)),
        Some(s) => check_module(sig, 0, s)?,
        None => {}
    }
    if slash.is_some() && n == after_slash {
        return Ok(());
    }
    match hash {
        None => {
            if lparen.is_none() && mode != Mode::Member {
                check_type(sig, after_slash, n)?;
            } else {
                if mode == Mode::TypeOnly {
                    return Err((DiagnosticKind::DocRefUnexpectedInput, -1));
                }
                check_member(sig, after_slash, lparen.unwrap_or(n))?;
            }
        }
        Some(h) => {
            if mode == Mode::TypeOnly {
                return Err((DiagnosticKind::DocRefUnexpectedInput, h as isize));
            }
            if h != after_slash {
                check_type(sig, after_slash, h)?;
            }
            if sig.get(h + 1) == Some(&'#') {
                // `##fragment` names a part of a page, which only `@see` and
                // `{@link}` may.
                if mode != Mode::TypeOrMember {
                    return Err((DiagnosticKind::DocRefUnexpectedInput, h as isize + 1));
                }
            } else {
                check_member(sig, h + 1, lparen.unwrap_or(n))?;
            }
        }
    }
    if let Some(lp) = lparen {
        let rparen = find(sig, ')', lp as isize);
        if rparen != Some(n - 1) {
            return Err((DiagnosticKind::DocRefBadParens, index(rparen)));
        }
        check_params(sig, lp + 1, n - 1)?;
    }
    Ok(())
}

/// The significant tokens of `text`, each with the character index it
/// starts at.
fn tokens(text: &str) -> Vec<(SyntaxKind, usize)> {
    let mut at = 0usize;
    let mut out = Vec::new();
    for token in token_stream(text).tokens {
        let start = at;
        at += token.len as usize;
        if !token.kind.is_trivia() {
            out.push((token.kind, text[..start].chars().count()));
        }
    }
    out
}

fn text(sig: &[char], start: usize, end: usize) -> String {
    sig[start..end].iter().collect()
}

/// A qualified module name.
fn check_module(sig: &[char], start: usize, end: usize) -> Result<(), Problem> {
    let tokens = tokens(&text(sig, start, end));
    let mut i = 0;
    loop {
        match tokens.get(i) {
            Some((SyntaxKind::IDENT, _)) => i += 1,
            Some((_, at)) => {
                return Err((DiagnosticKind::DocRefUnexpectedInput, (start + at) as isize));
            }
            None => return Err((DiagnosticKind::DocRefSyntaxError, end as isize)),
        }
        match tokens.get(i) {
            Some((SyntaxKind::DOT, _)) => i += 1,
            Some((_, at)) => {
                return Err((DiagnosticKind::DocRefUnexpectedInput, (start + at) as isize));
            }
            None => return Ok(()),
        }
    }
}

/// A member name: one identifier.
fn check_member(sig: &[char], start: usize, end: usize) -> Result<(), Problem> {
    let tokens = tokens(&text(sig, start, end));
    let unexpected =
        |at: usize| Err((DiagnosticKind::DocRefUnexpectedInput, (start + at) as isize));
    match tokens.first() {
        None => Err((DiagnosticKind::DocRefSyntaxError, start as isize)),
        Some((SyntaxKind::IDENT, _)) => match tokens.get(1) {
            Some((_, at)) => unexpected(*at),
            None => Ok(()),
        },
        // javac reads these keywords as a name it reports, and goes on.
        Some((SyntaxKind::THIS_KW | SyntaxKind::ASSERT_KW | SyntaxKind::ENUM_KW, at)) => {
            match tokens.get(1) {
                Some((_, next)) => unexpected(*next),
                None => Err((DiagnosticKind::DocRefSyntaxError, (start + at) as isize)),
            }
        }
        Some((_, at)) => unexpected(*at),
    }
}

/// One type, as the parser of types reads it from `text`: where its first
/// token past the type stands, the type's annotations and its first syntax
/// error, each a character index into `text`.
struct ReadType {
    rest: Vec<(SyntaxKind, usize)>,
    annotation: Option<usize>,
    error: Option<usize>,
}

fn read_type(text: &str) -> ReadType {
    let parse = parse_java_type(text);
    let root = SyntaxNode::new_root(parse.green().clone());
    let char_at = |byte: usize| text[..byte.min(text.len())].chars().count();
    let ty = root.children().next();
    let type_end = ty.as_ref().map_or(0, |t| usize::from(t.text_range().end()));
    let mut rest: Vec<(SyntaxKind, usize)> = root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia() && usize::from(t.text_range().start()) >= type_end)
        .filter(|t| {
            ty.as_ref()
                .is_none_or(|ty| !t.parent_ancestors().any(|a| &a == ty))
        })
        .map(|t| (t.kind(), char_at(usize::from(t.text_range().start()))))
        .collect();
    // javac reads a `[` after a type as the start of its dimensions, and
    // reports the missing `]` after it.
    let mut unclosed_dimension = None;
    if let Some(&(SyntaxKind::L_BRACKET, at)) = rest.first() {
        unclosed_dimension = Some(at + 1);
        rest.remove(0);
    }
    let annotation = ty.as_ref().and_then(|ty| {
        ty.descendants()
            .find(|n| n.kind() == SyntaxKind::ANNOTATION)
            .map(|a| {
                let start = a
                    .descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| !t.kind().is_trivia())
                    .map_or(a.text_range().start(), |t| t.text_range().start());
                char_at(usize::from(start))
            })
    });
    let error = parse
        .errors()
        .first()
        .map(|e| char_at(usize::from(e.range.start())))
        .or(unclosed_dimension);
    ReadType {
        rest,
        annotation,
        error,
    }
}

/// A type: anything past it is unexpected, then a syntax error in it is an
/// error.
fn check_type(sig: &[char], start: usize, end: usize) -> Result<(), Problem> {
    let written = text(sig, start, end);
    if written.trim().is_empty() {
        return Err((DiagnosticKind::DocRefSyntaxError, start as isize));
    }
    let read = read_type(&written);
    if let Some((_, at)) = read.rest.first() {
        return Err((DiagnosticKind::DocRefUnexpectedInput, (start + at) as isize));
    }
    if let Some(at) = read.error {
        return Err((DiagnosticKind::DocRefSyntaxError, (start + at) as isize));
    }
    Ok(())
}

/// A parameter list: types separated by commas, each with an optional name.
/// javac reads `...` as `[]`, and reports text it can't read at its place
/// in the list, not in the reference.
fn check_params(sig: &[char], start: usize, end: usize) -> Result<(), Problem> {
    let list = text(sig, start, end).replace("...", "[]");
    if list.trim().is_empty() {
        return Ok(());
    }
    let chars: Vec<char> = list.chars().collect();
    let mut pieces = Vec::new();
    let mut depth = 0i32;
    let mut from = 0;
    for (i, c) in chars.iter().enumerate() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                pieces.push((from, i));
                from = i + 1;
            }
            _ => {}
        }
    }
    pieces.push((from, chars.len()));
    let reads: Vec<(usize, ReadType)> = pieces
        .iter()
        .map(|&(a, b)| (a, read_type(&chars[a..b].iter().collect::<String>())))
        .collect();
    for (at, read) in &reads {
        let mut rest = read.rest.iter();
        let first = rest.next();
        let leftover = match first {
            Some((SyntaxKind::IDENT, _)) => rest.next(),
            other => other,
        };
        if let Some((_, pos)) = leftover {
            return Err((DiagnosticKind::DocRefUnexpectedInput, (at + pos) as isize));
        }
    }
    for (at, read) in &reads {
        if let Some(pos) = read.annotation {
            return Err((
                DiagnosticKind::DocRefAnnotationsNotAllowed,
                (start + at + pos) as isize,
            ));
        }
    }
    for (at, read) in &reads {
        if let Some(pos) = read.error {
            return Err((
                DiagnosticKind::DocRefSyntaxError,
                (start + at + pos) as isize,
            ));
        }
    }
    Ok(())
}
