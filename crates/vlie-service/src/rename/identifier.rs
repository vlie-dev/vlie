// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::Language;

const JAVA_KEYWORDS: &[&str] = &[
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "void",
    "volatile",
    "while",
    "true",
    "false",
    "null",
    "_",
];

/// `name` in the backticks Kotlin needs around a name that isn't an
/// identifier by itself, such as a keyword or a test's sentence. `None` when
/// it needs none, or holds a character that backticks don't allow either.
pub(crate) fn kotlin_quoted(name: &str) -> Option<String> {
    let quotable = !name.is_empty()
        && !name.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '`' | '.' | ';' | ':' | '\\' | '/' | '[' | ']' | '<' | '>'
                )
        });
    (quotable && !is_unquoted_identifier(name, Language::Kotlin)).then(|| format!("`{name}`"))
}

/// Whether a declaration of `language` can take the name `name`: an
/// identifier of the language, or in Kotlin any name backticks can write.
pub fn is_identifier(name: &str, language: Language) -> bool {
    is_unquoted_identifier(name, language)
        || language != Language::Java && kotlin_quoted(name).is_some()
}

/// Whether `name` is an identifier `language` accepts as it stands.
fn is_unquoted_identifier(name: &str, language: Language) -> bool {
    if language.is_kotlin() {
        // The lexer owns the ordinary identifier and hard keyword rules.
        // Underscore-only names require escaping in Kotlin declarations.
        if name.contains('`') || name.chars().all(|c| c == '_') {
            return false;
        }
        let lexed = vlie_parser::lexer::kotlin::token_stream(name);
        return lexed.tokens.len() == 1
            && lexed.tokens[0].kind == vlie_common::SyntaxKind::IDENT
            && lexed.diagnostics.is_empty();
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let starts =
        first.is_alphabetic() || first == '_' || (first == '$' && language == Language::Java);
    let rest =
        chars.all(|c| c.is_alphanumeric() || c == '_' || (c == '$' && language == Language::Java));
    starts && rest && !JAVA_KEYWORDS.contains(&name)
}
