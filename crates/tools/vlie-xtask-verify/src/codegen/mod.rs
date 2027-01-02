// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Codegen: ungram → typed AST node wrappers.
//!
//! Reads the ungrammar files and produces for each:
//! - the typed AST: a struct per node kind (wrapping `SyntaxNode`), an enum per
//!   alternation of nodes, their `AstNode` implementations, and the accessor
//!   methods for children and tokens;
//! - the table of these accessors that the parser's tests read.

pub mod accessors;
pub mod emit;
mod formatter;
pub mod naming;
mod table;
pub mod tokens;

use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use ungrammar::Grammar;

use emit::Ast;
pub use formatter::{FormatterOutput, reformat, reformat_with};
use tokens::{Kinds, Language};

use vlie_xtask_core::filesystem::{OsFiles, effects::FileSystem};
use vlie_xtask_core::workspace::workspace_root;

/// The hand-maintained `SyntaxKind` enum.
const SYNTAX_KINDS: &str = "crates/syntax/vlie-syntax-kind/src/syntax_kind/mod.rs";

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

/// Generates typed AST node wrappers from `.ungram` files or checks them.
///
/// # Errors
/// Reports a missing workspace, invalid grammar, failed formatter or stale output.
pub fn run(mode: Mode) -> Result<()> {
    let root = workspace_root()?;
    generate(&root, &mut OsFiles, mode, |source| reformat(&root, source))
}

/// Generates the typed AST and its accessor table using a filesystem and a
/// formatting boundary. All sources are rendered and formatted before updating
/// any generated file, so an invalid grammar or formatter refusal leaves them
/// intact.
///
/// # Errors
/// Refuses unreadable or invalid grammar data, formatting or filesystem
/// failures, and stale generated files in check mode.
pub fn generate(
    root: &Path,
    fs: &mut impl FileSystem,
    mode: Mode,
    mut format: impl FnMut(&str) -> Result<String>,
) -> Result<()> {
    let path = root.join(SYNTAX_KINDS);
    let kinds = fs
        .read_text(&path)
        .with_context(|| format!("reading {}", path.display()))?;
    let kinds = Kinds::parse(&kinds);
    let mut generated = Vec::new();
    for target in &TARGETS {
        let grammar = read_grammar(root, target.module, target.grammar, fs)?;
        let ast = Ast::plan(&grammar, &kinds, target.language)
            .with_context(|| format!("planning the typed AST of {}", target.grammar))?;
        let sources = ast.sources(target.grammar, target.module);
        for (output_rel, output) in [(target.ast, sources.ast), (target.table, sources.table)] {
            generated.push((output_rel, format(&output)?));
        }
    }
    let mut stale = Vec::new();
    for (output_rel, output) in generated {
        if !write_or_compare(&root.join(output_rel), &output, mode, fs)? {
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
        || path.starts_with("crates/syntax/vlie-syntax-kind/src/syntax_kind/")
        || path.starts_with("crates/tools/vlie-xtask-verify/src/codegen/")
        || TARGETS
            .iter()
            .any(|target| path == target.ast || path == target.table)
}

fn read_grammar(
    workspace_root: &Path,
    language: &str,
    ungram_rel: &str,
    fs: &impl FileSystem,
) -> Result<Grammar> {
    let path = workspace_root.join(ungram_rel);
    fs.read_text(&path)
        .with_context(|| format!("reading {}", path.display()))?
        .parse()
        .map_err(|e| anyhow::anyhow!("parsing {language}.ungram: {e}"))
}

/// Returns whether the committed file `output_path` already held `output`; in
/// [`Mode::Write`] a mismatch is written and counts as a match.
fn write_or_compare(
    output_path: &Path,
    output: &str,
    mode: Mode,
    fs: &mut impl FileSystem,
) -> Result<bool> {
    let existing = match fs.read_text(output_path) {
        Ok(existing) => Some(existing),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(error).with_context(|| format!("reading {}", output_path.display()));
        }
    };
    if existing.as_deref() == Some(output) {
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
                fs.create_dir_all(parent)?;
            }
            fs.write(output_path, output.as_bytes())
                .with_context(|| format!("writing {}", output_path.display()))?;
            let _ = writeln!(std::io::stdout(), "  Updated: {}", output_path.display());
            Ok(true)
        }
    }
}
