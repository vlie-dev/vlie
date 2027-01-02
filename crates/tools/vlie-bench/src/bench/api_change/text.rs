// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The same change made as an agent with only search and text edits makes it:
//! one pass over every whole-word match of the method's name.
//!
//! The policy reads no types, so it can't tell an overload or another class's
//! method of the same name apart. It is fixed, so a run repeats exactly.

/// What the pass changes at each match.
pub struct TextChange<'a> {
    pub old_name: &'a str,
    pub new_name: &'a str,
    /// The parameter the method gains, last in its list.
    pub added: Option<Added<'a>>,
}

/// A new parameter as each place writes it.
pub struct Added<'a> {
    pub java_parameter: &'a str,
    pub kotlin_parameter: &'a str,
    /// What a call passes.
    pub argument: &'a str,
}

/// `text` with every match changed, or `None` when it has none.
///
/// A match with an argument list is a declaration when a type or `fun` comes
/// before it, and a call otherwise. A match without one, such as a reference
/// or a documentation link, takes the new name only.
pub fn edit(text: &str, kotlin: bool, change: &TextChange<'_>) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = 0;
    for (start, _) in text.match_indices(change.old_name) {
        let end = start + change.old_name.len();
        if start < rest
            || text[..start].chars().next_back().is_some_and(is_word)
            || text[end..].chars().next().is_some_and(is_word)
        {
            continue;
        }
        out.push_str(&text[rest..start]);
        out.push_str(change.new_name);
        rest = end;
        let Some(added) = &change.added else {
            continue;
        };
        let documented = text[..start].ends_with('#');
        let Some(close) = closing_parenthesis(text, end).filter(|_| !documented) else {
            continue;
        };
        let added = match (is_declaration(&text[..start], kotlin), kotlin) {
            (true, true) => added.kotlin_parameter,
            (true, false) => added.java_parameter,
            (false, _) => added.argument,
        };
        // The arguments can hold further calls.
        let list = &text[end..close];
        out.push_str(&edit(list, kotlin, change).unwrap_or_else(|| list.to_owned()));
        if !text[end + 1..close].trim().is_empty() {
            out.push_str(", ");
        }
        out.push_str(added);
        rest = close;
    }
    if rest == 0 {
        return None;
    }
    out.push_str(&text[rest..]);
    Some(out)
}

/// The lines of `text` a search for the name prints.
pub fn matching_lines<'a>(text: &'a str, name: &str) -> impl Iterator<Item = &'a str> {
    text.lines().filter(move |line| {
        line.match_indices(name).any(|(start, _)| {
            !line[..start].chars().next_back().is_some_and(is_word)
                && !line[start + name.len()..]
                    .chars()
                    .next()
                    .is_some_and(is_word)
        })
    })
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The offset of the `)` that closes the `(` at `open`, skipping literals.
fn closing_parenthesis(text: &str, open: usize) -> Option<usize> {
    if !text[open..].starts_with('(') {
        return None;
    }
    let mut depth = 0_usize;
    let mut quote = None;
    let mut escaped = false;
    for (offset, c) in text[open..].char_indices() {
        if let Some(end) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == end {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + offset);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether the text before a name makes it a declaration's.
fn is_declaration(before: &str, kotlin: bool) -> bool {
    let word = |text: &str| {
        let text = text.trim_end();
        text[word_start(text)..].to_owned()
    };
    if kotlin {
        return word(before_receiver_and_type_parameters(before)) == "fun";
    }
    if !before.ends_with(char::is_whitespace) {
        return false;
    }
    let before = before.trim_end();
    // `List<A> name` declares, and `a > name()` compares.
    let type_end = before.ends_with(']')
        || before.ends_with('>')
            && without_type_arguments(before, false)
                .is_some_and(|rest| rest.ends_with(|c: char| is_word(c)));
    let previous = word(before);
    let keyword = [
        "return", "throw", "else", "do", "yield", "assert", "case", "new",
    ];
    type_end || !previous.is_empty() && !keyword.contains(&previous.as_str())
}

/// The offset where the word that ends `text` starts, or its length when it
/// ends in none.
fn word_start(text: &str) -> usize {
    text.char_indices()
        .rev()
        .take_while(|&(_, c)| is_word(c))
        .last()
        .map_or(text.len(), |(start, _)| start)
}

/// `text`, which ends in `>`, without the `<...>` list that `>` closes, or
/// `None` when no `<` opens it.
fn without_type_arguments(text: &str, kotlin: bool) -> Option<&str> {
    if !text.ends_with('>') {
        return None;
    }
    let mut depth = 0_usize;
    for (offset, c) in text.char_indices().rev() {
        match c {
            '>' => depth += 1,
            '<' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(&text[..offset]);
                }
            }
            c if is_word(c)
                || c.is_whitespace()
                || ".?,[]@".contains(c)
                || kotlin && ":*".contains(c) => {}
            _ => return None,
        }
    }
    None
}

/// `before` without the extension receiver, such as `List<A>?.`, and the type
/// parameters that a Kotlin declaration puts between `fun` and its name.
fn before_receiver_and_type_parameters(before: &str) -> &str {
    let mut rest = before.trim_end();
    while let Some(receiver) = rest.strip_suffix('.') {
        let receiver = receiver.strip_suffix('?').unwrap_or(receiver);
        let receiver = without_type_arguments(receiver, true).unwrap_or(receiver);
        rest = &receiver[..word_start(receiver)];
    }
    rest = rest.trim_end();
    without_type_arguments(rest, true)
        .unwrap_or(rest)
        .trim_end()
}
