// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A reader of the variables a JDK make file assigns, not an evaluator of
//! make: assignments, `+=`, line continuations, comments, `define` blocks
//! skipped, and the conditionals the JDK's module settings use.
//!
//! References expand as they are read. `$(call isTargetOs, …)` and
//! `$(call isTargetOsType, …)` answer for the host, `$(wildcard …)` stays the
//! pattern it names, and `$(TOPDIR)` stays written so the caller can place it.
//! A condition reads every other unassigned reference as empty, as make reads
//! a variable the build's default configuration leaves unset. A value keeps
//! such a reference as written, so the caller sees what it couldn't expand.

use std::collections::BTreeMap;

/// The variables a make file leaves assigned.
pub(super) type Variables = BTreeMap<String, String>;

/// The reference to the tree's root, which values keep as written.
pub(super) const TOPDIR: &str = "$(TOPDIR)";

/// The variables `text` assigns in a build for the operating system make calls
/// `os`, a Unix one.
pub(super) fn read(text: &str, os: &str) -> Variables {
    let mut variables = Variables::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut defining = false;
    for line in logical_lines(text) {
        // A recipe belongs to a rule and assigns nothing.
        if line.starts_with('\t') {
            continue;
        }
        let line = uncommented(&line).trim();
        if defining {
            defining = line != "endef";
            continue;
        }
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let live = blocks.iter().all(|block| block.live);
        match word {
            "define" => defining = true,
            "ifeq" | "ifneq" | "ifdef" | "ifndef" => {
                let live = holds(word, rest.trim(), &variables, os);
                blocks.push(Block { live, taken: live });
            }
            "else" => {
                if let Some(block) = blocks.last_mut() {
                    let (word, condition) = rest
                        .trim()
                        .split_once(char::is_whitespace)
                        .unwrap_or((rest.trim(), ""));
                    block.live = !block.taken
                        && (word.is_empty() || holds(word, condition.trim(), &variables, os));
                    block.taken |= block.live;
                }
            }
            "endif" => {
                blocks.pop();
            }
            _ if live => assign(line, &mut variables, os),
            _ => {}
        }
    }
    variables
}

/// The words of `value`: its parts between whitespace, except that a `$(…)`
/// or `${…}` reference the reader left unexpanded stays whole in its word, so
/// no part of its arguments reads as a word of its own.
pub(super) fn words(value: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut start = None;
    let mut depth = 0usize;
    let mut previous = ' ';
    for (at, c) in value.char_indices() {
        match c {
            '(' | '{' if depth > 0 || previous == '$' => depth += 1,
            ')' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        previous = c;
        if depth == 0 && c.is_whitespace() {
            if let Some(start) = start.take() {
                words.push(&value[start..at]);
            }
        } else if start.is_none() {
            start = Some(at);
        }
    }
    if let Some(start) = start {
        words.push(&value[start..]);
    }
    words
}

/// One open conditional.
struct Block {
    /// Whether the branch being read is one make reads.
    live: bool,
    /// Whether a branch of it has held already, so no later one can.
    taken: bool,
}

/// The lines of `text`, each joined with those a trailing `\` continues it
/// onto.
fn logical_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut pending = String::new();
    for line in text.lines() {
        match line.strip_suffix('\\') {
            Some(head) => {
                pending.push_str(head);
                pending.push(' ');
            }
            None => {
                pending.push_str(line);
                lines.push(std::mem::take(&mut pending));
            }
        }
    }
    if !pending.is_empty() {
        lines.push(pending);
    }
    lines
}

fn uncommented(line: &str) -> &str {
    let mut previous = ' ';
    for (at, c) in line.char_indices() {
        if c == '#' && previous != '\\' {
            return &line[..at];
        }
        previous = c;
    }
    line
}

/// Carries out `line` where it is an assignment.
fn assign(line: &str, variables: &mut Variables, os: &str) {
    let Some(equals) = line.find('=') else {
        return;
    };
    let (head, value) = (&line[..equals], line[equals + 1..].trim());
    let (name, operator) = ["+", "::", ":", "?"]
        .iter()
        .find_map(|op| head.strip_suffix(op).map(|name| (name, *op)))
        .unwrap_or((head, ""));
    let name = expand(name.trim(), variables, os, Unset::Keep);
    // A space or a colon makes the line a rule or a function call.
    if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c == ':') {
        return;
    }
    let value = expand(value, variables, os, Unset::Keep);
    match operator {
        "+" => {
            let held = variables.entry(name).or_default();
            if !held.is_empty() {
                held.push(' ');
            }
            held.push_str(&value);
        }
        "?" => {
            variables.entry(name).or_insert(value);
        }
        _ => {
            variables.insert(name, value);
        }
    }
}

/// Whether the condition `word condition` holds.
fn holds(word: &str, condition: &str, variables: &Variables, os: &str) -> bool {
    let expanded = |text: &str| expand(text, variables, os, Unset::Empty).trim().to_string();
    match word {
        "ifdef" | "ifndef" => {
            let defined = variables
                .get(&expanded(condition))
                .is_some_and(|v| !v.is_empty());
            defined == (word == "ifdef")
        }
        "ifeq" | "ifneq" => {
            let Some(inner) = condition
                .strip_prefix('(')
                .and_then(|c| c.strip_suffix(')'))
            else {
                return false;
            };
            let mut depth = 0usize;
            let comma = inner.char_indices().find(|&(_, c)| {
                match c {
                    '(' => depth += 1,
                    ')' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                c == ',' && depth == 0
            });
            let Some((comma, _)) = comma else {
                return false;
            };
            let equal = expanded(&inner[..comma]) == expanded(&inner[comma + 1..]);
            equal == (word == "ifeq")
        }
        _ => false,
    }
}

/// What a reference to nothing this reader knows expands to.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Unset {
    Keep,
    Empty,
}

/// `text` with its `$(…)` references expanded, innermost first.
fn expand(text: &str, variables: &Variables, os: &str, unset: Unset) -> String {
    let mut out = String::new();
    // Each open reference: its expanded body so far and its open parentheses.
    let mut open: Vec<(String, usize)> = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '$' && chars.peek() == Some(&'(') {
            chars.next();
            open.push((String::new(), 0));
            continue;
        }
        let Some((body, depth)) = open.last_mut() else {
            out.push(c);
            continue;
        };
        if c == ')' && *depth == 0 {
            let value = reference(body, variables, os, unset);
            open.pop();
            match open.last_mut() {
                Some((outer, _)) => outer.push_str(&value),
                None => out.push_str(&value),
            }
            continue;
        }
        match c {
            '(' => *depth += 1,
            ')' => *depth -= 1,
            _ => {}
        }
        body.push(c);
    }
    // An unterminated reference stays as written.
    for (body, _) in open {
        out.push_str("$(");
        out.push_str(&body);
    }
    out
}

/// What `$(body)` expands to.
fn reference(body: &str, variables: &Variables, os: &str, unset: Unset) -> String {
    let (function, argument) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
    match function {
        "wildcard" => return argument.trim().to_string(),
        "call" => {
            if let Some((name, words)) = argument.split_once(',') {
                let target = match name.trim() {
                    "isTargetOs" => Some(os),
                    "isTargetOsType" => Some("unix"),
                    _ => None,
                };
                if let Some(target) = target {
                    return words.split_whitespace().any(|w| w == target).to_string();
                }
            }
        }
        _ => {}
    }
    match variables.get(body) {
        Some(value) => value.clone(),
        None if unset == Unset::Empty => String::new(),
        None => format!("$({body})"),
    }
}
