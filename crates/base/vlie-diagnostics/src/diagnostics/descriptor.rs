// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Descriptor fields that a code string can't carry: a diagnostic's level
//! rule, its compiler counterpart, its tag, its suppression names and the
//! javac stage that reports it.

use smol_str::SmolStr;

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
    /// javac reports it while it validates its options, in the file manager
    /// or `Arguments.validate`, before it reads a file: an Error of it stops
    /// the compilation there, so javac says nothing of any file.
    Options,
}

/// The tool whose suppression vocabulary owns a declared suppression name
/// (`SPC-0240`, `SPC-0250`, `SPC-0780`, `REQ-3415`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SuppressionTool {
    /// A neutral existing name or a Vlie synonym shown in documentation and
    /// accepted in `@SuppressWarnings`, `@Suppress`, and `// noinspection`.
    Vlie,
    /// Error Prone check name (e.g., `UnusedVariable`).
    ErrorProne,
    /// NullAway suppression name (e.g., `NullAway`).
    NullAway,
    /// Checker Framework checker or `checker:key` name (e.g., `nullness`).
    CheckerFramework,
    /// PMD rule name (matched bare, as `PMD.<Rule>`, or by `PMD`).
    Pmd,
    /// Semgrep rule ID.
    Semgrep,
    /// DeepSource issue short code.
    DeepSource,
    /// Checkstyle check name.
    Checkstyle,
    /// SpotBugs bug pattern or abbreviation (e.g., `DLS_DEAD_LOCAL_STORE`).
    SpotBugs,
    /// SonarQube rule key (e.g., `java:S1481`, `kotlin:S1128`, `squid:S1481`,
    /// `javasecurity:S...`, `javabugs:S...`).
    Sonar,
    /// detekt rule name or alias (matched bare, as `detekt:RuleName`,
    /// `detekt.RuleName`, or `detekt:<ruleset>:RuleName`).
    Detekt,
    /// ktlint rule name in `@Suppress` (e.g., `ktlint:standard:no-unused-imports`).
    Ktlint,
    /// diktat rule name (matched as `RULE_NAME` or by `diktat`).
    Diktat,
    /// Eclipse JDT warning token (e.g., `static-access`, `resource`, `nls`).
    Eclipse,
    /// Android Lint issue ID (accepted in `@SuppressLint`, `@SuppressWarnings`,
    /// `@Suppress`, and `// noinspection`).
    AndroidLint,
}

/// One declared suppression name on a diagnostic descriptor, paired with the
/// tool vocabulary that defines it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SuppressionName {
    /// The tool that owns this name.
    pub tool: SuppressionTool,
    /// The exact case-sensitive token declared for the diagnostic.
    pub name: &'static str,
}

/// Expected type of a per-rule parameter in `[lint.rules."<code>"]`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum RuleParamType {
    /// A boolean value (`true` or `false`).
    Bool,
    /// A 64-bit signed integer.
    Int,
    /// A UTF-8 string.
    String,
    /// A list of UTF-8 strings.
    List,
}

impl RuleParamType {
    /// Returns a human-readable type name for configuration diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bool => "boolean",
            Self::Int => "integer",
            Self::String => "string",
            Self::List => "list of strings",
        }
    }
}

impl std::fmt::Display for RuleParamType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Schema entry for one per-rule parameter accepted by a diagnostic descriptor.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RuleParamSpec {
    /// Parameter key name in `[lint.rules."<code>"]`.
    pub name: &'static str,
    /// Expected value type for this parameter.
    pub param_type: RuleParamType,
}

/// Closed typed value for a per-rule parameter in `[lint.rules."<code>"]`.
///
/// Implements total [`Eq`] and [`Hash`] so values can live in Salsa inputs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RuleParamValue {
    /// A boolean parameter value.
    Bool(bool),
    /// A 64-bit signed integer parameter value.
    Int(i64),
    /// A string parameter value.
    String(SmolStr),
    /// A list of string parameter values.
    List(Box<[SmolStr]>),
}

impl RuleParamValue {
    /// Returns the [`RuleParamType`] of this value.
    pub const fn param_type(&self) -> RuleParamType {
        match self {
            Self::Bool(_) => RuleParamType::Bool,
            Self::Int(_) => RuleParamType::Int,
            Self::String(_) => RuleParamType::String,
            Self::List(_) => RuleParamType::List,
        }
    }

    /// Returns the inner boolean if this value is [`RuleParamValue::Bool`].
    pub const fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the inner integer if this value is [`RuleParamValue::Int`].
    pub const fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the inner string slice if this value is [`RuleParamValue::String`].
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(v) => Some(v.as_str()),
            _ => None,
        }
    }

    /// Returns the inner string slice list if this value is [`RuleParamValue::List`].
    pub fn as_list(&self) -> Option<&[SmolStr]> {
        match self {
            Self::List(v) => Some(v),
            _ => None,
        }
    }
}
