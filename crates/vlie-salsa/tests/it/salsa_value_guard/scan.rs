// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The scan behind the opt-out guard: Rust source with its comments and
//! literals masked, the opt-out attributes found in what is left, and the
//! `// SAFETY:` comment above each judged.

/// The identifiers that, directly inside `unsafe(...)`, opt a value out of
/// the `SalsaValue` check.
const OPT_OUTS: &[&str] = &["non_salsa_values", "prove_safe_to_retain_manually", "prove"];

/// Phrases that, before a backticked name other than a type's, point a
/// `// SAFETY:` explanation at another opt-out's comment instead of standing
/// on its own.
const CROSS_REFERENCES: &[&str] = &[
    "as on", "as for", "as in", "as with", "as at", "same as", "see", "like",
];

/// The primitive types, the type names that start in lowercase.
const PRIMITIVES: &[&str] = &[
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64",
    "i128", "isize", "f32", "f64",
];

/// One opt-out whose `// SAFETY:` comment fails the rule.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Finding {
    /// 1-based line of the attribute the opt-out sits in.
    pub(super) line: usize,
    /// The function, struct or field the attribute applies to.
    pub(super) item: String,
    /// The opt-out's identifier, one of [`OPT_OUTS`].
    pub(super) opt_out: &'static str,
    pub(super) problem: Problem,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Problem {
    /// No `// SAFETY:` comment in the block directly above the attribute.
    Missing,
    /// `// SAFETY:` with no explanation after it.
    Empty,
    /// An explanation that leans on another opt-out's comment.
    CrossReference,
    /// An explanation that names no type in backticks.
    NoBlocker,
}

impl Problem {
    pub(super) fn describe(&self) -> &'static str {
        match self {
            Problem::Missing => "has no `// SAFETY:` comment directly above its attribute",
            Problem::Empty => "has an empty `// SAFETY:` comment",
            Problem::CrossReference => {
                "has a `// SAFETY:` comment that refers to another opt-out's instead of \
                 standing alone"
            }
            Problem::NoBlocker => {
                "has a `// SAFETY:` comment that names no blocking type in backticks"
            }
        }
    }
}

/// `src` with every comment and every string, byte-string, raw-string and
/// character literal replaced by spaces, byte for byte, so offsets and line
/// breaks still match `src` and an opt-out spelled inside one is not code.
pub(super) fn mask(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = bytes.to_vec();
    let blank = |out: &mut Vec<u8>, from: usize, to: usize| {
        for b in &mut out[from..to] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };
    let mut i = 0;
    while i < bytes.len() {
        let rest = &bytes[i..];
        if rest.starts_with(b"//") {
            let end = rest
                .iter()
                .position(|&b| b == b'\n')
                .map_or(bytes.len(), |n| i + n);
            blank(&mut out, i, end);
            i = end;
        } else if rest.starts_with(b"/*") {
            let mut depth = 0usize;
            let mut j = i;
            while j < bytes.len() {
                if bytes[j..].starts_with(b"/*") {
                    depth += 1;
                    j += 2;
                } else if bytes[j..].starts_with(b"*/") {
                    depth -= 1;
                    j += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            blank(&mut out, i, j);
            i = j;
        } else if bytes[i] == b'"' {
            let end = quoted_end(bytes, i + 1, b'"');
            blank(&mut out, i, end);
            i = end;
        } else if bytes[i] == b'\'' {
            // A character literal is `'x'` or an escape; anything else, as
            // in `'db`, is a lifetime or label and stays code.
            let next = bytes.get(i + 1).copied();
            let is_char = next == Some(b'\\') || char_literal_len(&src[i + 1..]).is_some();
            if is_char {
                let end = if next == Some(b'\\') {
                    quoted_end(bytes, i + 1, b'\'')
                } else {
                    i + 1 + char_literal_len(&src[i + 1..]).unwrap_or(0) + 1
                };
                blank(&mut out, i, end);
                i = end;
            } else {
                i += 1;
            }
        } else if is_ident_start(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let word = &src[start..i];
            let raw_prefix = matches!(word, "r" | "br" | "cr");
            if raw_prefix && matches!(bytes.get(i), Some(b'"' | b'#')) {
                let hashes = bytes[i..].iter().take_while(|&&b| b == b'#').count();
                if bytes.get(i + hashes) == Some(&b'"') {
                    let mut closing = vec![b'"'];
                    closing.extend(std::iter::repeat_n(b'#', hashes));
                    let body = i + hashes + 1;
                    let end = bytes[body..]
                        .windows(closing.len())
                        .position(|w| w == closing.as_slice())
                        .map_or(bytes.len(), |n| body + n + closing.len());
                    blank(&mut out, i, end);
                    i = end;
                }
            } else if matches!(word, "b" | "c") && bytes.get(i) == Some(&b'"') {
                let end = quoted_end(bytes, i + 1, b'"');
                blank(&mut out, i, end);
                i = end;
            } else if word == "b" && bytes.get(i) == Some(&b'\'') {
                let end = quoted_end(bytes, i + 1, b'\'');
                blank(&mut out, i, end);
                i = end;
            }
        } else {
            i += 1;
        }
    }
    String::from_utf8(out).expect("masking replaces whole UTF-8 sequences with ASCII spaces")
}

/// The byte length of the one character before a closing `'` at the start
/// of `rest`, when `rest` begins a plain character literal.
fn char_literal_len(rest: &str) -> Option<usize> {
    let c = rest.chars().next()?;
    (c != '\'' && rest[c.len_utf8()..].starts_with('\'')).then(|| c.len_utf8())
}

/// The offset just past the `close` that ends a quoted literal whose body
/// starts at `from`, skipping backslash escapes.
fn quoted_end(bytes: &[u8], from: usize, close: u8) -> usize {
    let mut j = from;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b if b == close => return j + 1,
            _ => j += 1,
        }
    }
    bytes.len()
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// A token of masked code: an identifier, a raw one such as `r#type` with
/// its prefix, or one punctuation character, with its offset.
#[derive(Clone, Copy)]
struct Token<'a> {
    at: usize,
    text: &'a str,
}

fn tokens(code: &str) -> Vec<Token<'_>> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if is_ident_start(b) || b.is_ascii_digit() {
            let start = i;
            if code[i..].starts_with("r#") && bytes.get(i + 2).copied().is_some_and(is_ident_start)
            {
                i += 2;
            }
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            out.push(Token {
                at: start,
                text: &code[start..i],
            });
        } else {
            let len = code[i..].chars().next().map_or(1, char::len_utf8);
            out.push(Token {
                at: i,
                text: &code[i..i + len],
            });
            i += len;
        }
    }
    out
}

/// The offset of the `#` that opens the attribute enclosing `at`, if any.
fn enclosing_attribute(code: &str, at: usize) -> Option<usize> {
    let bytes = code.as_bytes();
    let mut depth = 0usize;
    let mut j = at;
    while j > 0 {
        j -= 1;
        match bytes[j] {
            b']' => depth += 1,
            b'[' if depth > 0 => depth -= 1,
            b'[' => {
                let before = code[..j].trim_end();
                let before = before.strip_suffix('!').unwrap_or(before);
                return before.ends_with('#').then(|| before.len() - 1);
            }
            _ => {}
        }
    }
    None
}

/// The index in `toks` of the `[` of the attribute whose `#` is at `hash`,
/// or `None` where that `#` opens no attribute.
fn attribute_bracket(toks: &[Token<'_>], hash: usize) -> Option<usize> {
    let is = |k: usize, text: &str| toks.get(k).is_some_and(|t| t.text == text);
    let open = if is(hash + 1, "!") {
        hash + 2
    } else {
        hash + 1
    };
    (is(hash, "#") && is(open, "[")).then_some(open)
}

/// The index in `toks` just past the bracket closing the one at `open`.
fn past_group(toks: &[Token<'_>], open: usize) -> usize {
    let mut depth = 0usize;
    for (k, t) in toks.iter().enumerate().skip(open) {
        match t.text {
            "[" | "(" | "{" => depth += 1,
            "]" | ")" | "}" => {
                depth -= 1;
                if depth == 0 {
                    return k + 1;
                }
            }
            _ => {}
        }
    }
    toks.len()
}

/// The name of the function, type or field the attribute ending before
/// `toks[from]` applies to.
fn item_name(toks: &[Token<'_>], mut k: usize) -> String {
    const ITEM_KEYWORDS: &[&str] = &["fn", "struct", "enum", "union", "type", "static", "const"];
    while k < toks.len() {
        let t = toks[k].text;
        if let Some(open) = attribute_bracket(toks, k) {
            k = past_group(toks, open);
        } else if t == "pub" {
            k += 1;
            if toks.get(k).is_some_and(|n| n.text == "(") {
                k = past_group(toks, k);
            }
        } else if ITEM_KEYWORDS.contains(&t) {
            return toks
                .get(k + 1)
                .map_or_else(|| "<unnamed>".to_owned(), |n| n.text.to_owned());
        } else if toks.get(k + 1).is_some_and(|n| n.text == ":")
            && toks.get(k + 2).is_none_or(|n| n.text != ":")
        {
            return t.to_owned();
        } else {
            k += 1;
        }
    }
    "<unnamed>".to_owned()
}

/// The `// SAFETY:` explanation in the run of comment and attribute lines
/// directly above line `attr_line` (0-based), or `None` without one. A blank
/// line or a line of code ends the run.
fn safety_explanation(lines: &[&str], masked: &[&str], attr_line: usize) -> Option<String> {
    let mut comments: Vec<usize> = Vec::new();
    let mut i = attr_line;
    while i > 0 {
        i -= 1;
        let original = lines[i].trim();
        let code = masked[i].trim();
        if original.is_empty() {
            break;
        }
        if code.is_empty() && original.starts_with("//") {
            comments.push(i);
            continue;
        }
        if code.starts_with('#') {
            continue;
        }
        if code.ends_with(']') {
            // The last line of an attribute spread over several lines:
            // carry on above its first line.
            let joined = masked[..=i].join("\n");
            let close = joined.rfind(']').unwrap_or(0);
            let Some(hash) = enclosing_attribute(&joined, close) else {
                break;
            };
            let start = joined[..hash].matches('\n').count();
            if !masked[start].trim().starts_with('#') {
                break;
            }
            i = start;
            continue;
        }
        break;
    }
    comments.reverse();
    let position = comments
        .iter()
        .rposition(|&l| lines[l].trim().starts_with("// SAFETY:"))?;
    let first = comments[position];
    let mut text = lines[first]
        .trim()
        .trim_start_matches("// SAFETY:")
        .trim()
        .to_owned();
    for (&line, &previous) in comments[position + 1..].iter().zip(&comments[position..]) {
        let original = lines[line].trim();
        let plain = !original.starts_with("///") && !original.starts_with("//!");
        if line != previous + 1 || !plain {
            break;
        }
        text.push(' ');
        text.push_str(original.trim_start_matches("//").trim());
    }
    Some(text)
}

/// The last path segment of a backticked `span`, without generic arguments:
/// `Idx` for `la_arena::Idx<T>`.
fn last_segment(span: &str) -> &str {
    let path = span.split('<').next().unwrap_or(span);
    path.rsplit("::").next().unwrap_or(path).trim()
}

fn starts_in_uppercase(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}

/// Whether `explanation` names a type in backticks, such as
/// `` `la_arena::Idx<T>` `` or `` `SmolStr` ``, other than `SalsaValue`.
fn names_blocking_type(explanation: &str) -> bool {
    explanation.split('`').skip(1).step_by(2).any(|span| {
        let last = last_segment(span);
        starts_in_uppercase(last) && last != "SalsaValue" && !span.contains("non_salsa_values")
    })
}

/// Whether `explanation` points at another opt-out, as in
/// ``as on `function_body` ``: a [`CROSS_REFERENCES`] phrase, starting a
/// word, followed by a backticked name that is not a type's. A type there, as
/// in ``a foreign type like `SmolStr` ``, illustrates the explanation.
fn refers_elsewhere(explanation: &str) -> bool {
    // ASCII-only, so offsets into `lowered` hold in `explanation` too.
    let lowered = explanation.to_ascii_lowercase();
    CROSS_REFERENCES.iter().any(|phrase| {
        lowered.match_indices(phrase).any(|(at, _)| {
            let starts_word = lowered[..at]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_');
            let name = explanation[at + phrase.len()..]
                .strip_prefix(" `")
                .and_then(|rest| rest.split('`').next())
                .map(last_segment);
            starts_word && name.is_some_and(|n| !starts_in_uppercase(n) && !PRIMITIVES.contains(&n))
        })
    })
}

fn judge(explanation: Option<String>) -> Option<Problem> {
    let Some(explanation) = explanation else {
        return Some(Problem::Missing);
    };
    if explanation.is_empty() {
        Some(Problem::Empty)
    } else if refers_elsewhere(&explanation) {
        Some(Problem::CrossReference)
    } else if !names_blocking_type(&explanation) {
        Some(Problem::NoBlocker)
    } else {
        None
    }
}

/// Every opt-out in `src` whose `// SAFETY:` comment fails the rule, and the
/// number of opt-outs found.
pub(super) fn audit(src: &str) -> (Vec<Finding>, usize) {
    let code = mask(src);
    let lines: Vec<&str> = src.split('\n').collect();
    let masked: Vec<&str> = code.split('\n').collect();
    let toks = tokens(&code);
    let mut findings = Vec::new();
    let mut seen = 0;
    for (k, window) in toks.windows(3).enumerate() {
        let [unsafe_kw, open, ident] = window else {
            continue;
        };
        if unsafe_kw.text != "unsafe" || open.text != "(" {
            continue;
        }
        let Some(&opt_out) = OPT_OUTS.iter().find(|o| **o == ident.text) else {
            continue;
        };
        let Some(hash) = enclosing_attribute(&code, unsafe_kw.at) else {
            continue;
        };
        seen += 1;
        let attr_line = code[..hash].matches('\n').count();
        let Some(bracket) = toks[..k]
            .iter()
            .rposition(|t| t.at == hash)
            .and_then(|attr| attribute_bracket(&toks, attr))
        else {
            continue;
        };
        let item = item_name(&toks, past_group(&toks, bracket));
        if let Some(problem) = judge(safety_explanation(&lines, &masked, attr_line)) {
            findings.push(Finding {
                line: attr_line + 1,
                item,
                opt_out,
                problem,
            });
        }
    }
    (findings, seen)
}
