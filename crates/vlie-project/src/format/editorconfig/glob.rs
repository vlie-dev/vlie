// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! EditorConfig section names as globs.
//!
//! A name is read into tokens once, which is where escapes, brackets and
//! braces get their meaning, and the tokens are matched by tracking every
//! position of the path they can reach. Matching has no recursion and no
//! backtracking, and integers in a `{n1..n2}` range have no size limit.

use std::cmp::Ordering;

/// One unit of a glob.
#[derive(Clone, Debug)]
enum Token {
    Literal(char),
    /// `/`, escaped or not.
    Separator,
    /// `/**/`: one `/`, or anything that starts and ends with one.
    DirectoryGap,
    /// `*`: any characters but `/`.
    Star,
    /// `**`: any characters.
    DoubleStar,
    /// `?`: one character but `/`.
    AnyChar,
    /// `[seq]` or `[!seq]`: one character but `/`.
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
    /// The `{` of a group of alternatives.
    Open,
    /// The `,` between two alternatives.
    Comma,
    /// The `}` of a group of alternatives.
    Close,
    /// `{n1..n2}`: a decimal integer from the first to the second.
    Range(Integer, Integer),
}

/// A decimal integer of any size.
#[derive(Clone, Debug)]
struct Integer {
    negative: bool,
    /// Without leading zeros; zero is `0` and not negative.
    digits: Vec<char>,
}

impl Integer {
    fn parse(text: &str) -> Option<Self> {
        let (negative, digits) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let significant = digits.trim_start_matches('0');
        Some(if significant.is_empty() {
            Self {
                negative: false,
                digits: vec!['0'],
            }
        } else {
            Self {
                negative,
                digits: significant.chars().collect(),
            }
        })
    }

    /// How this integer compares to the one written by `negative` and
    /// `digits`.
    fn compare(&self, negative: bool, digits: &[char]) -> Ordering {
        if self.negative != negative {
            return if self.negative {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        let magnitude = self
            .digits
            .len()
            .cmp(&digits.len())
            .then_with(|| self.digits.as_slice().cmp(digits));
        if negative {
            magnitude.reverse()
        } else {
            magnitude
        }
    }
}

/// The glob of one section name, matched against paths relative to the
/// directory of its `.editorconfig`.
pub(super) struct Glob(Vec<Token>);

impl Glob {
    /// Reads the section `name`.
    ///
    /// A name with a `/` outside brackets is anchored at the directory of the
    /// `.editorconfig`; one without matches in every directory below it, as
    /// if it started with `**/`.
    pub(super) fn new(name: &str) -> Self {
        let mut tokens = tokenize(&name.chars().collect::<Vec<_>>());
        if !tokens.iter().any(|t| matches!(t, Token::Separator)) {
            tokens.splice(
                0..0,
                [Token::Separator, Token::DoubleStar, Token::Separator],
            );
        } else if !matches!(tokens.first(), Some(Token::Separator)) {
            tokens.insert(0, Token::Separator);
        }
        Self(join_directory_gaps(group_braces(tokens)))
    }

    /// Whether the glob covers `relative`, a `/`-separated path below the
    /// directory of the `.editorconfig`.
    pub(super) fn matches(&self, relative: &str) -> bool {
        let text: Vec<char> = std::iter::once('/').chain(relative.chars()).collect();
        // `at[i]` is set when the tokens read so far can end before `text[i]`.
        let mut at = vec![false; text.len() + 1];
        at[0] = true;
        // For each open group, where it started and where its finished
        // alternatives ended.
        let mut groups: Vec<(Vec<bool>, Vec<bool>)> = Vec::new();
        for token in &self.0 {
            match token {
                Token::Open => groups.push((at.clone(), vec![false; at.len()])),
                Token::Comma => {
                    if let Some((start, ends)) = groups.last_mut() {
                        unite(ends, &at);
                        at.clone_from(start);
                    }
                }
                Token::Close => {
                    if let Some((_, ends)) = groups.pop() {
                        unite(&mut at, &ends);
                    }
                }
                token => at = advance(token, &at, &text),
            }
        }
        at.last() == Some(&true)
    }
}

fn unite(into: &mut [bool], from: &[bool]) {
    for (into, &from) in into.iter_mut().zip(from) {
        *into |= from;
    }
}

/// The positions `token` reaches from the positions `at`.
fn advance(token: &Token, at: &[bool], text: &[char]) -> Vec<bool> {
    let mut next = vec![false; at.len()];
    let mut one = |covers: &dyn Fn(char) -> bool| {
        for (i, &c) in text.iter().enumerate() {
            next[i + 1] = at[i] && covers(c);
        }
    };
    match token {
        Token::Literal(literal) => one(&|c| c == *literal),
        Token::Separator => one(&|c| c == '/'),
        Token::AnyChar => one(&|c| c != '/'),
        Token::Class { negated, ranges } => {
            one(&|c| c != '/' && ranges.iter().any(|&(lo, hi)| (lo..=hi).contains(&c)) != *negated);
        }
        Token::Star | Token::DoubleStar => {
            let crosses = matches!(token, Token::DoubleStar);
            let mut inside = false;
            for (i, &start) in at.iter().enumerate() {
                inside = start || (inside && (crosses || text[i - 1] != '/'));
                next[i] = inside;
            }
        }
        Token::DirectoryGap => {
            let mut inside = false;
            for (i, _) in text.iter().enumerate().filter(|&(_, &c)| c == '/') {
                inside |= at[i];
                next[i + 1] = inside;
            }
        }
        Token::Range(lo, hi) => {
            for (start, _) in at.iter().enumerate().filter(|&(_, &set)| set) {
                advance_range(lo, hi, text, start, &mut next);
            }
        }
        // Groups are the caller's.
        Token::Open | Token::Comma | Token::Close => next.copy_from_slice(at),
    }
    next
}

/// Marks each end of an integer from `lo` to `hi` that starts at `start` and
/// is written without leading zeros.
fn advance_range(lo: &Integer, hi: &Integer, text: &[char], start: usize, next: &mut [bool]) {
    let negative = text.get(start) == Some(&'-');
    let first = start + usize::from(negative);
    let longest = lo.digits.len().max(hi.digits.len());
    for end in first + 1..=text.len().min(first + longest) {
        if !text[end - 1].is_ascii_digit() {
            break;
        }
        let digits = &text[first..end];
        let zero = digits[0] == '0';
        if !(zero && negative)
            && lo.compare(negative, digits).is_le()
            && hi.compare(negative, digits).is_ge()
        {
            next[end] = true;
        }
        if zero {
            break;
        }
    }
}

/// Reads a glob into tokens. Integer ranges are read here, where an escape
/// still shows; every other brace and comma is a candidate for a group.
fn tokenize(glob: &[char]) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < glob.len() {
        let token = match glob[i] {
            '\\' => {
                i += 1;
                // A trailing backslash escapes nothing and stands for itself.
                match glob.get(i) {
                    Some('/') => Token::Separator,
                    escaped => Token::Literal(escaped.copied().unwrap_or('\\')),
                }
            }
            '/' => Token::Separator,
            '*' if glob.get(i + 1) == Some(&'*') => {
                i += 1;
                Token::DoubleStar
            }
            '*' => Token::Star,
            '?' => Token::AnyChar,
            '[' => match class_end(glob, i) {
                Some(end) => {
                    let class = class(&glob[i + 1..end]);
                    i = end;
                    class
                }
                None => Token::Literal('['),
            },
            '{' => match integer_range(&glob[i + 1..]) {
                Some((length, range)) => {
                    i += length;
                    range
                }
                None => Token::Open,
            },
            ',' => Token::Comma,
            '}' => Token::Close,
            c => Token::Literal(c),
        };
        tokens.push(token);
        i += 1;
    }
    tokens
}

/// The index of the `]` that closes a bracket expression opened at `open`.
/// `None` makes the `[` a literal: it is unclosed, empty, or holds a `/`,
/// which no single character of a file name can be.
fn class_end(glob: &[char], open: usize) -> Option<usize> {
    let start = open + 1 + usize::from(glob.get(open + 1) == Some(&'!'));
    let mut i = start;
    loop {
        match glob.get(i)? {
            '/' => return None,
            '\\' if glob.get(i + 1) == Some(&'/') => return None,
            '\\' => i += 1,
            ']' => return (i > start).then_some(i),
            _ => {}
        }
        i += 1;
    }
}

/// The inside of a bracket expression. Every character is literal, except a
/// leading `!` and a `-` between two characters.
fn class(inner: &[char]) -> Token {
    let (negated, inner) = match inner.split_first() {
        Some(('!', rest)) => (true, rest),
        _ => (false, inner),
    };
    // Each member with whether it can join a range as its `-`.
    let mut members = Vec::new();
    let mut chars = inner.iter().copied();
    while let Some(c) = chars.next() {
        members.push(match c {
            '\\' => (chars.next().unwrap_or(c), false),
            c => (c, c == '-'),
        });
    }
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < members.len() {
        let low = members[i].0;
        match (members.get(i + 1), members.get(i + 2)) {
            (Some(&(_, true)), Some(&(high, _))) => {
                ranges.push((low, high));
                i += 3;
            }
            _ => {
                ranges.push((low, low));
                i += 1;
            }
        }
    }
    Token::Class { negated, ranges }
}

/// Settles what each brace and comma is: part of a group of alternatives, or
/// a literal, as are unpaired braces, the braces around a single entry and the
/// commas outside a group.
fn group_braces(mut tokens: Vec<Token>) -> Vec<Token> {
    // Each open brace with the commas directly inside it.
    let mut open: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut grouped = vec![false; tokens.len()];
    for (i, token) in tokens.iter().enumerate() {
        match token {
            Token::Open => open.push((i, Vec::new())),
            Token::Comma => {
                if let Some((_, commas)) = open.last_mut() {
                    commas.push(i);
                }
            }
            Token::Close => {
                if let Some((start, commas)) = open.pop()
                    && !commas.is_empty()
                {
                    for at in commas.into_iter().chain([start, i]) {
                        grouped[at] = true;
                    }
                }
            }
            _ => {}
        }
    }
    for (token, grouped) in tokens.iter_mut().zip(grouped) {
        if grouped {
            continue;
        }
        match token {
            Token::Open => *token = Token::Literal('{'),
            Token::Comma => *token = Token::Literal(','),
            Token::Close => *token = Token::Literal('}'),
            _ => {}
        }
    }
    tokens
}

/// The range that `rest`, the text after a `{`, starts with as `n1..n2}` with
/// `n1 < n2`, and how many characters it takes.
fn integer_range(rest: &[char]) -> Option<(usize, Token)> {
    let end = rest.iter().position(|&c| c == '}')?;
    let text: String = rest[..end].iter().collect();
    let (lo, hi) = text.split_once("..")?;
    let (lo, hi) = (Integer::parse(lo)?, Integer::parse(hi)?);
    lo.compare(hi.negative, &hi.digits)
        .is_lt()
        .then_some((end + 1, Token::Range(lo, hi)))
}

/// Replaces each `/**/`, and each run of them such as `/**/**/`, with one
/// gap, so every `**` in it can match no directory.
fn join_directory_gaps(tokens: Vec<Token>) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    for token in tokens {
        if matches!(token, Token::Separator)
            && matches!(
                out[..],
                [
                    ..,
                    Token::Separator | Token::DirectoryGap,
                    Token::DoubleStar
                ]
            )
        {
            out.truncate(out.len() - 2);
            out.push(Token::DirectoryGap);
        } else {
            out.push(token);
        }
    }
    out
}
