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
pub(super) type Problem = (DiagnosticKind, isize);

/// One parsed parameter in a reference's parameter list, with character
/// indices relative to the reference's start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ParsedParam {
    pub(super) type_text: String,
    pub(super) type_start: usize,
    pub(super) type_end: usize,
    pub(super) name: Option<String>,
    pub(super) name_span: Option<(usize, usize)>,
    pub(super) start: usize,
    pub(super) end: usize,
}

/// The parts split out of a valid documentation reference, with character
/// indices relative to the reference's start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ParsedReference {
    pub(super) module: Option<(usize, usize)>,
    pub(super) type_span: Option<(usize, usize)>,
    pub(super) member: Option<(usize, usize)>,
    pub(super) fragment: Option<(usize, usize)>,
    pub(super) params: Option<Vec<ParsedParam>>,
}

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

fn trimmed_span(sig: &[char], mut start: usize, mut end: usize) -> (usize, usize) {
    while start < end && sig[start].is_whitespace() {
        start += 1;
    }
    while end > start && sig[end - 1].is_whitespace() {
        end -= 1;
    }
    (start, end)
}

/// Checks and parses the reference `sig` as javac's reference parser does,
/// splitting it at its first `/`, the `#` after that, and the `(` after both.
pub(super) fn parse_reference(sig: &[char], mode: Mode) -> Result<ParsedReference, Problem> {
    let n = sig.len();
    let slash = find(sig, '/', 0);
    let after_slash = slash.map_or(0, |s| s + 1);
    let hash = find(sig, '#', after_slash as isize);
    let lparen = find(sig, '(', index(slash).max(index(hash)) + 1);

    let mut module = None;
    let mut type_span = None;
    let mut member = None;
    let mut fragment = None;
    let mut params = None;

    match slash {
        Some(0) => return Err((DiagnosticKind::DocRefSyntaxError, 0)),
        Some(s) => {
            check_module(sig, 0, s)?;
            module = Some(trimmed_span(sig, 0, s));
        }
        None => {}
    }
    if slash.is_some() && n == after_slash {
        return Ok(ParsedReference {
            module,
            type_span,
            member,
            fragment,
            params,
        });
    }
    match hash {
        None => {
            if lparen.is_none() && mode != Mode::Member {
                check_type(sig, after_slash, n)?;
                type_span = Some(trimmed_span(sig, after_slash, n));
            } else {
                if mode == Mode::TypeOnly {
                    return Err((DiagnosticKind::DocRefUnexpectedInput, -1));
                }
                let member_end = lparen.unwrap_or(n);
                check_member(sig, after_slash, member_end)?;
                member = Some(trimmed_span(sig, after_slash, member_end));
            }
        }
        Some(h) => {
            if mode == Mode::TypeOnly {
                return Err((DiagnosticKind::DocRefUnexpectedInput, h as isize));
            }
            if h != after_slash {
                check_type(sig, after_slash, h)?;
                type_span = Some(trimmed_span(sig, after_slash, h));
            }
            if sig.get(h + 1) == Some(&'#') {
                // `##fragment` names a part of a page, which only `@see` and
                // `{@link}` may.
                if mode != Mode::TypeOrMember {
                    return Err((DiagnosticKind::DocRefUnexpectedInput, h as isize + 1));
                }
                fragment = Some(trimmed_span(sig, h + 2, lparen.unwrap_or(n)));
            } else {
                let member_end = lparen.unwrap_or(n);
                check_member(sig, h + 1, member_end)?;
                member = Some(trimmed_span(sig, h + 1, member_end));
            }
        }
    }
    if let Some(lp) = lparen {
        let rparen = find(sig, ')', lp as isize);
        if rparen != Some(n - 1) {
            return Err((DiagnosticKind::DocRefBadParens, index(rparen)));
        }
        params = Some(parse_params(sig, lp + 1, n - 1)?);
    }
    Ok(ParsedReference {
        module,
        type_span,
        member,
        fragment,
        params,
    })
}

/// The significant tokens of `text`, each with the character index it
/// starts at.
fn tokens(text: &str) -> Vec<(SyntaxKind, usize)> {
    let mut byte_offset = 0usize;
    let mut char_offset = 0usize;
    let mut out = Vec::new();
    for token in token_stream(text).tokens {
        if !token.kind.is_trivia() {
            out.push((token.kind, char_offset));
        }
        let end = byte_offset + token.len as usize;
        char_offset += text[byte_offset..end].chars().count();
        byte_offset = end;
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
    // Every offset is into the same text. Index character starts once
    // instead of repeatedly counting the prefix for each remaining token.
    let char_starts: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
    let char_at = |byte: usize| char_starts.partition_point(|start| *start < byte);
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

/// Splits `chars` by top-level `,` outside `<>`, `()`, and `[]`.
fn split_param_pieces(chars: &[char]) -> Vec<(usize, usize)> {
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
    pieces
}

/// A parameter list: types separated by commas, each with an optional name.
/// javac reads `...` as `[]`, and reports text it can't read at its place
/// in the list, not in the reference.
fn parse_params(sig: &[char], start: usize, end: usize) -> Result<Vec<ParsedParam>, Problem> {
    let list = text(sig, start, end).replace("...", "[]");
    if list.trim().is_empty() {
        return Ok(Vec::new());
    }
    let chars: Vec<char> = list.chars().collect();
    let pieces = split_param_pieces(&chars);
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
    let raw_pieces = split_param_pieces(&sig[start..end]);
    let mut out = Vec::with_capacity(raw_pieces.len());
    for ((raw_a, raw_b), ((_, read), &(rep_a, rep_b))) in
        raw_pieces.into_iter().zip(reads.iter().zip(&pieces))
    {
        let (p_start, p_end) = trimmed_span(sig, start + raw_a, start + raw_b);
        let name = if let Some(&(SyntaxKind::IDENT, name_at)) = read.rest.first() {
            let rep_slice: String = chars[rep_a..rep_b].iter().collect();
            let name_str: String = rep_slice
                .chars()
                .skip(name_at)
                .collect::<String>()
                .trim()
                .to_string();
            Some(name_str)
        } else {
            None
        };
        let (type_start, type_end, name_span) = match &name {
            Some(n) => {
                let name_len = n.chars().count();
                let name_start = p_end.saturating_sub(name_len).max(p_start);
                let (ts, te) = trimmed_span(sig, p_start, name_start);
                (ts, te, Some((name_start, p_end)))
            }
            None => (p_start, p_end, None),
        };
        let type_text = text(sig, type_start, type_end);
        out.push(ParsedParam {
            type_text,
            type_start,
            type_end,
            name,
            name_span,
            start: p_start,
            end: p_end,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_in_long_unicode_reference_keep_character_offsets() {
        let written = "é.".repeat(4096) + "名";
        let tokens = tokens(&written);
        assert_eq!(tokens.len(), 8193);
        for (index, (_, at)) in tokens.iter().enumerate() {
            assert_eq!(*at, index);
        }
        assert!(check_module(&written.chars().collect::<Vec<_>>(), 0, 8193).is_ok());
    }
}
