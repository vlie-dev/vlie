// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Codegen: ungram → typed AST node wrappers.
//!
//! Reads the ungrammar files and produces for each:
//! - the typed AST: a struct per node kind (wrapping `SyntaxNode`), an enum per
//!   alternation of nodes, their `AstNode` implementations, and the accessor
//!   methods for children and tokens;
//! - the table of these accessors that the parser's tests read.

mod accessors;
mod emit;
mod naming;
mod table;
mod tokens;

use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use ungrammar::Grammar;

use emit::Ast;
use tokens::{Kinds, Language};

use vlie_xtask_core::workspace::workspace_root;

/// The hand-maintained `SyntaxKind` enum.
const SYNTAX_KINDS: &str = "crates/syntax/vlie-syntax-kind/src/syntax_kind/mod.rs";

/// Whether codegen writes its output or only compares it with the committed
/// files.
/// Whether code generation writes output files or verifies they are up to date.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Write each file whose content changed.
    Write,
    /// Write nothing, and fail naming each file that differs (REQ-9462).
    Check,
}

/// A grammar and the files it produces, relative to the workspace root.
struct Target {
    language: Language,
    /// The module of `vlie_parse_queries::ast` that holds the typed AST.
    module: &'static str,
    grammar: &'static str,
    ast: &'static str,
    table: &'static str,
}

const TARGETS: [Target; 2] = [
    Target {
        language: Language::Java,
        module: "java",
        grammar: "crates/syntax/vlie-parse-queries/src/grammar/java.ungram",
        ast: "crates/syntax/vlie-ast-java/src/generated.rs",
        table: "tests/crates/vlie-parser-tests/tests/it/ast_accessors/java.rs",
    },
    Target {
        language: Language::Kotlin,
        module: "kotlin",
        grammar: "crates/syntax/vlie-parse-queries/src/grammar/kotlin.ungram",
        ast: "crates/syntax/vlie-ast-kotlin/src/generated.rs",
        table: "tests/crates/vlie-parser-tests/tests/it/ast_accessors/kotlin.rs",
    },
];

/// The core codegen entry point.
/// Generates typed AST node wrappers from `.ungram` files or checks them.
pub fn run(mode: Mode) -> Result<()> {
    let workspace_root = workspace_root()?;
    let path = workspace_root.join(SYNTAX_KINDS);
    let kinds =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let kinds = Kinds::parse(&kinds);
    let mut stale = Vec::new();
    for target in &TARGETS {
        let grammar = read_grammar(&workspace_root, target.module, target.grammar)?;
        let ast = Ast::plan(&grammar, &kinds, target.language)
            .with_context(|| format!("planning the typed AST of {}", target.grammar))?;
        for (output_rel, output) in [
            (target.ast, ast.module(target.grammar)),
            (target.table, ast.table(target.grammar, target.module)),
        ] {
            let output = reformat(&workspace_root, &output)?;
            if !write_or_compare(&workspace_root.join(output_rel), &output, mode)? {
                stale.push(output_rel);
            }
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
        || path.starts_with("crates/syntax/vlie-syntax-kind/src/syntax_kind/")
        || path.starts_with("crates/tools/vlie-xtask-verify/src/codegen/")
        || TARGETS
            .iter()
            .any(|target| path == target.ast || path == target.table)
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
    let existing = match std::fs::read_to_string(output_path) {
        Ok(existing) => existing,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(error).with_context(|| format!("reading {}", output_path.display()));
        }
    };
    if existing == output {
        let _ = writeln!(std::io::stdout(), "  Up to date: {}", output_path.display());
        return Ok(true);
    }
    match mode {
        Mode::Check => {
            let _ = writeln!(
                std::io::stdout(),
                "  Out of date: {}",
                output_path.display()
            );
            Ok(false)
        }
        Mode::Write => {
            if let Some(parent) = output_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(output_path, output)
                .with_context(|| format!("writing {}", output_path.display()))?;
            let _ = writeln!(std::io::stdout(), "  Updated: {}", output_path.display());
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
        .context("rustfmt stdin is not piped")?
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
}
