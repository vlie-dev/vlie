// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads Rust sources as tokens for the guards of this crate, so a comment, a
//! line break or a brace in a const argument can't hide code from them. The
//! body of a macro is tokens like any other.

use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};

/// The Rust files below `dir`, without a build's output.
pub fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                // `target/` can appear under a crate directory.
                if path.file_name().is_some_and(|name| name != "target") {
                    dirs.push(path);
                }
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
    }
    files
}

/// The tokens of the file at `path`.
pub fn read(path: &Path) -> TokenStream {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    tokens(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The tokens of `text`.
pub fn tokens(text: &str) -> Result<TokenStream, proc_macro2::LexError> {
    text.parse()
}

/// Calls `visit` with the tokens of `stream` and of each group in it.
pub fn each_level(stream: TokenStream, visit: &mut impl FnMut(&[TokenTree])) {
    let mut streams = vec![stream];
    while let Some(stream) = streams.pop() {
        let level: Vec<TokenTree> = stream.into_iter().collect();
        visit(&level);
        streams.extend(level.into_iter().filter_map(|token| match token {
            TokenTree::Group(group) => Some(group.stream()),
            _ => None,
        }));
    }
}

/// Whether `token` is the identifier `name`.
pub fn is_ident(token: Option<&TokenTree>, name: &str) -> bool {
    matches!(token, Some(TokenTree::Ident(ident)) if ident == name)
}

/// Whether `token` is the punctuation `mark`.
pub fn is_punct(token: Option<&TokenTree>, mark: char) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == mark)
}

/// The content of `token` when it is a group in `delimiter`.
pub fn group(token: Option<&TokenTree>, delimiter: Delimiter) -> Option<TokenStream> {
    match token {
        Some(TokenTree::Group(group)) if group.delimiter() == delimiter => Some(group.stream()),
        _ => None,
    }
}

/// The number of tokens of the generic arguments or parameters that `tokens`
/// starts with, both angle brackets included, or 0 where it has none.
pub fn generics_len(tokens: &[TokenTree]) -> usize {
    let mut depth = 0usize;
    let mut arrow = false;
    for (at, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Punct(punct) if punct.as_char() == '<' => depth += 1,
            // The `>` of `->` closes nothing.
            TokenTree::Punct(punct) if punct.as_char() == '>' && !arrow => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
        if depth == 0 {
            return if at == 0 { 0 } else { at + 1 };
        }
        arrow = matches!(token, TokenTree::Punct(p)
            if p.as_char() == '-' && p.spacing() == Spacing::Joint);
    }
    tokens.len()
}

/// The name of the type that `tokens` starts with: `Name` in
/// `&'a path::Name<'_>`.
pub fn type_name(mut tokens: &[TokenTree]) -> Option<String> {
    let mut name = None;
    while let Some(token) = tokens.first() {
        match token {
            TokenTree::Ident(ident) if ident == "where" || ident == "for" => break,
            TokenTree::Ident(ident) => name = Some(ident.to_string()),
            TokenTree::Punct(punct) if matches!(punct.as_char(), ':' | '&') => {}
            // A lifetime is a mark and an identifier.
            TokenTree::Punct(punct) if punct.as_char() == '\'' => tokens = &tokens[1..],
            _ => break,
        }
        tokens = tokens.get(1..)?;
    }
    name
}
