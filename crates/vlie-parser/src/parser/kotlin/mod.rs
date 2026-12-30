// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin-specific parser utilities.

pub(crate) mod declarations;
pub(crate) mod driver;
pub(crate) mod expressions;
mod lists;
pub(crate) mod newlines;
pub(crate) mod statements;
pub(crate) mod stubs;
pub(crate) mod types;

#[cfg(test)]
mod tests {
    use vlie_common::SyntaxKind;

    use super::super::*;

    #[test]
    fn full_and_diet_preserve_declarations_after_unclosed_control_headers() {
        for (body, next) in [
            ("while (flag", "class Next"),
            ("while (flag", "fun next() { }"),
            ("for (x in list", "fun next() { }"),
            ("for (x", "private fun next() = 1"),
            ("do { } while (flag", "fun next() { }"),
            ("when (flag", "fun next() { }"),
        ] {
            let src = format!("fun broken() = {body}\n{next}\nfun last() {{ }}\n");
            let full = member_declarations(&src, ParseMode::Full);
            assert!(full.len() >= 3, "{src}: {full:?}");
            assert_eq!(member_declarations(&src, ParseMode::Diet), full, "{src}");
        }
    }

    #[test]
    fn full_and_diet_preserve_declarations_after_missing_operands() {
        for src in [
            "val a =\nfun b() {}\nval c =\nobject D {}\nval e = 1 +\nobject F {}\n",
            "val a = if (b)\nfun c() {}\nval d = if (e) 1 else\n@F fun g() {}\nval h = 1\n",
        ] {
            let full = member_declarations(src, ParseMode::Full);
            assert!(!full.is_empty(), "{src}");
            assert_eq!(member_declarations(src, ParseMode::Diet), full, "{src}");
        }
    }

    /// Kind and range of every declaration node the diet tree keeps: those reachable from
    /// the root through declarations and class bodies only, never through a body.
    fn member_declarations(src: &str, mode: ParseMode) -> Vec<(String, rowan::TextRange)> {
        let parse = parse_kotlin(src, mode);
        assert_eq!(parse.tree().syntax().text().to_string(), src);
        parse
            .tree()
            .syntax()
            .descendants()
            .filter(|n| format!("{:?}", n.kind()).ends_with("_DECL"))
            .filter(|n| {
                n.ancestors().skip(1).all(|a| {
                    matches!(
                        a.kind(),
                        SyntaxKind::KT_SOURCE_FILE
                            | SyntaxKind::KT_CLASS_DECL
                            | SyntaxKind::KT_CLASS_BODY
                            | SyntaxKind::KT_OBJECT_DECL
                    )
                })
            })
            .map(|n| (format!("{:?}", n.kind()), n.text_range()))
            .collect()
    }
}
