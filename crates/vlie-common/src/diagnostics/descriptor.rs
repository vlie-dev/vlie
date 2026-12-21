// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Descriptor fields that a code string can't carry: a diagnostic's level
//! rule, its compiler counterpart, its tag and the javac stage that reports
//! it.

use super::severity::Severity;

/// How a diagnostic's default level is chosen.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LevelRule {
    /// The same level for every file.
    Fixed(Severity),
    /// One level until a language feature is enabled for the file and another
    /// after it, as kotlinc does for a deprecation that becomes an error
    /// (REQ-3418).
    Gated {
        /// The language feature's name, as the project model spells it.
        feature: &'static str,
        /// The level while the feature is off.
        before: Severity,
        /// The level once the feature is on.
        after: Severity,
    },
}

impl LevelRule {
    /// Returns the level for a file whose enabled language features
    /// `feature_enabled` reports.
    pub fn resolve(self, feature_enabled: impl Fn(&str) -> bool) -> Severity {
        match self {
            LevelRule::Fixed(severity) => severity,
            LevelRule::Gated {
                feature,
                before,
                after,
            } => {
                if feature_enabled(feature) {
                    after
                } else {
                    before
                }
            }
        }
    }

    /// Returns the level with no language feature enabled.
    pub fn base(self) -> Severity {
        self.resolve(|_| false)
    }
}

/// The compiler diagnostic a Vlie diagnostic corresponds to. Every descriptor
/// states one, so a diagnostic either mirrors named compiler keys or says the
/// compiler has none (REQ-3417).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Counterpart {
    /// The compiler has no diagnostic for this condition, so the oracle reports
    /// it apart from compiler parity (REQ-9745).
    VlieOnly,
    /// javac reports the condition under these keys, without the
    /// `compiler.err.` or `compiler.warn.` prefix.
    Javac(&'static [&'static str]),
    /// kotlinc reports the condition under these diagnostic names.
    Kotlinc(&'static [&'static str]),
}

/// How an editor renders the marked code, as LSP's `DiagnosticTag` defines.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiagnosticTag {
    /// The code is unused, unreachable or redundant, so an editor fades it
    /// (REQ-3421).
    Unnecessary,
    /// The code uses a deprecated declaration, so an editor strikes it
    /// through (REQ-3432).
    Deprecated,
}

/// The javac stage that reports a diagnostic of the Java syntax stage, which
/// decides which of javac's syntax errors a file keeps (REQ-9787).
/// A code names one only where it differs from the stage its emitting query
/// implies: a lexer code is a [`JavacStage::Lexer`] code, a parser code a
/// [`JavacStage::Syntax`] code and a CST validator code a
/// [`JavacStage::Attribution`] code.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum JavacStage {
    /// javac reports it only while it attributes a compilation unit, so a
    /// file whose parse failed reports none of it.
    Attribution,
    /// javac's lexer reports it: an Error fails the parse, a failed parse
    /// always keeps it, and it moves javac's syntax-error mark to its
    /// position.
    Lexer,
    /// javac's parser reports it as an ordinary error: an Error fails the
    /// parse, a failed parse keeps it, and it leaves the mark alone.
    Parser,
    /// javac's parser reports it as a syntax error: it fails the parse,
    /// javac drops it unless it stands past the mark, and kept or dropped,
    /// it moves the mark to its position.
    Syntax,
    /// javac reports it in flow analysis, which it runs on a body only when
    /// attributing the body reported no error, so a body with an
    /// attribution Error reports none of it. A code names it
    /// when a stage before Vlie's flow analysis emits it.
    Flow,
    /// javac reports it while it completes the module graph of a
    /// compilation, before it enters or attributes any class, and an Error
    /// of it stops the whole compilation there: no file of the compilation
    /// reports anything of a later stage.
    Modules,
}
