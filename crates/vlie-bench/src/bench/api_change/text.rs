// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The same change made as an agent with only search and text edits makes it:
//! one pass over every whole-word match of the method's name.
//!
//! The policy reads no types, so it can't tell an overload or another class's
//! method of the same name apart. It is fixed, so a run repeats exactly.

/// What the pass changes at each match.
pub(super) struct TextChange<'a> {
    pub(super) old_name: &'a str,
    pub(super) new_name: &'a str,
    /// The parameter the method gains, last in its list.
    pub(super) added: Option<Added<'a>>,
}

/// A new parameter as each place writes it.
pub(super) struct Added<'a> {
    pub(super) java_parameter: &'a str,
    pub(super) kotlin_parameter: &'a str,
    /// What a call passes.
    pub(super) argument: &'a str,
}

/// `text` with every match changed, or `None` when it has none.
///
/// A match with an argument list is a declaration when a type or `fun` comes
/// before it, and a call otherwise. A match without one, such as a reference
/// or a documentation link, takes the new name only.
pub(super) fn edit(text: &str, kotlin: bool, change: &TextChange<'_>) -> Option<String> {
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
pub(super) fn matching_lines<'a>(text: &'a str, name: &str) -> impl Iterator<Item = &'a str> {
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
        let start = text
            .char_indices()
            .rev()
            .take_while(|&(_, c)| is_word(c))
            .last();
        start.map_or("", |(start, _)| &text[start..]).to_owned()
    };
    if kotlin {
        return word(before) == "fun";
    }
    if !before.ends_with(char::is_whitespace) {
        return false;
    }
    let before = before.trim_end();
    let type_end = before.ends_with(['>', ']']) && !before.ends_with("->");
    let previous = word(before);
    let keyword = ["return", "throw", "else", "do", "yield", "assert", "case"];
    type_end || !previous.is_empty() && !keyword.contains(&previous.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGE: TextChange<'_> = TextChange {
        old_name: "run",
        new_name: "execute",
        added: Some(Added {
            java_parameter: "boolean urgent",
            kotlin_parameter: "urgent: Boolean",
            argument: "false",
        }),
    };

    #[test]
    fn declarations_calls_and_references_change_by_their_shape() {
        for (kotlin, before, after) in [
            (false, "int run() {", "int execute(boolean urgent) {"),
            (
                false,
                "List<A> run(int a) {",
                "List<A> execute(int a, boolean urgent) {",
            ),
            (false, "return run(1);", "return execute(1, false);"),
            (false, "x -> run(x)", "x -> execute(x, false)"),
            (false, "a.run(\")\");", "a.execute(\")\", false);"),
            (false, "{@link A#run(int)}", "{@link A#execute(int)}"),
            (
                false,
                "a.run(b.run(1));",
                "a.execute(b.execute(1, false), false);",
            ),
            (false, "f(A::run);", "f(A::execute);"),
            (
                true,
                "override fun run(a: Int)",
                "override fun execute(a: Int, urgent: Boolean)",
            ),
            (true, "= a.run()", "= a.execute(false)"),
        ] {
            assert_eq!(
                edit(before, kotlin, &CHANGE).as_deref(),
                Some(after),
                "{before}"
            );
        }
    }

    #[test]
    fn a_change_that_keeps_the_parameters_only_renames() {
        let change = TextChange {
            added: None,
            ..CHANGE
        };
        assert_eq!(
            edit("int run() { return a.run(b::run); }", false, &change).as_deref(),
            Some("int execute() { return a.execute(b::execute); }")
        );
    }

    #[test]
    fn another_word_is_no_match() {
        assert_eq!(edit("rerun(); runner(); run2();", false, &CHANGE), None);
        assert_eq!(matching_lines("rerun\na.run()\nrun\n", "run").count(), 2);
    }
}
