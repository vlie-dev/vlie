// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the `SyntaxKind` enum declares: every kind, and the text of the tokens
//! that have a fixed one.

use std::collections::BTreeSet;

use anyhow::{Result, bail};

/// The language whose keywords a grammar means.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Language {
    Java,
    Kotlin,
}

/// The token a grammar's quoted text stands for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Token {
    /// Any token of this kind.
    Kind(String),
    /// An identifier token with this text: a word that the lexer doesn't know
    /// as a keyword.
    Word(String),
}

impl Token {
    /// The kind of the token in the tree.
    pub(super) fn kind(&self) -> &str {
        match self {
            Self::Kind(kind) => kind,
            Self::Word(_) => "IDENT",
        }
    }

    /// Whether the token is a word of the language and no punctuation.
    pub(super) fn is_keyword(&self) -> bool {
        match self {
            Self::Kind(kind) => kind.ends_with("_KW"),
            Self::Word(_) => true,
        }
    }
}

/// A token kind with a fixed text.
struct FixedText {
    text: String,
    kind: String,
    value: u32,
}

/// The kinds that `vlie-syntax-kind` declares.
pub(super) struct Kinds {
    declared: BTreeSet<String>,
    fixed: Vec<FixedText>,
}

impl Kinds {
    /// Reads the variants `NAME = 0x…` of the enum's source. A doc line that
    /// starts with the text of the token in backticks, followed by nothing or
    /// by a note in parentheses (``/// `>>>` (Java unsigned right shift)``),
    /// gives the variant below it that text. Prose that only mentions a text
    /// gives none: ``/// Template entry end (`}` closing a `${`)`` is no `}`.
    pub(super) fn parse(source: &str) -> Self {
        let mut kinds = Self {
            declared: BTreeSet::new(),
            fixed: Vec::new(),
        };
        let mut text: Option<String> = None;
        for line in source.lines() {
            let line = line.trim_start();
            if let Some(doc) = line.strip_prefix("///") {
                text = fixed_text(doc.trim());
            } else if let Some((kind, value)) = variant(line) {
                kinds.declared.insert(kind.to_owned());
                if let Some(text) = text.take() {
                    kinds.fixed.push(FixedText {
                        text,
                        kind: kind.to_owned(),
                        value,
                    });
                }
            } else if !line.is_empty() {
                text = None;
            }
        }
        kinds
    }

    /// Whether a kind of this name is declared. A node name without a kind of
    /// its own groups other nodes and stands for none in the tree.
    pub(super) fn is_declared(&self, kind: &str) -> bool {
        self.declared.contains(kind)
    }

    /// Resolves the quoted text of a grammar: to the kind with this fixed text,
    /// to the kind of the same name in lower case (`'ident'`, `'int_literal'`),
    /// or to a word. Fails for a text that is none of these.
    pub(super) fn token(&self, text: &str, language: Language) -> Result<Token> {
        if let Some(kind) = self.fixed_kind(text, language) {
            return Ok(Token::Kind(kind.to_owned()));
        }
        let kind = text.to_ascii_uppercase();
        if text == text.to_ascii_lowercase() && self.is_declared(&kind) {
            return Ok(Token::Kind(kind));
        }
        if text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Ok(Token::Word(text.to_owned()));
        }
        bail!("no token is written `{text}`")
    }

    /// The kind with this fixed text in the language. A keyword of the language
    /// (Java `0x0400`, Kotlin `0x0500`) comes before a delimiter or operator
    /// (below `0x0400`), which the languages share; the tokens of other
    /// languages are never selected.
    fn fixed_kind(&self, text: &str, language: Language) -> Option<&str> {
        let own = match language {
            Language::Java => 0x0400..0x0500,
            Language::Kotlin => 0x0500..0x0600,
        };
        let of_other_language = |kind: &FixedText| {
            ["SC_", "GR_", "CLJ_"]
                .iter()
                .any(|prefix| kind.kind.starts_with(prefix))
                || (0x0280..0x02A0).contains(&kind.value) // Clojure reader macros
        };
        self.fixed
            .iter()
            .filter(|kind| kind.text == text && !of_other_language(kind))
            .filter(|kind| kind.value < 0x0400 || own.contains(&kind.value))
            .min_by_key(|kind| !own.contains(&kind.value))
            .map(|kind| kind.kind.as_str())
    }
}

/// The token text a doc line gives, as [`Kinds::parse`] describes.
fn fixed_text(doc: &str) -> Option<String> {
    let (text, note) = doc.strip_prefix('`')?.split_once('`')?;
    let note = note.trim();
    (!text.is_empty() && (note.is_empty() || (note.starts_with('(') && note.ends_with(')'))))
        .then(|| text.to_owned())
}

/// The name and the value of a variant's line `NAME = 0x…,`.
fn variant(line: &str) -> Option<(&str, u32)> {
    let (name, rest) = line.split_once(" = 0x")?;
    let digits = rest
        .find(|c: char| !c.is_ascii_hexdigit())
        .map_or(rest, |end| &rest[..end]);
    name.chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
        .map(|value| (name, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "\
    /// Any identifier.
    IDENT = 0x0001,
    /// Template entry end (`}` closing a `${`).
    TEMPLATE_ENTRY_END = 0x0112,
    /// `}`
    R_BRACE = 0x0206,
    /// `>>>` (Java unsigned right shift)
    GT_GT_GT = 0x0317,
    /// `class`
    CLASS_KW = 0x0408,
    /// `object`
    KT_OBJECT_KW = 0x0511,
    INT_LITERAL = 0x0100,
";

    fn kind(name: &str) -> Token {
        Token::Kind(name.to_owned())
    }

    #[test]
    fn a_doc_line_gives_a_text_only_when_it_starts_with_it() {
        let kinds = Kinds::parse(SOURCE);
        // Prose that mentions `}` must not take it from R_BRACE: every brace
        // accessor would look for a kind that no brace has.
        assert_eq!(
            kinds.token("}", Language::Java).expect("a token"),
            kind("R_BRACE")
        );
        assert_eq!(
            kinds.token(">>>", Language::Java).expect("a token"),
            kind("GT_GT_GT")
        );
    }

    #[test]
    fn a_keyword_belongs_to_its_language() {
        let kinds = Kinds::parse(SOURCE);
        let word = |text: &str| Token::Word(text.to_owned());
        assert_eq!(
            kinds.token("class", Language::Java).expect("a token"),
            kind("CLASS_KW")
        );
        assert_eq!(
            kinds.token("object", Language::Java).expect("a token"),
            word("object")
        );
        assert_eq!(
            kinds.token("object", Language::Kotlin).expect("a token"),
            kind("KT_OBJECT_KW")
        );
    }

    #[test]
    fn a_name_of_a_kind_stands_for_every_token_of_it() {
        let kinds = Kinds::parse(SOURCE);
        assert_eq!(
            kinds.token("int_literal", Language::Java).expect("a token"),
            kind("INT_LITERAL")
        );
        assert_eq!(
            kinds.token("ident", Language::Java).expect("a token"),
            kind("IDENT")
        );
    }

    #[test]
    fn a_text_that_no_token_has_is_an_error() {
        let error = Kinds::parse(SOURCE)
            .token("=>>", Language::Java)
            .expect_err("no such token");
        assert_eq!(error.to_string(), "no token is written `=>>`");
    }
}
