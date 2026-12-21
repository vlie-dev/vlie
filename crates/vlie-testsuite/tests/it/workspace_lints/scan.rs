// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lexical scanners over workspace Rust sources for `workspace_lints.rs`:
//! - locating `clippy::print_stdout` / `clippy::print_stderr` lint attributes
//!   outside comments and literals (`REQ-6213`, `REQ-8876`);
//! - verifying `std::process::exit` appears only directly inside the crate-root
//!   `fn main` of CLI binary entry points (`REQ-6213`), catching `impl` and
//!   `trait` methods that `clippy::exit` does not inspect.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Non-Rust fixture/baseline directories under root `tests/` that belong to no
/// Cargo Rust target.
pub(super) const ROOT_TEST_FIXTURE_DIRS: &[&str] = &[
    "counting",
    "diagnostics",
    "layers",
    "oracle",
    "pipeline",
    "projects",
];

/// Every `.rs` file under `dir`, skipping `target`, hidden `.`-prefixed cache
/// directories (such as `tests/.cache`), and any directory named in `skip`.
pub(super) fn collect_rust_files(dir: &Path, skip: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name == "target" || name.starts_with('.') || skip.contains(&name) {
                continue;
            }
            collect_rust_files(&path, &[], out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Every Rust source file belonging to the root package or any workspace
/// member crate (`build.rs`, `src/`, `tests/`, `benches/`, `examples/`).
pub(super) fn workspace_rust_files(root: &Path, member_dirs: &[String]) -> Vec<PathBuf> {
    let mut package_roots = vec![root.to_path_buf()];
    for member in member_dirs {
        package_roots.push(root.join(member));
    }

    let mut files = Vec::new();
    for (is_root, pkg_dir) in package_roots.into_iter().enumerate() {
        let build_rs = pkg_dir.join("build.rs");
        if build_rs.is_file() {
            files.push(build_rs);
        }
        for subdir in ["src", "benches", "examples"] {
            collect_rust_files(&pkg_dir.join(subdir), &[], &mut files);
        }
        let test_skip = if is_root == 0 {
            ROOT_TEST_FIXTURE_DIRS
        } else {
            &[][..]
        };
        collect_rust_files(&pkg_dir.join("tests"), test_skip, &mut files);
    }
    files
}

/// If `bytes[i..]` opens a raw string or raw byte/C-string literal (`r"..."`,
/// `r#"..."#`, `br#"..."#`, `cr#"..."#`), returns the index just past its
/// closing delimiter.
fn skip_raw_string(bytes: &[u8], i: usize) -> Option<usize> {
    if i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
        return None;
    }
    let mut p = match bytes.get(i)? {
        b'r' => i + 1,
        b'b' | b'c' if bytes.get(i + 1) == Some(&b'r') => i + 2,
        _ => return None,
    };
    let mut hashes = 0usize;
    while bytes.get(p) == Some(&b'#') {
        hashes += 1;
        p += 1;
    }
    if bytes.get(p) != Some(&b'"') {
        return None;
    }
    p += 1;
    while p < bytes.len() {
        if bytes[p] == b'"'
            && p + 1 + hashes <= bytes.len()
            && bytes[p + 1..p + 1 + hashes].iter().all(|&b| b == b'#')
        {
            return Some(p + 1 + hashes);
        }
        p += 1;
    }
    Some(bytes.len())
}

/// Skip a quoted string literal starting at `bytes[i] == b'"'`.
fn skip_quoted_string(bytes: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = (i + 2).min(bytes.len()),
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// Skip a character or byte literal starting at `bytes[i] == b'\''`, or
/// advance by one byte when `'` begins a lifetime (`'db`, `'static`).
fn skip_char_or_lifetime(bytes: &[u8], i: usize) -> usize {
    if bytes.get(i + 1) == Some(&b'\\') {
        let mut p = i + 2;
        while p < bytes.len() && bytes[p] != b'\n' {
            if bytes[p] == b'\'' && p > i + 2 {
                return p + 1;
            }
            p += 1;
        }
        return i + 1;
    }
    if let Ok(rest) = std::str::from_utf8(&bytes[i + 1..]) {
        let mut chars = rest.chars();
        if let (Some(ch), Some('\'')) = (chars.next(), chars.next())
            && ch != '\''
            && ch != '\n'
        {
            return i + 1 + ch.len_utf8() + 1;
        }
    }
    i + 1
}

/// Skip a nested `/* ... */` block comment starting at `bytes[i..i + 2] == b"/*"`.
fn skip_block_comment(bytes: &[u8], mut i: usize) -> usize {
    let mut depth = 1usize;
    i += 2;
    while i < bytes.len() && depth > 0 {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            depth += 1;
            i += 2;
        } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
            depth -= 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    i
}

/// If `bytes[i] == b'#'` opens a `#[...]` or `#![...]` attribute, returns the
/// stripped attribute body (excluding comments and string literals) and the
/// byte offset just after the closing `]`.
fn parse_attribute(bytes: &[u8], i: usize) -> Option<(String, usize)> {
    if bytes.get(i) != Some(&b'#') {
        return None;
    }
    let mut p = i + 1;
    while p < bytes.len() && bytes[p].is_ascii_whitespace() {
        p += 1;
    }
    if bytes.get(p) == Some(&b'!') {
        p += 1;
        while p < bytes.len() && bytes[p].is_ascii_whitespace() {
            p += 1;
        }
    }
    if bytes.get(p) != Some(&b'[') {
        return None;
    }
    p += 1;
    let mut depth = 1usize;
    let mut body = String::new();
    while p < bytes.len() && depth > 0 {
        if p + 1 < bytes.len() && bytes[p] == b'/' && bytes[p + 1] == b'/' {
            while p < bytes.len() && bytes[p] != b'\n' {
                p += 1;
            }
        } else if p + 1 < bytes.len() && bytes[p] == b'/' && bytes[p + 1] == b'*' {
            p = skip_block_comment(bytes, p);
        } else if let Some(next) = skip_raw_string(bytes, p) {
            p = next;
        } else if (bytes[p] == b'b' || bytes[p] == b'c') && bytes.get(p + 1) == Some(&b'"') {
            p = skip_quoted_string(bytes, p + 1);
        } else if bytes[p] == b'"' {
            p = skip_quoted_string(bytes, p);
        } else if (bytes[p] == b'b' || bytes[p] == b'c') && bytes.get(p + 1) == Some(&b'\'') {
            p = skip_char_or_lifetime(bytes, p + 1);
        } else if bytes[p] == b'\'' {
            p = skip_char_or_lifetime(bytes, p);
        } else if bytes[p] == b'[' {
            depth += 1;
            body.push('[');
            p += 1;
        } else if bytes[p] == b']' {
            depth -= 1;
            if depth > 0 {
                body.push(']');
            }
            p += 1;
        } else {
            body.push(bytes[p] as char);
            p += 1;
        }
    }
    Some((body, p))
}

/// Extract each Rust attribute body (`#[...]` or `#![...]`) outside comments
/// and string/char literals, stripping comments and string literals inside the
/// attribute so `#[doc = "#[expect(clippy::print_stdout)]"]` never matches.
fn extract_attribute_bodies(source: &str) -> Vec<String> {
    let bytes = source.as_bytes();
    let mut attrs = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i = skip_block_comment(bytes, i);
        } else if let Some(next) = skip_raw_string(bytes, i) {
            i = next;
        } else if (bytes[i] == b'b' || bytes[i] == b'c') && bytes.get(i + 1) == Some(&b'"') {
            i = skip_quoted_string(bytes, i + 1);
        } else if bytes[i] == b'"' {
            i = skip_quoted_string(bytes, i);
        } else if (bytes[i] == b'b' || bytes[i] == b'c') && bytes.get(i + 1) == Some(&b'\'') {
            i = skip_char_or_lifetime(bytes, i + 1);
        } else if bytes[i] == b'\'' {
            i = skip_char_or_lifetime(bytes, i);
        } else if let Some((body, next)) = parse_attribute(bytes, i) {
            attrs.push(body);
            i = next;
        } else {
            i += 1;
        }
    }
    attrs
}

/// Whether `source` declares a lint attribute (`expect`, `allow`, `warn`,
/// `deny`, or `forbid`, directly or via `cfg_attr`) naming
/// `clippy::print_stdout` or `clippy::print_stderr`.
pub(super) fn has_print_lint_attribute(source: &str) -> bool {
    const LINT_VERBS: &[&str] = &["expect(", "allow(", "warn(", "deny(", "forbid("];
    for attr in extract_attribute_bodies(source) {
        let compact: String = attr.chars().filter(|c| !c.is_whitespace()).collect();
        let has_verb = LINT_VERBS.iter().any(|verb| compact.contains(verb));
        let names_print_lint =
            compact.contains("clippy::print_stdout") || compact.contains("clippy::print_stderr");
        if has_verb && names_print_lint {
            return true;
        }
    }
    false
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TokenKind {
    Ident(String),
    ColonColon,
    Colon,
    Arrow,
    Eq,
    Dot,
    Comma,
    Star,
    Semi,
    BraceOpen,
    BraceClose,
    ParenOpen,
    ParenClose,
    Other,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokenKind,
    line: usize,
}

fn count_newlines(slice: &[u8]) -> usize {
    slice.iter().filter(|&&b| b == b'\n').count()
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Tokenize `source` outside comments, literals, and attributes, keeping
/// 1-based line numbers on every token.
fn tokenize_code(source: &str) -> Vec<Token> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    let mut line = 1usize;

    while i < bytes.len() {
        if bytes[i] == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            let next = skip_block_comment(bytes, i);
            line += count_newlines(&bytes[i..next]);
            i = next;
            continue;
        }
        if let Some(next) = skip_raw_string(bytes, i) {
            line += count_newlines(&bytes[i..next]);
            i = next;
            continue;
        }
        if (bytes[i] == b'b' || bytes[i] == b'c') && bytes.get(i + 1) == Some(&b'"') {
            let next = skip_quoted_string(bytes, i + 1);
            line += count_newlines(&bytes[i..next]);
            i = next;
            continue;
        }
        if bytes[i] == b'"' {
            let next = skip_quoted_string(bytes, i);
            line += count_newlines(&bytes[i..next]);
            i = next;
            continue;
        }
        if (bytes[i] == b'b' || bytes[i] == b'c') && bytes.get(i + 1) == Some(&b'\'') {
            let next = skip_char_or_lifetime(bytes, i + 1);
            line += count_newlines(&bytes[i..next]);
            i = next;
            continue;
        }
        if bytes[i] == b'\'' {
            let next = skip_char_or_lifetime(bytes, i);
            line += count_newlines(&bytes[i..next]);
            i = next;
            continue;
        }
        if let Some((_, next)) = parse_attribute(bytes, i) {
            line += count_newlines(&bytes[i..next]);
            i = next;
            continue;
        }
        if bytes[i] == b'r'
            && bytes.get(i + 1) == Some(&b'#')
            && bytes.get(i + 2).is_some_and(|&b| is_ident_start(b))
        {
            let start = i + 2;
            let mut end = start + 1;
            while end < bytes.len() && is_ident_continue(bytes[end]) {
                end += 1;
            }
            let ident = String::from_utf8_lossy(&bytes[start..end]).into_owned();
            tokens.push(Token {
                kind: TokenKind::Ident(ident),
                line,
            });
            i = end;
            continue;
        }
        if is_ident_start(bytes[i]) {
            let start = i;
            let mut end = start + 1;
            while end < bytes.len() && is_ident_continue(bytes[end]) {
                end += 1;
            }
            let ident = String::from_utf8_lossy(&bytes[start..end]).into_owned();
            tokens.push(Token {
                kind: TokenKind::Ident(ident),
                line,
            });
            i = end;
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b':' && bytes[i + 1] == b':' {
            tokens.push(Token {
                kind: TokenKind::ColonColon,
                line,
            });
            i += 2;
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'-' && bytes[i + 1] == b'>' {
            tokens.push(Token {
                kind: TokenKind::Arrow,
                line,
            });
            i += 2;
            continue;
        }
        let kind = match bytes[i] {
            b':' => TokenKind::Colon,
            b'=' => TokenKind::Eq,
            b'.' => TokenKind::Dot,
            b',' => TokenKind::Comma,
            b'*' => TokenKind::Star,
            b';' => TokenKind::Semi,
            b'{' => TokenKind::BraceOpen,
            b'}' => TokenKind::BraceClose,
            b'(' => TokenKind::ParenOpen,
            b')' => TokenKind::ParenClose,
            _ => TokenKind::Other,
        };
        tokens.push(Token { kind, line });
        i += 1;
    }
    tokens
}

/// Parse a `use` tree slice (between `use` and `;`) and record any module
/// aliases for `std::process` and function aliases for `std::process::exit`.
fn collect_use_tree(
    prefix: &[String],
    tokens: &[Token],
    mod_aliases: &mut BTreeSet<String>,
    fn_aliases: &mut BTreeSet<String>,
) {
    let tokens = match tokens.first() {
        Some(Token {
            kind: TokenKind::ColonColon,
            ..
        }) => &tokens[1..],
        _ => tokens,
    };
    if tokens.is_empty() {
        return;
    }

    // Find a top-level `{ ... }` group if present: `a::b::{c, d}`.
    let mut brace_pos = None;
    for (idx, tok) in tokens.iter().enumerate() {
        if tok.kind == TokenKind::BraceOpen {
            brace_pos = Some(idx);
            break;
        }
    }

    if let Some(open_idx) = brace_pos {
        let mut extended = prefix.to_vec();
        for tok in &tokens[..open_idx] {
            if let TokenKind::Ident(seg) = &tok.kind {
                extended.push(seg.clone());
            }
        }
        // Find matching closing brace.
        let mut depth = 0usize;
        let mut close_idx = tokens.len();
        for (idx, tok) in tokens[open_idx..].iter().enumerate() {
            match tok.kind {
                TokenKind::BraceOpen => depth += 1,
                TokenKind::BraceClose => {
                    depth -= 1;
                    if depth == 0 {
                        close_idx = open_idx + idx;
                        break;
                    }
                }
                _ => {}
            }
        }
        let inner = &tokens[open_idx + 1..close_idx];
        let mut start = 0usize;
        let mut sub_depth = 0usize;
        for (idx, tok) in inner.iter().enumerate() {
            match tok.kind {
                TokenKind::BraceOpen => sub_depth += 1,
                TokenKind::BraceClose => sub_depth = sub_depth.saturating_sub(1),
                TokenKind::Comma if sub_depth == 0 => {
                    collect_use_tree(&extended, &inner[start..idx], mod_aliases, fn_aliases);
                    start = idx + 1;
                }
                _ => {}
            }
        }
        if start < inner.len() {
            collect_use_tree(&extended, &inner[start..], mod_aliases, fn_aliases);
        }
        return;
    }

    // Leaf use path: `seg1::seg2 [as alias]` or `seg1::*`.
    let mut path = prefix.to_vec();
    let mut alias: Option<String> = None;
    let mut is_glob = false;
    let mut idx = 0usize;
    while idx < tokens.len() {
        match &tokens[idx].kind {
            TokenKind::Ident(s) if s == "as" => {
                if let Some(Token {
                    kind: TokenKind::Ident(target),
                    ..
                }) = tokens.get(idx + 1)
                {
                    alias = Some(target.clone());
                }
                break;
            }
            TokenKind::Ident(s) if s == "self" => {}
            TokenKind::Ident(s) => path.push(s.clone()),
            TokenKind::Star => is_glob = true,
            _ => {}
        }
        idx += 1;
    }

    let segs: Vec<&str> = path.iter().map(String::as_str).collect();
    if segs == ["std", "process"] {
        let name = alias.unwrap_or_else(|| "process".to_owned());
        if name != "_" {
            mod_aliases.insert(name);
        }
        if is_glob {
            fn_aliases.insert("exit".to_owned());
        }
    } else if segs == ["std", "process", "exit"] {
        let name = alias.unwrap_or_else(|| "exit".to_owned());
        if name != "_" {
            fn_aliases.insert(name);
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Scope {
    /// Crate-root free `fn main` in a CLI binary entry point.
    EntryMain,
    /// Any `impl`, `trait`, `mod`, helper `fn`, or nested item.
    NonMain,
}

/// Return the 1-based line numbers of every `std::process::exit` reference in
/// `source` that lies outside the crate-root free `fn main` (when
/// `is_binary_root` is `true`, or anywhere in the file when `false`).
pub(super) fn non_main_process_exits(source: &str, is_binary_root: bool) -> Vec<usize> {
    let tokens = tokenize_code(source);
    let mut mod_aliases: BTreeSet<String> = BTreeSet::from(["process".to_owned()]);
    let mut fn_aliases: BTreeSet<String> = BTreeSet::new();

    // First pass: collect `use` imports of `std::process` / `std::process::exit`
    // and mark token ranges belonging to `use ...;` items so imports themselves
    // are not treated as call sites.
    let mut in_use = vec![false; tokens.len()];
    let mut i = 0usize;
    while i < tokens.len() {
        let prev_is_dot = i > 0 && tokens[i - 1].kind == TokenKind::Dot;
        if !prev_is_dot && matches!(&tokens[i].kind, TokenKind::Ident(s) if s == "use") {
            let start = i;
            let mut depth = 0usize;
            i += 1;
            while i < tokens.len() {
                match tokens[i].kind {
                    TokenKind::BraceOpen => depth += 1,
                    TokenKind::BraceClose => depth = depth.saturating_sub(1),
                    TokenKind::Semi if depth == 0 => break,
                    _ => {}
                }
                i += 1;
            }
            let end = i.min(tokens.len());
            collect_use_tree(
                &[],
                &tokens[start + 1..end],
                &mut mod_aliases,
                &mut fn_aliases,
            );
            for slot in &mut in_use[start..(end + 1).min(tokens.len())] {
                *slot = true;
            }
        }
        i += 1;
    }

    // Second pass: track scopes and detect `process::exit` / imported `exit`.
    let mut brace_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut scopes: Vec<(usize, Scope)> = Vec::new();
    let mut pending: Option<Scope> = None;
    let mut violations = Vec::new();

    let mut idx = 0usize;
    while idx < tokens.len() {
        if in_use[idx] {
            idx += 1;
            continue;
        }
        let prev = idx.checked_sub(1).map(|p| &tokens[p].kind);
        match &tokens[idx].kind {
            TokenKind::ParenOpen => paren_depth += 1,
            TokenKind::ParenClose => paren_depth = paren_depth.saturating_sub(1),
            TokenKind::Semi if paren_depth == 0 => {
                pending = None;
            }
            TokenKind::BraceOpen => {
                brace_depth += 1;
                if paren_depth == 0
                    && let Some(scope) = pending.take()
                {
                    scopes.push((brace_depth, scope));
                }
            }
            TokenKind::BraceClose => {
                if scopes.last().is_some_and(|&(d, _)| d == brace_depth) {
                    scopes.pop();
                }
                brace_depth = brace_depth.saturating_sub(1);
            }
            TokenKind::Ident(word)
                if paren_depth == 0
                    && prev != Some(&TokenKind::Dot)
                    && (word == "impl" || word == "trait" || word == "mod") =>
            {
                // Ignore `-> impl Trait` / `: impl Trait` / `= impl Trait` in signatures.
                if pending.is_none()
                    && !matches!(
                        prev,
                        Some(TokenKind::Arrow | TokenKind::Colon | TokenKind::Eq)
                    )
                {
                    pending = Some(Scope::NonMain);
                }
            }
            TokenKind::Ident(word) if prev != Some(&TokenKind::Dot) && word == "fn" => {
                if let Some(Token {
                    kind: TokenKind::Ident(fn_name),
                    ..
                }) = tokens.get(idx + 1)
                {
                    let is_entry_main = is_binary_root && scopes.is_empty() && fn_name == "main";
                    pending = Some(if is_entry_main {
                        Scope::EntryMain
                    } else {
                        Scope::NonMain
                    });
                }
            }
            TokenKind::Ident(word) => {
                let in_entry_main = matches!(scopes.last(), Some((_, Scope::EntryMain)));
                if !in_entry_main && prev != Some(&TokenKind::Dot) {
                    let is_qualified_exit = mod_aliases.contains(word)
                        && tokens.get(idx + 1).map(|t| &t.kind) == Some(&TokenKind::ColonColon)
                        && matches!(
                            tokens.get(idx + 2).map(|t| &t.kind),
                            Some(TokenKind::Ident(name)) if name == "exit"
                        );
                    let is_imported_exit = fn_aliases.contains(word)
                        && prev != Some(&TokenKind::ColonColon)
                        && !matches!(
                            prev,
                            Some(TokenKind::Ident(kw)) if kw == "fn" || kw == "let"
                        );
                    if is_qualified_exit || is_imported_exit {
                        violations.push(tokens[idx].line);
                    }
                }
            }
            _ => {}
        }
        idx += 1;
    }

    violations
}
