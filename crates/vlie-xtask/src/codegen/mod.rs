// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Codegen: ungram → typed AST node wrappers.
//!
//! Reads the ungrammar DSL files and produces Rust source code with:
//! - One struct per node kind (wrapping `SyntaxNode`)
//! - `AstNode` trait impls (cast by `SyntaxKind`)
//! - Enum types for alternation nodes
//! - Accessor methods for children

mod accessors;
mod emit;

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context, Result};
use ungrammar::Grammar;

use emit::generate;

use crate::workspace::workspace_root;

/// The hand-maintained `SyntaxKind` enum.
const SYNTAX_KINDS: &str = "crates/vlie-common/src/syntax_kind/mod.rs";

/// Parse `(lexeme, kind_name, value)` entries from `SyntaxKind` source text.
/// A kind has a lexeme when its doc comment is only that, such as
/// ``/// `class` `` above `CLASS_KW = 0x0408,`.
fn parse_token_map(src: &str) -> Vec<(String, String, u32)> {
    let mut out = Vec::new();
    let mut pending: Option<String> = None;
    for line in src.lines() {
        let t = line.trim_start();
        if let Some(doc) = t.strip_prefix("///") {
            // Only a doc line that is *exactly* a single backtick-quoted lexeme —
            // e.g. ``/// `class` `` — names a token. Prose docs that merely mention
            // a lexeme (``/// Template entry end (`}` ...)``) must NOT be treated as
            // token docs, or `}` would resolve to TEMPLATE_ENTRY_END instead of
            // R_BRACE. A non-lexeme doc line clears any stale pending lexeme.
            let d = doc.trim();
            pending = d
                .strip_prefix('`')
                .and_then(|r| r.strip_suffix('`'))
                .filter(|inner| !inner.is_empty() && !inner.contains('`'))
                .map(str::to_string);
            continue;
        }
        if let Some((name, rest)) = t.split_once(" = 0x")
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            let hex: String = rest
                .trim_end()
                .trim_end_matches(',')
                .chars()
                .take_while(|c| c.is_ascii_hexdigit())
                .collect();
            if let (Some(lex), Ok(val)) = (pending.take(), u32::from_str_radix(&hex, 16)) {
                out.push((lex, name.to_string(), val));
            }
            continue;
        }
        if !t.is_empty() {
            pending = None;
        }
    }
    out
}

/// Resolve an ungram token lexeme to the language-appropriate `SyntaxKind` name.
///
/// Keywords are language-scoped (Java `0x0400`, Kotlin `0x0500`); delimiters and
/// operators (`< 0x0400`) are shared. Other-language tokens are never selected.
fn token_kind_for<'a>(
    map: &'a [(String, String, u32)],
    lexeme: &str,
    is_kotlin: bool,
) -> Option<&'a str> {
    match lexeme {
        "ident" => return Some("IDENT"),
        "literal" | "string_content" => return None,
        _ => {}
    }
    let mut best: Option<(&str, u8)> = None;
    for (lex, name, val) in map {
        if lex != lexeme
            || name.starts_with("SC_")
            || name.starts_with("GR_")
            || name.starts_with("CLJ_")
            || (0x0280..0x02A0).contains(val) // Clojure reader macros
            || *val >= 0x0600
        {
            continue;
        }
        let is_kt_kw = (0x0500..0x0600).contains(val);
        let is_java_kw = (0x0400..0x0500).contains(val);
        let prio = match (is_kotlin, is_kt_kw, is_java_kw) {
            (true, true, _) | (false, _, true) => 2, // own-language keyword
            (true, _, true) | (false, true, _) => 0, // other-language keyword — skip
            _ => 1,                                  // shared delimiter/operator
        };
        if prio == 0 {
            continue;
        }
        if best.map(|(_, p)| prio > p).unwrap_or(true) {
            best = Some((name.as_str(), prio));
        }
    }
    best.map(|(n, _)| n)
}

/// Whether codegen writes its output or only compares it with the committed
/// files.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Write each file whose content changed.
    Write,
    /// Write nothing, and fail naming each file that differs (REQ-9462).
    Check,
}

/// Each grammar and the generated file it produces, relative to the workspace
/// root.
const TARGETS: [(&str, &str, &str); 2] = [
    (
        "java",
        "crates/vlie-parser/src/grammar/java.ungram",
        "crates/vlie-parser/src/ast/java/generated.rs",
    ),
    (
        "kotlin",
        "crates/vlie-parser/src/grammar/kotlin.ungram",
        "crates/vlie-parser/src/ast/kotlin/generated.rs",
    ),
];

/// The core codegen entry point.
pub(crate) fn run(mode: Mode) -> Result<()> {
    let workspace_root = workspace_root()?;
    let path = workspace_root.join(SYNTAX_KINDS);
    let kinds =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let declared = parse_declared_kinds(&kinds);
    let tokens = parse_token_map(&kinds);
    let mut stale = Vec::new();
    for (language, ungram_rel, output_rel) in TARGETS {
        let grammar = read_grammar(&workspace_root, language, ungram_rel)?;
        let is_kotlin = language == "kotlin";
        let output = generate(&grammar, ungram_rel, &declared, &tokens, is_kotlin)?;
        let output = reformat(&workspace_root, &output)?;
        if !write_or_compare(&workspace_root.join(output_rel), &output, mode)? {
            stale.push(output_rel);
        }
    }
    if !stale.is_empty() {
        anyhow::bail!(
            "generated files are out of date: {}; run `cargo xtask codegen`",
            stale.join(", ")
        );
    }
    Ok(())
}

/// Whether a change to `path`, relative to the workspace root, can make a
/// committed file differ from a fresh run.
pub(crate) fn depends_on(path: &str) -> bool {
    path.ends_with(".ungram")
        || path.starts_with("crates/vlie-common/src/syntax_kind/")
        || path.starts_with("crates/vlie-xtask/src/codegen/")
        || TARGETS.iter().any(|&(_, _, output)| path == output)
}

fn read_grammar(workspace_root: &Path, language: &str, ungram_rel: &str) -> Result<Grammar> {
    let path = workspace_root.join(ungram_rel);
    std::fs::read_to_string(&path)
        .with_context(|| format!("reading {}", path.display()))?
        .parse()
        .map_err(|e| anyhow::anyhow!("parsing {language}.ungram: {e}"))
}

/// Returns whether the committed file `output_path` already held `output`; in
/// [`Mode::Write`] a mismatch is written and counts as a match.
fn write_or_compare(output_path: &Path, output: &str, mode: Mode) -> Result<bool> {
    let existing = std::fs::read_to_string(output_path).unwrap_or_default();
    if existing == output {
        println!("  Up to date: {}", output_path.display());
        return Ok(true);
    }
    match mode {
        Mode::Check => {
            println!("  Out of date: {}", output_path.display());
            Ok(false)
        }
        Mode::Write => {
            if let Some(parent) = output_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(output_path, output)
                .with_context(|| format!("writing {}", output_path.display()))?;
            println!("  Updated: {}", output_path.display());
            Ok(true)
        }
    }
}

/// Format generated Rust source through `rustfmt` so the checked-in output is
/// fmt-clean and the change-detection above stays meaningful (an unformatted
/// template would otherwise always differ from the fmt-clean file on disk).
fn reformat(workspace_root: &Path, source: &str) -> Result<String> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let mut child = Command::new("rustfmt")
        .args(["--edition", "2024", "--emit", "stdout"])
        // Its toolchain and its configuration are those of this directory.
        .current_dir(workspace_root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("spawning rustfmt to format generated source")?;

    let written = child
        .stdin
        .take()
        .expect("rustfmt stdin is piped")
        .write_all(source.as_bytes());

    // A rustfmt that fails before it reads the source breaks the pipe, and its
    // own message says why.
    let out = child
        .wait_with_output()
        .context("waiting for rustfmt to finish")?;
    if !out.status.success() {
        anyhow::bail!(
            "rustfmt failed to format generated source: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    written.context("writing generated source to rustfmt stdin")?;
    String::from_utf8(out.stdout).context("rustfmt produced non-UTF-8 output")
}

/// Collect every variant name the `SyntaxKind` source text declares (e.g.
/// `TYPE_ARG`, `CLASS_DECL`). Used to tell a real wrapper node (which has its
/// own kind and is produced by the parser) apart from a pure grouping
/// alternation like `Expr`/`Stmt` (which has no kind and is never produced).
fn parse_declared_kinds(src: &str) -> BTreeSet<String> {
    let mut kinds = BTreeSet::new();
    for line in src.lines() {
        // Match `    NAME = 0x....,` enum-variant declarations.
        let trimmed = line.trim_start();
        if let Some((name, rest)) = trimmed.split_once(" = 0x")
            && rest
                .trim_end()
                .trim_end_matches(',')
                .starts_with(|c: char| c.is_ascii_hexdigit())
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            kinds.insert(name.to_string());
        }
    }
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-9462: the committed typed AST matches a fresh run on the current
    /// grammars, so a grammar edit can't land without its regeneration.
    #[test]
    fn generated_ast_is_up_to_date() {
        if let Err(e) = run(Mode::Check) {
            panic!("{e:#}");
        }
    }

    #[test]
    fn a_rejected_source_gives_the_message_of_rustfmt() {
        let root = workspace_root().expect("workspace root");
        let error = reformat(&root, "fn (")
            .expect_err("no Rust source")
            .to_string();
        assert!(error.contains("rustfmt failed to format"), "{error}");
        assert!(error.contains("<stdin>:1:5"), "{error}");
    }

    /// `rustfmt` reads the configuration nearest to the directory it runs in,
    /// so the output would depend on where codegen was started.
    #[test]
    fn the_checkout_formats_the_output_not_the_callers_directory() {
        let checkout = tempfile::tempdir().expect("a scratch directory");
        let root = workspace_root().expect("workspace root");
        let toolchain = "rust-toolchain.toml";
        std::fs::copy(root.join(toolchain), checkout.path().join(toolchain)).expect("a toolchain");
        std::fs::write(checkout.path().join("rustfmt.toml"), "hard_tabs = true\n")
            .expect("a configuration");
        let formatted = reformat(checkout.path(), "fn f() { g() }").expect("formatted source");
        assert_eq!(formatted, "fn f() {\n\tg()\n}\n");
    }

    // ── Token map: prose doc lines must not steal a lexeme (C1) ───────────

    #[test]
    fn parse_token_map_ignores_prose_doc_lines() {
        // A prose doc line mentioning `}` must NOT bind `}` to TEMPLATE_ENTRY_END;
        // only the bare-lexeme doc above R_BRACE may. Otherwise every `}` accessor
        // resolves to a kind a real brace never carries and returns None.
        let src = "\
    /// Template entry end (`}` closing a `${`).
    TEMPLATE_ENTRY_END = 0x0112,
    /// `}`
    R_BRACE = 0x0206,
    /// `class`
    CLASS_KW = 0x0408,
";
        let map = parse_token_map(src);
        let brace: Vec<_> = map.iter().filter(|(lex, ..)| lex == "}").collect();
        assert_eq!(brace.len(), 1, "exactly one kind owns `}}`");
        assert_eq!(brace[0].1, "R_BRACE");
        assert!(
            !map.iter().any(|(_, name, _)| name == "TEMPLATE_ENTRY_END"),
            "prose-documented kind gets no lexeme"
        );
        assert!(map.iter().any(|(l, n, _)| l == "class" && n == "CLASS_KW"));
    }

    #[test]
    fn token_kind_for_is_language_scoped() {
        let map = parse_token_map(
            "\
    /// `}`
    R_BRACE = 0x0206,
    /// `object`
    KT_OBJECT_KW = 0x0511,
    /// `class`
    CLASS_KW = 0x0408,
",
        );
        // Shared delimiter resolves for both languages.
        assert_eq!(token_kind_for(&map, "}", false), Some("R_BRACE"));
        assert_eq!(token_kind_for(&map, "}", true), Some("R_BRACE"));
        // A Java keyword is invisible to Kotlin and vice-versa.
        assert_eq!(token_kind_for(&map, "class", false), Some("CLASS_KW"));
        assert_eq!(token_kind_for(&map, "object", false), None);
        assert_eq!(token_kind_for(&map, "object", true), Some("KT_OBJECT_KW"));
    }
}
