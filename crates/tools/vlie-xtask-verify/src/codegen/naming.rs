// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the names of a grammar turn into the names of kinds, methods and
//! traits.

/// The name of the `SyntaxKind` a node name stands for: `ClassDecl` is
/// `CLASS_DECL`.
pub(super) fn node_to_kind(name: &str) -> String {
    to_snake(name).to_ascii_uppercase()
}

/// Convert a PascalCase node name to a snake_case accessor stem.
pub(super) fn to_snake(name: &str) -> String {
    let mut result = String::new();
    for (i, ch) in name.chars().enumerate() {
        if ch.is_uppercase() && i > 0 {
            result.push('_');
        }
        result.push(ch.to_ascii_lowercase());
    }
    result
}

/// Convert a snake_case stem to PascalCase (for `Has<Child>` trait names).
pub(super) fn pascal(snake: &str) -> String {
    let mut out = String::new();
    for part in snake.split('_') {
        let mut chars = part.chars();
        if let Some(c) = chars.next() {
            out.push(c.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
}

/// The accessor of a slot named `slot` (a label or a node type), which holds
/// many children or at most one.
pub(super) fn child_method(slot: &str, many: bool) -> String {
    let snake = to_snake(slot);
    let stem = strip_lang_prefix(&snake);
    if many {
        sanitize_method(&pluralize(stem))
    } else {
        sanitize_method(stem)
    }
}

/// Method name for a token accessor: `KT_VAL_KW`/`CLASS_KW` → `val_token` /
/// `class_token`; `STAR`/`IDENT` → `star_token` / `ident_token`.
pub(super) fn token_method(kind_name: &str) -> String {
    let base = match kind_name.strip_suffix("_KW") {
        Some(stem) => stem.strip_prefix("KT_").unwrap_or(stem),
        None => kind_name,
    };
    format!("{}_token", base.to_ascii_lowercase())
}

/// Method name for the accessor of a word that is an identifier token:
/// `record` → `record_token`.
pub(super) fn word_method(word: &str) -> String {
    match word {
        "_" => "underscore_token".to_owned(),
        _ => format!("{word}_token"),
    }
}

/// Make a Rust-legal method name from a label/stem, avoiding the strict and the
/// reserved keywords of the Rust 2024 edition. A weak one, such as `union`, is a
/// legal name.
fn sanitize_method(name: &str) -> String {
    match name {
        // `type` is escaped to `type_` (not `ty`) so the singular and the plural
        // `types()` share one stem — a consistent, predictable public API.
        "abstract" | "as" | "async" | "await" | "become" | "box" | "break" | "const"
        | "continue" | "crate" | "do" | "dyn" | "else" | "enum" | "extern" | "false" | "final"
        | "fn" | "for" | "gen" | "if" | "impl" | "in" | "let" | "loop" | "macro" | "match"
        | "mod" | "move" | "mut" | "override" | "priv" | "pub" | "ref" | "return" | "self"
        | "static" | "struct" | "super" | "trait" | "true" | "try" | "type" | "typeof"
        | "unsafe" | "unsized" | "use" | "virtual" | "where" | "while" | "yield" => {
            format!("{name}_")
        }
        _ => name.to_string(),
    }
}

/// Naive English pluralization, good enough for snake_case node stems.
fn pluralize(stem: &str) -> String {
    // consonant + `y` -> `ies` (entry -> entries); vowel + `y` keeps `y` (key -> keys).
    if let Some(prefix) = stem.strip_suffix('y')
        && prefix.chars().last().is_some_and(|c| !"aeiou".contains(c))
    {
        return format!("{prefix}ies");
    }
    // sibilants take `es` (class -> classes, box -> boxes, branch -> branches).
    if stem.ends_with('s')
        || stem.ends_with('x')
        || stem.ends_with('z')
        || stem.ends_with("ch")
        || stem.ends_with("sh")
    {
        return format!("{stem}es");
    }
    format!("{stem}s")
}

/// Strip a leading language prefix from an accessor stem so method names read
/// cleanly (`KtClassDecl::name()`, not `kt_name()`). The node *type* keeps its
/// prefix (`Option<KtName>`); only the method name is shortened.
fn strip_lang_prefix(stem: &str) -> &str {
    stem.strip_prefix("kt_").unwrap_or(stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pluralize_regular_and_irregular() {
        assert_eq!(pluralize("item"), "items");
        assert_eq!(pluralize("expr"), "exprs");
        // consonant + y -> ies (regression: was `entrys`).
        assert_eq!(pluralize("entry"), "entries");
        assert_eq!(pluralize("when_entry"), "when_entries");
        // vowel + y keeps y.
        assert_eq!(pluralize("key"), "keys");
        // sibilants take -es.
        assert_eq!(pluralize("class"), "classes");
        assert_eq!(pluralize("box"), "boxes");
        assert_eq!(pluralize("branch"), "branches");
        assert_eq!(pluralize("dish"), "dishes");
    }

    #[test]
    fn to_snake_and_pascal_round_trip() {
        assert_eq!(to_snake("ClassDecl"), "class_decl");
        assert_eq!(to_snake("KtWhenExpr"), "kt_when_expr");
        assert_eq!(pascal("class_decl"), "ClassDecl");
        assert_eq!(pascal("kt_when_expr"), "KtWhenExpr");
        assert_eq!(node_to_kind("KtWhenExpr"), "KT_WHEN_EXPR");
    }

    #[test]
    fn sanitize_method_renames_keywords() {
        assert_eq!(sanitize_method("type"), "type_");
        assert_eq!(sanitize_method("loop"), "loop_");
        assert_eq!(sanitize_method("body"), "body");
    }

    #[test]
    fn a_method_name_is_no_keyword_of_the_edition() {
        // Every strict and reserved keyword of Rust 2024 in lower case.
        const KEYWORDS: &str = "abstract as async await become box break const continue crate do \
            dyn else enum extern false final fn for gen if impl in let loop macro match mod move \
            mut override priv pub ref return self static struct super trait true try type typeof \
            unsafe unsized use virtual where while yield";
        let root = vlie_xtask_core::workspace::workspace_root().expect("workspace root");
        let method = |name: &str| format!("fn {name}(&self) {{}}\n");
        for keyword in KEYWORDS.split_whitespace() {
            assert_eq!(child_method(keyword, false), format!("{keyword}_"));
            // The compiler's parser refuses the word itself.
            assert!(
                super::super::reformat(&root, &method(keyword)).is_err(),
                "{keyword}"
            );
        }
        let methods: String = KEYWORDS
            .split_whitespace()
            .map(|keyword| method(&child_method(keyword, false)))
            .collect();
        let source = format!("impl N {{\n{methods}}}\n");
        super::super::reformat(&root, &source).expect("legal names");
        assert_eq!(child_method("union", false), "union");
    }

    #[test]
    fn strip_lang_prefix_only_strips_kt() {
        assert_eq!(strip_lang_prefix("kt_name"), "name");
        assert_eq!(strip_lang_prefix("name"), "name");
        assert_eq!(strip_lang_prefix("kotlin"), "kotlin");
    }

    #[test]
    fn child_method_reads_a_label_as_a_type() {
        assert_eq!(child_method("KtTypeArg", false), "type_arg");
        assert_eq!(child_method("then_branch", false), "then_branch");
        assert_eq!(child_method("type", false), "type_");
        assert_eq!(child_method("type", true), "types");
    }

    #[test]
    fn token_method_drops_kw_and_kt() {
        assert_eq!(token_method("CLASS_KW"), "class_token");
        assert_eq!(token_method("KT_VAL_KW"), "val_token");
        assert_eq!(token_method("STAR"), "star_token");
        assert_eq!(token_method("IDENT"), "ident_token");
        assert_eq!(word_method("record"), "record_token");
        assert_eq!(word_method("_"), "underscore_token");
    }
}
