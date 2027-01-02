// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The hidden `-XD` options of javac that change what it reports.

use smol_str::SmolStr;

/// The hidden `-XDname` and `-XDname=value` options javac reads that change
/// what it reports, each read where javac reads it (ADR-0550).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct HiddenOptions {
    /// `-XDforcePreview`: `Preview.isPreview` makes every feature it lists a
    /// preview feature, such as `var` in an implicit lambda.
    pub force_preview: bool,
    /// `-XDfind=mode(,mode)*`: the `Analyzer` modes, `diamond`, `lambda`,
    /// `method` and `local`, with `all` for every one and `-mode` taking one
    /// away. A later `-XDfind` replaces an earlier one.
    pub find: Vec<SmolStr>,
    /// `-XDuseBeforeDeclarationWarning`: `Attr.checkInit` warns on a field a
    /// static or instance initializer reads by its qualified name before it is
    /// declared.
    pub use_before_declaration_warning: bool,
    /// `-XDwarnOnAccessToMembers`: `Check.checkAccessFromSerializableElement`
    /// warns on any member a serializable lambda or class reads.
    pub warn_on_access_to_members: bool,
    /// `-XDprocess.packages`: annotation processing takes package names among
    /// its class names.
    pub process_packages: bool,
    /// `-XDrawDiagnostics`: besides printing each diagnostic by its key,
    /// it turns `Resolve`'s compact method diagnostics off unless
    /// `-Xdiags:compact` turns them back on (ADR-0586).
    pub raw_diagnostics: bool,
}

impl HiddenOptions {
    /// Whether the `Analyzer` mode `mode` is on, as
    /// `Analyzer.AnalyzerMode.getAnalyzerModes` reads `-XDfind`.
    pub fn finds(&self, mode: &str) -> bool {
        let named = |m: &str| self.find.iter().any(|f| f == m);
        (named("all") || named(mode)) && !named(&format!("-{mode}"))
    }

    /// Whether these options turn on a diagnostic whose javac lint category
    /// is the hidden option `lint`, written as javac takes it, such as
    /// `-XDfind=diamond` or `-XDuseBeforeDeclarationWarning`.
    pub fn enables(&self, lint: &str) -> bool {
        match lint.strip_prefix("-XD") {
            Some("useBeforeDeclarationWarning") => self.use_before_declaration_warning,
            Some("warnOnAccessToMembers") => self.warn_on_access_to_members,
            Some(other) => other
                .strip_prefix("find=")
                .is_some_and(|mode| self.finds(mode)),
            None => false,
        }
    }

    /// Reads one `-XD` word's name and value, ignoring a name javac doesn't
    /// read for a diagnostic.
    pub(super) fn read(&mut self, word: &str) {
        let (name, value) = word.split_once('=').unwrap_or((word, ""));
        match name {
            "forcePreview" => self.force_preview = true,
            "find" => self.find = super::names(value).collect(),
            "useBeforeDeclarationWarning" => self.use_before_declaration_warning = true,
            "warnOnAccessToMembers" => self.warn_on_access_to_members = true,
            "process.packages" => self.process_packages = true,
            "rawDiagnostics" => self.raw_diagnostics = true,
            _ => {}
        }
    }
}
