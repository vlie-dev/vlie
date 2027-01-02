// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generators of source files: a grammar of templates composes files, and edits
//! at token borders damage them. A template takes any expansion, so a part of
//! the composed files has a syntax error of its own, such as an operator in the
//! place of a lambda's body.

use proptest::prelude::*;
use proptest::sample::Index;
use vlie_parse_queries::lexer::{java, kotlin};

/// Templates by the letter that names their rule. `%x` in a template stands
/// for one expansion of the rule `x`. The first template of a rule is its
/// simplest one and holds no `%`, so a source always ends and shrinks.
pub(super) struct Grammar {
    pub(super) start: &'static str,
    pub(super) rules: &'static [(char, &'static [&'static str])],
}

impl Grammar {
    fn templates(&self, rule: char) -> &'static [&'static str] {
        self.rules
            .iter()
            .find(|(name, _)| *name == rule)
            .map(|(_, templates)| *templates)
            .expect("a template names a rule of its grammar")
    }

    /// Expand the start template from left to right. Each `%x` takes the next
    /// choice, and the simplest template of its rule when none is left.
    fn expand(&self, choices: &[u8]) -> String {
        let mut choices = choices.iter();
        let mut text = String::new();
        let mut open = vec![self.start.chars()];
        while let Some(template) = open.last_mut() {
            match template.next() {
                None => {
                    open.pop();
                }
                Some('%') => {
                    let rule = template.next().expect("a rule after `%`");
                    let templates = self.templates(rule);
                    let choice = choices.next().map_or(0, |&choice| usize::from(choice));
                    open.push(templates[choice % templates.len()].chars());
                }
                Some(other) => text.push(other),
            }
        }
        text
    }

    /// Composed source files, without damage.
    pub(super) fn sources(&'static self) -> impl Strategy<Value = String> {
        prop::collection::vec(any::<u8>(), 0..160).prop_map(|choices| self.expand(&choices))
    }

    /// Source files with one to three edits that damage them.
    pub(super) fn damaged(
        &'static self,
        lexer: Lexer,
        strays: &'static [&'static str],
    ) -> impl Strategy<Value = String> {
        (self.sources(), prop::collection::vec(damage(strays), 1..4)).prop_map(
            move |(source, edits)| {
                edits
                    .iter()
                    .fold(source, |text, edit| edit.apply(&text, lexer))
            },
        )
    }
}

/// A text whose tokens an edit damages.
#[derive(Clone, Copy, Debug)]
pub(super) enum Lexer {
    Java,
    Kotlin,
}

impl Lexer {
    /// The offsets at which the tokens of `text` start, and its length.
    fn borders(self, text: &str) -> Vec<usize> {
        let tokens = match self {
            Lexer::Java => java::token_stream(text).tokens,
            Lexer::Kotlin => kotlin::token_stream(text).tokens,
        };
        let mut borders = vec![0];
        let mut end = 0;
        for token in tokens {
            end += token.len as usize;
            borders.push(end);
        }
        borders
    }
}

/// One edit that damages a source file.
#[derive(Clone, Debug)]
enum Damage {
    /// Remove a token.
    Drop(Index),
    /// Write a token twice.
    Duplicate(Index),
    /// Exchange two tokens.
    Swap(Index, Index),
    /// End the file at a character.
    Truncate(Index),
    /// Write stray text before a token.
    Insert(Index, &'static str),
    /// Write stray text in place of a token.
    Replace(Index, &'static str),
    /// Write stray text before a character, inside a token too.
    Split(Index, &'static str),
}

fn damage(strays: &'static [&'static str]) -> impl Strategy<Value = Damage> {
    let at = any::<Index>;
    let stray = || prop::sample::select(strays);
    prop_oneof![
        4 => at().prop_map(Damage::Drop),
        2 => at().prop_map(Damage::Duplicate),
        2 => (at(), at()).prop_map(|(a, b)| Damage::Swap(a, b)),
        1 => at().prop_map(Damage::Truncate),
        4 => (at(), stray()).prop_map(|(at, text)| Damage::Insert(at, text)),
        2 => (at(), stray()).prop_map(|(at, text)| Damage::Replace(at, text)),
        1 => (at(), stray()).prop_map(|(at, text)| Damage::Split(at, text)),
    ]
}

impl Damage {
    fn apply(&self, text: &str, lexer: Lexer) -> String {
        if text.is_empty() {
            return match self {
                Damage::Insert(_, stray) | Damage::Replace(_, stray) | Damage::Split(_, stray) => {
                    (*stray).to_owned()
                }
                _ => String::new(),
            };
        }
        let borders = lexer.borders(text);
        let token = |at: &Index| {
            let index = at.index(borders.len() - 1);
            borders[index]..borders[index + 1]
        };
        let character = |at: &Index| {
            let mut offset = at.index(text.len());
            while !text.is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        };
        let spliced = |range: std::ops::Range<usize>, by: &str| {
            [&text[..range.start], by, &text[range.end..]].concat()
        };
        match self {
            Damage::Drop(at) => spliced(token(at), ""),
            Damage::Duplicate(at) => {
                let token = token(at);
                spliced(token.end..token.end, &text[token])
            }
            Damage::Swap(a, b) => {
                let (a, b) = (token(a), token(b));
                let (first, second) = if a.start <= b.start { (a, b) } else { (b, a) };
                if first == second {
                    return text.to_owned();
                }
                [
                    &text[..first.start],
                    &text[second.clone()],
                    &text[first.end..second.start],
                    &text[first],
                    &text[second.end..],
                ]
                .concat()
            }
            Damage::Truncate(at) => text[..character(at)].to_owned(),
            Damage::Insert(at, stray) => {
                let start = token(at).start;
                spliced(start..start, stray)
            }
            Damage::Replace(at, stray) => spliced(token(at), stray),
            Damage::Split(at, stray) => {
                let at = character(at);
                spliced(at..at, stray)
            }
        }
    }
}
