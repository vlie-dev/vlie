// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Label targets follow the nesting of labeled statements and expressions.

use rowan::{TextRange, TextSize};
use vlie_common::SyntaxKind;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::Db;

use crate::document::SyntaxDocument;
use crate::navigation::identifier_at;

/// The declaration and every jump bound to the label at `offset` (REQ-9851).
pub fn linked_label_ranges(
    db: &dyn Db,
    document: &SyntaxDocument,
    offset: TextSize,
) -> Vec<TextRange> {
    let root = document.root(db);
    if offset > root.text_range().end() {
        return Vec::new();
    }
    let Some(token) = identifier_at(&root, offset) else {
        return Vec::new();
    };
    let Some(target) = label_target(&token) else {
        return script_label_ranges(&root, &token);
    };
    target
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT && t.text() == token.text())
        .filter(|t| label_target(t).as_ref() == Some(&target))
        .map(|t| t.text_range())
        .collect()
}

/// The declaration and uses of the label `token` names among the top-level
/// statements of a Kotlin script, which the parser keeps as flat tokens in
/// recovery nodes. A declaration `name@` scopes over the braces of the loop
/// or lambda that follows it (or the rest of its line without braces), and a
/// `break@`, `continue@`, `return@` or `this@` use binds to the innermost
/// declaration of its name whose scope holds it.
fn script_label_ranges(root: &SyntaxNode, token: &SyntaxToken) -> Vec<TextRange> {
    use SyntaxKind::*;
    let top_level = |t: &SyntaxToken| {
        t.parent()
            .is_some_and(|p| p.kind() == ERROR && p.parent().as_ref() == Some(root))
    };
    if !top_level(token) {
        return Vec::new();
    }
    let tokens: Vec<SyntaxToken> = root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| top_level(t) && !t.kind().is_trivia())
        .collect();
    let name = token.text();
    let is_use = |i: usize| {
        i >= 2
            && tokens[i - 1].kind() == AT
            && matches!(
                tokens[i - 2].kind(),
                KT_BREAK_KW | KT_CONTINUE_KW | KT_RETURN_KW | KT_THIS_KW
            )
    };
    // Each declaration with the offset where its scope ends.
    let mut scopes: Vec<(usize, TextSize)> = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if t.kind() != IDENT || t.text() != name || is_use(i) {
            continue;
        }
        if tokens.get(i + 1).map(|n| n.kind()) != Some(AT)
            || i.checked_sub(1).is_some_and(|p| tokens[p].kind() == AT)
        {
            continue;
        }
        let (mut parens, mut depth, mut end) = (0usize, 0usize, None);
        for next in &tokens[i + 2..] {
            match next.kind() {
                L_PAREN => parens += 1,
                R_PAREN => parens = parens.saturating_sub(1),
                L_BRACE if parens == 0 => depth += 1,
                R_BRACE if parens == 0 && depth > 0 => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(next.text_range().end());
                        break;
                    }
                }
                _ => {}
            }
        }
        scopes.push((i, end.unwrap_or_else(|| root.text_range().end())));
    }
    let binding = |at: usize| {
        let offset = tokens[at].text_range().start();
        scopes
            .iter()
            .rev()
            .find(|&&(decl, end)| decl < at && offset < end)
            .map(|&(decl, _)| decl)
    };
    let own = tokens.iter().position(|t| t == token);
    let Some(own) = own else {
        return Vec::new();
    };
    let target = if is_use(own) {
        binding(own)
    } else {
        scopes.iter().find(|&&(decl, _)| decl == own).map(|s| s.0)
    };
    let Some(target) = target else {
        return Vec::new();
    };
    tokens
        .iter()
        .enumerate()
        .filter(|&(i, t)| {
            t.kind() == IDENT
                && t.text() == name
                && (i == target || (is_use(i) && binding(i) == Some(target)))
        })
        .map(|(_, t)| t.text_range())
        .collect()
}

fn label_name(node: &SyntaxNode) -> Option<SyntaxToken> {
    use SyntaxKind::*;
    let wrapper = node
        .children()
        .find(|c| matches!(c.kind(), NAME | NAME_REF | KT_NAME | KT_NAME_REF));
    wrapper
        .as_ref()
        .unwrap_or(node)
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|token| token.kind() == IDENT)
}

/// Like the syntax validators, bind to the closest enclosing declaration.
/// No function is needed to start the search, so initializers and accessors
/// obey the same rule as methods; top-level script statements, which the
/// parser keeps as flat recovery tokens, bind in `script_label_ranges`.
fn label_target(token: &SyntaxToken) -> Option<SyntaxNode> {
    use SyntaxKind::*;
    let mut node = token.parent()?;
    if matches!(node.kind(), NAME | NAME_REF | KT_NAME | KT_NAME_REF) {
        node = node.parent()?;
    }
    if !matches!(
        node.kind(),
        LABELED_STMT | KT_LABELED_EXPR | BREAK_STMT | CONTINUE_STMT | KT_LABEL | KT_THIS_EXPR
    ) || label_name(&node).as_ref() != Some(token)
    {
        return None;
    }
    // `this@label` names the receiver of a labeled lambda and may reach it
    // across any function or class boundary in between; a `this@` without a
    // labeled lambda around it names a class or an extension receiver, which
    // carries no label declaration to link.
    let reaches_across = node.kind() == KT_THIS_EXPR;
    for ancestor in node.ancestors() {
        match ancestor.kind() {
            LABELED_STMT | KT_LABELED_EXPR
                if label_name(&ancestor).is_some_and(|t| t.text() == token.text()) =>
            {
                return Some(ancestor);
            }
            _ if reaches_across => {}
            METHOD_DECL
            | CONSTRUCTOR_DECL
            | LAMBDA_EXPR
            | CLASS_BODY
            | ENUM_BODY
            | KT_CLASS_BODY
            | KT_FUN_DECL
            | KT_ANONYMOUS_FUN_EXPR
            | KT_GETTER
            | KT_SETTER
            | KT_SECONDARY_CONSTRUCTOR
            | KT_INIT_BLOCK => return None,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    fn at(text: &str, needle: &str) -> usize {
        text.find(needle).unwrap()
    }

    use vlie_common::Language;

    fn java(text: &str) -> (TestDb, SyntaxDocument) {
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_java(text).0);
        (db, file)
    }

    fn kotlin(name: &str, text: &str) -> (TestDb, SyntaxDocument) {
        let mut db = TestDb::new();
        let language = if name.ends_with(".kts") {
            Language::KotlinScript
        } else {
            Language::Kotlin
        };
        let file = SyntaxDocument::File(db.add_file_at(name, text, language).0);
        (db, file)
    }

    /// The linked ranges at the first occurrence of `needle`, as the start
    /// offsets of each.
    fn linked(db: &TestDb, file: &SyntaxDocument, text: &str, needle: &str) -> Vec<usize> {
        linked_label_ranges(db.db(), file, TextSize::from(at(text, needle) as u32))
            .into_iter()
            .map(|r| usize::from(r.start()))
            .collect()
    }

    /// REQ-9851: a value named like the label is not a use of the label, and
    /// sequential same-named Java labels stay apart.
    #[test]
    fn labels_ignore_same_named_values_and_separate_siblings() {
        let text = "fun f(x: Int) { x@ run { return@x x } }";
        let (db, file) = kotlin("A.kt", text);
        assert_eq!(
            linked(&db, &file, text, "x@"),
            [at(text, "x@"), at(text, "x x")]
        );
        let text = "class A { void f() { a: for (;;) { break a; } a: for (;;) { continue a; } } }";
        let (db, file) = java(text);
        assert_eq!(
            linked(&db, &file, text, "a:"),
            [at(text, "a:"), at(text, "a; }")]
        );
    }

    /// REQ-9851: `this@label` is a use of the labeled lambda, across the
    /// functions between them; a class receiver is not.
    #[test]
    fn this_with_a_label_links_to_its_lambda() {
        let text = "fun f() { with(1) w@{ fun g() = this@w.toString(); return@w } }";
        let (db, file) = kotlin("A.kt", text);
        let found = linked(&db, &file, text, "w@");
        assert_eq!(
            found,
            [at(text, "w@"), at(text, "w.toString"), at(text, "w }")]
        );
        assert_eq!(linked(&db, &file, text, "w.toString"), found);
        let text = "class C { fun f() = this@C }";
        let (db, file) = kotlin("A.kt", text);
        assert!(linked(&db, &file, text, "C }").is_empty());
    }

    /// REQ-9851: nested Kotlin labels of one name bind to the innermost.
    #[test]
    fn shadowed_kotlin_labels_bind_to_the_innermost() {
        let text = "fun f() { a@ while (true) { a@ while (true) { break@a }; break@a } }";
        let (db, file) = kotlin("A.kt", text);
        let inner = at(text, "a@ while (true) { break");
        let jump = at(text, "a }; break");
        assert_eq!(linked(&db, &file, text, "a }; break"), [inner, jump]);
        let outer = at(text, "a@");
        assert_eq!(linked(&db, &file, text, "a@"), [outer, at(text, "a } }")]);
    }

    /// REQ-9851: property accessors, anonymous functions and init blocks
    /// are their own label scopes.
    #[test]
    fn kotlin_accessors_and_anonymous_functions_bind_their_own_jumps() {
        let text = "class A {\n  val p: Int get() { a@ while (true) { break@a }; return 1 }\n  fun f() = fun() { a@ while (true) { continue@a } }\n}";
        let (db, file) = kotlin("A.kt", text);
        for needle in ["a@ while (true) { break", "a@ while (true) { continue"] {
            let found = linked(&db, &file, text, needle);
            assert_eq!(found.len(), 2, "{needle}: {found:?}");
            assert_eq!(found[0], at(text, needle));
        }
    }

    /// REQ-9851: a Java compact constructor is a label scope.
    #[test]
    fn compact_constructors_bind_their_own_jumps() {
        let text = "record R(int x) { R { a: { if (x > 0) break a; } } }";
        let (db, file) = java(text);
        assert_eq!(
            linked(&db, &file, text, "a:"),
            [at(text, "a:"), at(text, "a; }")]
        );
    }

    /// REQ-9851: top-level script statements, which the parser keeps as
    /// recovery tokens, bind labels by their braces.
    #[test]
    fn script_labels_bind_at_the_top_level() {
        let text = "a@ while (true) { break@a }\na@ for (i in 1..2) { continue@a }\nval a = 1\n";
        let (db, file) = kotlin("s.kts", text);
        let first = at(text, "a@");
        let jump = at(text, "a }\n");
        assert_eq!(linked(&db, &file, text, "a@"), [first, jump]);
        assert_eq!(linked(&db, &file, text, "a }\n"), [first, jump]);
        assert_eq!(
            linked(&db, &file, text, "a@ for"),
            [
                at(text, "a@ for"),
                at(text, "continue@a") + "continue@".len()
            ]
        );
        assert!(linked(&db, &file, text, "a = 1").is_empty());
    }
}
