// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `.ungram` grammars describe the trees that the parsers build, and each
//! generated accessor returns the children of its slot (REQ-1803, REQ-1804).
//!
//! `cargo xtask codegen` writes the tables of all accessors in
//! `ast_accessors/`, so that a new accessor is checked without a new test.

mod grammar;
mod java;
mod kotlin;
mod snippets;

use std::collections::{BTreeMap, BTreeSet};
use std::hint::black_box;
use std::path::{Path, PathBuf};

use rowan::NodeOrToken;
use vlie_parse_queries::ast::java::make as java_make;
use vlie_parse_queries::ast::kotlin::{labels, make as kotlin_make};
use vlie_parse_queries::{
    AstNode, ParseMode, SyntaxNode, SyntaxToken, lexer, parse_java, parse_java_module,
    parse_kotlin, parse_kotlin_script,
};
use vlie_syntax_kind::SyntaxKind;

use grammar::{TreeGrammar, is_token};

/// An accessor: its method, what it reads as the grammar names it, and a call
/// of it on a node.
type Accessor<T> = (&'static str, &'static str, fn(&SyntaxNode) -> T);

/// The accessors of a node type.
struct Node {
    /// The node's name in the grammar.
    name: &'static str,
    /// The accessors of children, each with the name of its slot.
    children: &'static [Accessor<Vec<SyntaxNode>>],
    /// The accessors of tokens, each with its token.
    tokens: &'static [Accessor<Option<SyntaxToken>>],
}

/// What an accessor of one child returned.
fn one<N: AstNode>(child: Option<Option<N>>) -> Vec<SyntaxNode> {
    all(child)
}

/// What an accessor of a list returned.
fn all<N: AstNode>(children: Option<impl IntoIterator<Item = N>>) -> Vec<SyntaxNode> {
    children
        .into_iter()
        .flatten()
        .map(|child| child.syntax().clone())
        .collect()
}

#[derive(Copy, Clone)]
enum Language {
    Java,
    Kotlin,
}

/// How a source is read, with its text.
struct Source {
    name: String,
    parse: fn(&str) -> (SyntaxNode, bool),
    text: String,
}

impl Language {
    fn grammar(self) -> TreeGrammar {
        TreeGrammar::new(match self {
            Self::Java => {
                include_str!(
                    "../../../../../crates/syntax/vlie-parse-queries/src/grammar/java.ungram"
                )
            }
            Self::Kotlin => {
                include_str!(
                    "../../../../../crates/syntax/vlie-parse-queries/src/grammar/kotlin.ungram"
                )
            }
        })
    }

    fn nodes(self) -> &'static [Node] {
        match self {
            Self::Java => java::NODES,
            Self::Kotlin => kotlin::NODES,
        }
    }

    fn snippets(self) -> Vec<Source> {
        let of = |parse, texts: &[&str]| -> Vec<Source> {
            texts
                .iter()
                .map(|text| Source {
                    name: (*text).to_owned(),
                    parse,
                    text: (*text).to_owned(),
                })
                .collect()
        };
        match self {
            Self::Java => of(java, snippets::JAVA),
            Self::Kotlin => {
                let mut sources = of(kotlin, snippets::KOTLIN);
                sources.extend(of(kotlin_script, snippets::KOTLIN_SCRIPT));
                sources
            }
        }
    }

    /// The fixtures of these directories under `tests`.
    fn fixtures(self, suites: &[&str]) -> Vec<Source> {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests");
        let mut paths = Vec::new();
        for suite in suites {
            files(&tests.join(suite), &mut paths);
        }
        paths.sort();
        paths
            .iter()
            .filter_map(|path| {
                let parse = match (self, path.extension()?.to_str()?) {
                    (Self::Java, "java") if path.ends_with("module-info.java") => java_module,
                    (Self::Java, "java") => java,
                    (Self::Kotlin, "kt") => kotlin,
                    (Self::Kotlin, "kts") => kotlin_script,
                    _ => return None,
                };
                let text = std::fs::read_to_string(path).ok()?;
                Some(Source {
                    name: path.display().to_string(),
                    parse,
                    text,
                })
            })
            .collect()
    }
}

/// The root of a parse and whether the text has no lexical and no syntax
/// error.
fn java(text: &str) -> (SyntaxNode, bool) {
    let parse = parse_java(text, ParseMode::Full);
    let is_ok = parse.ok() && lexer::java::token_stream(text).diagnostics.is_empty();
    (parse.tree().syntax().clone(), is_ok)
}

fn java_module(text: &str) -> (SyntaxNode, bool) {
    let parse = parse_java_module(text);
    let is_ok = parse.ok() && lexer::java::token_stream(text).diagnostics.is_empty();
    (parse.tree().syntax().clone(), is_ok)
}

fn kotlin(text: &str) -> (SyntaxNode, bool) {
    let parse = parse_kotlin(text, ParseMode::Full);
    let is_ok = parse.ok() && lexer::kotlin::token_stream(text).diagnostics.is_empty();
    (parse.tree().syntax().clone(), is_ok)
}

fn kotlin_script(text: &str) -> (SyntaxNode, bool) {
    let parse = parse_kotlin_script(text, ParseMode::Full);
    let is_ok = parse.ok() && lexer::kotlin::token_stream(text).diagnostics.is_empty();
    (parse.tree().syntax().clone(), is_ok)
}

fn files(directory: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).expect("a fixture directory") {
        let path = entry.expect("a fixture").path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// The kinds of the children of `node`, with the text of identifiers.
fn shape(node: &SyntaxNode) -> String {
    let children: Vec<String> = node
        .children_with_tokens()
        .filter(|child| !child.kind().is_trivia())
        .map(|child| match child {
            NodeOrToken::Token(token) if token.kind() == SyntaxKind::IDENT => {
                format!("'{}'", token.text())
            }
            child => child.kind().name().to_owned(),
        })
        .collect();
    format!("{} = {}", node.kind().name(), children.join(" "))
}

/// Runs a test that recurses once for each child of a node.
fn on_large_stack(test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(1 << 28)
        .spawn(test)
        .expect("a thread")
        .join()
        .expect("the test passes");
}

fn by_name(language: Language) -> BTreeMap<&'static str, &'static Node> {
    language
        .nodes()
        .iter()
        .map(|node| (node.name, node))
        .collect()
}

/// Compares every node of the error-free sources with the grammar, and what
/// its accessors return with the children of their slots.
fn check(language: Language) {
    let grammar = language.grammar();
    let nodes = by_name(language);
    let mut faults = BTreeSet::new();
    let mut filled_slots = BTreeSet::new();
    let mut used = BTreeSet::new();
    let snippets = language.snippets();
    for source in &snippets {
        if !(source.parse)(&source.text).1 {
            faults.insert(format!("a syntax error in {}", source.name));
        }
    }
    let fixtures = language.fixtures(&["diagnostics", "layers"]);
    for source in fixtures.iter().chain(&snippets) {
        let (root, is_ok) = (source.parse)(&source.text);
        if !is_ok {
            continue;
        }
        // The rules leave out what the parser keeps in an ERROR node for the
        // syntax analysis to report, such as a primitive type as a value.
        let is_error = |node: &SyntaxNode| node.kind() == SyntaxKind::ERROR;
        for node in root.descendants() {
            if is_error(&node) || node.children().any(|child| is_error(&child)) {
                continue;
            }
            let Some(name) = grammar.rule_of(node.kind()) else {
                faults.insert(format!(
                    "no rule: {} in {}",
                    node.kind().name(),
                    source.name
                ));
                continue;
            };
            let Some(filled) = grammar.assign(&node) else {
                faults.insert(format!("no match: {} in {}", shape(&node), source.name));
                continue;
            };
            filled_slots.extend(filled.iter().map(|filled| filled.rule));
            let accessors = nodes[name];
            for (method, slot, get) in accessors.children {
                let expected: Vec<&SyntaxNode> = filled
                    .iter()
                    .filter(|filled| filled.slot == *slot && filled.is_typed)
                    .map(|filled| &filled.child)
                    .collect();
                let found = get(&node);
                if !found.iter().eq(expected) {
                    faults.insert(format!("{name}::{method}: {}", shape(&node)));
                }
                if !found.is_empty() {
                    used.insert((name, *method));
                }
            }
            for (method, text, get) in accessors.tokens {
                let expected = node
                    .children_with_tokens()
                    .find(|child| is_token(child, text))
                    .and_then(NodeOrToken::into_token);
                let found = get(&node);
                if found.is_some() {
                    used.insert((name, *method));
                }
                if found != expected {
                    faults.insert(format!("{name}::{method}: {}", shape(&node)));
                }
            }
        }
    }
    for (owner, slot, rule) in grammar.slots() {
        if !filled_slots.contains(&rule) {
            faults.insert(format!("no source fills: {owner} {slot}"));
        }
    }
    for node in language.nodes() {
        let methods = node
            .children
            .iter()
            .map(|(method, ..)| method)
            .chain(node.tokens.iter().map(|(method, ..)| method));
        for method in methods {
            if !used.contains(&(node.name, *method)) {
                faults.insert(format!("always empty: {}::{method}", node.name));
            }
        }
    }
    let faults: Vec<String> = faults.into_iter().collect();
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

#[test]
fn java_accessors_return_the_children_of_their_slots() {
    on_large_stack(|| check(Language::Java));
}

#[test]
fn kotlin_accessors_return_the_children_of_their_slots() {
    on_large_stack(|| check(Language::Kotlin));
}

/// Reads every accessor of every node of a tree with an error in it: none
/// panics, and no two of them return the same child.
fn check_damaged(nodes: &BTreeMap<&str, &Node>, grammar: &TreeGrammar, root: &SyntaxNode) {
    for node in root.descendants() {
        let Some(accessors) = grammar.rule_of(node.kind()).map(|name| nodes[name]) else {
            continue;
        };
        let mut owners: BTreeMap<u32, &str> = BTreeMap::new();
        for (method, _, get) in accessors.children {
            for child in get(&node) {
                assert_eq!(child.parent().as_ref(), Some(&node), "{method}");
                // An empty node shares its range with others, never its index.
                let index = u32::try_from(child.index()).expect("an index");
                if let Some(owner) = owners.insert(index, method) {
                    panic!("{owner} and {method} return one child: {}", shape(&node));
                }
            }
        }
        for (_, _, get) in accessors.tokens {
            get(&node);
        }
    }
}

/// Calls `check` on each source with one token left out, and on each source up
/// to a token, for up to `places` tokens of a source.
fn for_each_damaged(sources: &[Source], places: usize, check: impl Fn(&SyntaxNode)) {
    for source in sources {
        let (root, _) = (source.parse)(&source.text);
        let tokens: Vec<_> = root
            .descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .filter(|token| !token.kind().is_trivia())
            .collect();
        for token in tokens.iter().step_by(tokens.len().div_ceil(places).max(1)) {
            let start = usize::from(token.text_range().start());
            let end = usize::from(token.text_range().end());
            let (before, after) = (&source.text[..start], &source.text[end..]);
            for text in [before.to_owned(), format!("{before}{after}")] {
                check(&(source.parse)(&text).0);
            }
        }
    }
}

/// Runs `check` on damaged forms of every snippet and every fixture.
fn for_each_damaged_tree(language: Language, check: impl Fn(&SyntaxNode)) {
    for_each_damaged(&language.snippets(), usize::MAX, &check);
    for_each_damaged(&language.fixtures(&["layers/cst"]), 8, &check);
}

#[test]
fn java_accessors_share_no_child_of_a_damaged_tree() {
    use vlie_parse_queries::ast::java::{
        AnnotatedDeclarations, Annotation, Block, CallExpr, Expr, ExprStmt, MethodDecl, RecordDecl,
        modifier_annotations,
    };

    let grammar = Language::Java.grammar();
    let nodes = by_name(Language::Java);
    for_each_damaged_tree(Language::Java, |root| {
        check_damaged(&nodes, &grammar, root);
        let mut declarations = AnnotatedDeclarations::default();
        for node in root.descendants() {
            modifier_annotations(&node).for_each(drop);
            if let Some(annotation) = Annotation::cast(node.clone()) {
                declarations.annotated_by(&annotation);
            }
            if let Some(record) = RecordDecl::cast(node.clone()) {
                record.components().for_each(drop);
            }
            if let Some(method) = MethodDecl::cast(node.clone()) {
                method.returns_void();
            }
            if let Some(call) = CallExpr::cast(node.clone()) {
                call.constructor_invocation_keyword();
            }
            if let Some(statement) = ExprStmt::cast(node.clone()) {
                statement.constructor_invocation();
            }
            if let Some(block) = Block::cast(node.clone()) {
                block.explicit_constructor_invocation();
            }
            if let Some(expr) = Expr::cast(node) {
                use java_make::ExpressionContext::*;
                for context in [
                    InfixLeft(SyntaxKind::PLUS),
                    InfixRight(SyntaxKind::PLUS),
                    Prefix(SyntaxKind::MINUS),
                    Cast,
                    Postfix,
                    Delimited,
                ] {
                    black_box(java_make::parenthesize_if_needed(&expr, context));
                }
            }
        }
    });
}

#[test]
fn kotlin_accessors_share_no_child_of_a_damaged_tree() {
    use vlie_parse_queries::ast::kotlin::KtExpr;

    let grammar = Language::Kotlin.grammar();
    let nodes = by_name(Language::Kotlin);
    for_each_damaged_tree(Language::Kotlin, |root| {
        check_damaged(&nodes, &grammar, root);
        for node in root.descendants() {
            match node.kind() {
                SyntaxKind::KT_LABELED_EXPR => {
                    black_box(labels::defined_label(&node));
                }
                SyntaxKind::KT_LABEL => {
                    black_box(labels::used_label(&node));
                }
                SyntaxKind::KT_JUMP_EXPR => {
                    black_box(labels::return_target(&node, "f"));
                }
                _ => {}
            }
            if let Some(expr) = KtExpr::cast(node) {
                use kotlin_make::ExpressionContext::*;
                for context in [
                    InfixLeft(SyntaxKind::PLUS),
                    InfixRight(SyntaxKind::PLUS),
                    Prefix(SyntaxKind::MINUS),
                    Postfix,
                    Delimited,
                ] {
                    black_box(kotlin_make::parenthesize_if_needed(&expr, context));
                }
                black_box(kotlin_make::call(&expr, None, None));
                let condition = kotlin_make::WhenCondition::Expression(&expr);
                black_box(kotlin_make::when_condition(condition));
            }
        }
    });
}
