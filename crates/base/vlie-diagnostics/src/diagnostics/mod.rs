// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unified diagnostic infrastructure for all Vlie pipeline stages.
//!
//! All pipeline stages produce the same [`Diagnostic`] type. [`DiagnosticKind`]
//! is one flat [`Copy`] enum covering every stage's taxonomy, and what a
//! message interpolates is in [`Diagnostic::args`].
//!
//! # Code format
//!
//! Every code is `[J/K][MM][NNN]` — a language letter, the two-digit
//! [`Category`] (`MM`, e.g. `12` = Nullability) the diagnostic was filed under,
//! and a three-digit sequence within it, such as `J13006`. The level is a
//! descriptor field, never part of the code, so correcting a level renames
//! nothing.

mod category;
mod descriptor;
mod diagnostic;
mod groups;
mod keymap;
mod kind;
mod meta;
mod path_lints;
mod severity;
mod suppression;

pub(crate) use category::ThemeKind;
pub use category::{Category, DiagnosticIdentity};
pub use descriptor::{
    Counterpart, DiagnosticTag, JavacStage, LevelRule, RuleParamSpec, RuleParamType, RuleParamValue,
};
pub use diagnostic::{
    Diagnostic, DiagnosticContext, DiagnosticReport, RelatedInformation, TextReplacement, TypeName,
    debug_assert_declared_codes,
};
pub use groups::{DiagnosticGroup, GroupLanguage, Tier, UnknownGroup, XlintCategory};
pub use keymap::CompilerKeyMap;
pub use kind::DiagnosticKind;
pub use meta::javac_default_lint;
pub use path_lints::{InvalidGlob, LevelTable, PathGlobs, PathLints, PathOverride, PathSettings};
pub use severity::{DecidingTier, Severity, SeverityDecision, SeverityOverrides, SourceOrigin};
pub use suppression::{SuppressionName, SuppressionSpelling, SuppressionTool};
