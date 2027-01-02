// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J27001 — TextBlockBelowMinVersion
//! J27002 — RecordBelowMinVersion
//! J27003 — SealedClassBelowMinVersion
//! J27004 — PatternMatchingInstanceofBelowMinVersion
//! J27005 — SwitchExpressionBelowMinVersion
//! J27006 — PatternMatchingSwitchBelowMinVersion
//! J27007 — RecordPatternsBelowMinVersion
//! J27008 — UnderscoreAsIdentifier
//! J27009 — ModuleImportsBelowMinVersion
//! J27010 — CompactSourceFileBelowMinVersion
//! J27011 — PreviewFeatureDisabled
//! J27012 — UnderscoreNotAllowed
//!
//! Checks that a language feature requiring a newer Java version than the
//! project's target does not appear in the source. See
//! `project/specs/SPC-0180-target-language-versions.md` for the full version
//! catalog and the rationale behind each threshold.

mod features;
mod inner_and_underscore;

use vlie_core::{FeatureStatus, FileId, JavaFeature, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::{SyntaxNode, SyntaxToken};

pub(super) use features::FeatureGateCheck;
pub(super) use inner_and_underscore::UnderscoreCheck;

/// Reports a use of `feature` at `range` when the file's release lacks it,
/// reading the feature table. javac enables preview features only at the
/// compiling JDK's own release, so a release inside an older preview window
/// reports the feature's own code, as one below the window does, and a
/// preview of the compiling JDK's release reports the shared preview code
/// unless the module compiles with `--enable-preview`.
///
/// javac reports a feature its source level lacks once per file, at the
/// first use, so the traversal context records each rejected feature once.
/// `out` is the file's diagnostics in source order, and each
/// diagnostic `gate` writes carries the feature's name as its first argument
/// to tell the features that share a code apart.
fn gate(
    feature: JavaFeature,
    context: &SyntaxContext,
    range: rowan::TextRange,
    out: &mut Vec<Diagnostic>,
) {
    gate_reported_at(feature, context, range, None, out);
}

fn preview_is_current(context: &SyntaxContext) -> bool {
    context.java_version() == context.target_versions().java_compiler
        || context.target_versions().java_force_preview
}

/// Whether a parser feature is available under the same release and preview
/// rules that emit its feature diagnostic.
pub(super) fn feature_available(feature: JavaFeature, context: &SyntaxContext) -> bool {
    match feature.status_in(context.target_versions()) {
        FeatureStatus::Final => true,
        FeatureStatus::Preview => preview_is_current(context) && context.java_preview(),
        FeatureStatus::Absent => false,
    }
}

/// [`gate`] for a use javac reports at `reported_at`, outside the construct
/// `range` covers.
fn gate_reported_at(
    feature: JavaFeature,
    context: &SyntaxContext,
    range: rowan::TextRange,
    reported_at: Option<rowan::TextSize>,
    out: &mut Vec<Diagnostic>,
) {
    let forced = context.target_versions().java_force_preview;
    let row = feature.row();
    let name = smol_str::SmolStr::new(row.name);
    let kind = match feature.status_in(context.target_versions()) {
        FeatureStatus::Final => return,
        FeatureStatus::Preview if preview_is_current(context) => {
            if context.java_preview() {
                if forced {
                    let diagnostic =
                        Diagnostic::with_args(DiagnosticKind::PreviewFeatureUse, range, [name]);
                    out.push(match reported_at {
                        Some(offset) => diagnostic.with_reported_at(offset),
                        None => diagnostic,
                    });
                }
                return;
            }
            DiagnosticKind::JPreviewFeatureDisabled
        }
        FeatureStatus::Preview | FeatureStatus::Absent => {
            vlie_diagnostics::java_feature_code(feature)
        }
    };
    if !context.record_java_feature(feature) {
        return;
    }
    let diagnostic = if kind == DiagnosticKind::JFeatureBelowMinVersion {
        Diagnostic::with_args(
            kind,
            range,
            [name, smol_str::SmolStr::new(row.release.0.to_string())],
        )
        .with_javac_stage(shared_code_stage(feature))
    } else {
        Diagnostic::with_args(kind, range, [name])
    };
    out.push(match reported_at {
        Some(offset) => diagnostic.with_reported_at(offset),
        None => diagnostic,
    });
}

/// The javac stage that checks a use of `feature`, a feature reported under
/// the shared code J27014: javac's parser checks most such uses, and its
/// attribution the rest.
fn shared_code_stage(feature: JavaFeature) -> JavacStage {
    match feature {
        JavaFeature::PrivateSafeVarargs
        | JavaFeature::DiamondWithAnonymousClass
        | JavaFeature::CaseNull
        | JavaFeature::FlexibleConstructorBodies
        | JavaFeature::JavaBaseTransitive => JavacStage::Attribution,
        _ => JavacStage::Parser,
    }
}

pub(super) struct TextBlockCheck;

impl SyntaxCheck for TextBlockCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JTextBlockBelowMinVersion,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
        ]
    }

    fn name(&self) -> &'static str {
        "JTextBlockCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::LITERAL_EXPR {
            return;
        }
        let has_text_block = node.children_with_tokens().any(|e| {
            e.into_token()
                .map(|t| t.kind() == SyntaxKind::TEXT_BLOCK)
                .unwrap_or(false)
        });
        if has_text_block {
            gate(JavaFeature::TextBlocks, context, node.text_range(), out);
            return;
        }
        let has_space_escape = node.children_with_tokens().any(|e| {
            e.into_token().is_some_and(|t| {
                matches!(
                    t.kind(),
                    SyntaxKind::STRING_LITERAL | SyntaxKind::CHAR_LITERAL
                ) && has_space_escape(t.text())
            })
        });
        if has_space_escape {
            gate(JavaFeature::TextBlocks, context, node.text_range(), out);
        }
    }
}

/// Whether a literal's source text holds the escape `\s`: a backslash that
/// no other backslash escapes, followed by `s`.
fn has_space_escape(text: &str) -> bool {
    let mut escaped = false;
    for c in text.chars() {
        if escaped {
            if c == 's' {
                return true;
            }
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        }
    }
    false
}

pub(super) struct RecordVersionCheck;

impl SyntaxCheck for RecordVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JRecordBelowMinVersion,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
        ]
    }

    fn name(&self) -> &'static str {
        "JRecordVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() == SyntaxKind::RECORD_DECL {
            gate(JavaFeature::Records, context, node.text_range(), out);
        }
    }
}

pub(super) struct SealedClassVersionCheck;

impl SyntaxCheck for SealedClassVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JSealedClassBelowMinVersion,
            DiagnosticKind::JExpectedLBrace,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
        ]
    }

    fn name(&self) -> &'static str {
        "JSealedClassVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if let Some(modifier) = sealing_modifier(node) {
            gate(JavaFeature::SealedClasses, context, modifier, out);
        } else if !JavaFeature::SealedClasses.parsed_in(context.target_versions())
            && let Some((permits, reported_at)) = unread_permits_clause(node)
        {
            out.push(
                Diagnostic::new(DiagnosticKind::JExpectedLBrace, permits)
                    .with_reported_at(reported_at)
                    .with_javac_stage(JavacStage::Syntax),
            );
        }
    }
}

/// The `permits` keyword of the clause `node` is, and where javac reports the
/// body it expects in its place when its release reads no such clause: after
/// the token before the keyword.
fn unread_permits_clause(node: &SyntaxNode) -> Option<(rowan::TextRange, rowan::TextSize)> {
    if node.kind() != SyntaxKind::PERMITS_LIST {
        return None;
    }
    let significant = |token: &SyntaxToken| !token.kind().is_trivia();
    let before = |token: Option<SyntaxToken>| {
        std::iter::successors(token, SyntaxToken::prev_token).find(significant)
    };
    let permits = before(node.first_token()?.prev_token())?;
    let previous = before(permits.prev_token())?;
    Some((permits.text_range(), previous.text_range().end()))
}

/// The `sealed` or `non-sealed` modifier of the class or interface whose
/// modifier list `node` is.
fn sealing_modifier(node: &SyntaxNode) -> Option<rowan::TextRange> {
    if node.kind() != SyntaxKind::MODIFIER_LIST
        || !node.parent().is_some_and(|p| {
            matches!(
                p.kind(),
                SyntaxKind::CLASS_DECL | SyntaxKind::INTERFACE_DECL
            )
        })
    {
        return None;
    }
    let tokens: Vec<_> = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .collect();
    tokens.iter().enumerate().find_map(|(i, t)| {
        if t.kind() != SyntaxKind::IDENT {
            return None;
        }
        match t.text() {
            "non" => tokens
                .get(i + 2)
                .filter(|s| tokens[i + 1].kind() == SyntaxKind::MINUS && s.text() == "sealed")
                .map(|s| t.text_range().cover(s.text_range())),
            "sealed" if i == 0 || tokens[i - 1].kind() != SyntaxKind::MINUS => Some(t.text_range()),
            _ => None,
        }
    })
}

pub(super) struct SwitchExpressionVersionCheck;

impl SyntaxCheck for SwitchExpressionVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JSwitchExpressionBelowMinVersion,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
        ]
    }

    fn name(&self) -> &'static str {
        "JSwitchExpressionVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() == SyntaxKind::SWITCH_EXPR {
            gate(
                JavaFeature::SwitchExpressions,
                context,
                node.text_range(),
                out,
            );
        }
    }
}

/// Gates `instanceof`/`switch` pattern matching, which became available at
/// different Java versions depending on where the pattern is used: 16 for
/// `instanceof`, 21 for `switch` case labels.
pub(super) struct PatternMatchingVersionCheck;

impl SyntaxCheck for PatternMatchingVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JPatternMatchingInstanceofBelowMinVersion,
            DiagnosticKind::JPatternMatchingSwitchBelowMinVersion,
            DiagnosticKind::JRecordPatternsBelowMinVersion,
            DiagnosticKind::JPrimitivePatternsUnsupported,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
        ]
    }

    fn name(&self) -> &'static str {
        "JPatternMatchingVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if matches!(
            node.kind(),
            SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE
        ) {
            let mut labels = node
                .children_with_tokens()
                .filter(|e| !e.kind().is_trivia());
            if labels
                .next()
                .is_some_and(|e| e.kind() == SyntaxKind::CASE_KW)
            {
                for label in labels
                    .take_while(|e| !matches!(e.kind(), SyntaxKind::ARROW | SyntaxKind::COLON))
                {
                    if label.kind() == SyntaxKind::TYPE_PATTERN {
                        break;
                    }
                    if label.kind() == SyntaxKind::DEFAULT_KW {
                        gate(
                            JavaFeature::PatternMatchingSwitch,
                            context,
                            label.text_range(),
                            out,
                        );
                        break;
                    }
                }
            }
            return;
        }
        if !matches!(
            node.kind(),
            SyntaxKind::TYPE_PATTERN | SyntaxKind::RECORD_PATTERN
        ) {
            return;
        }
        if node.kind() == SyntaxKind::TYPE_PATTERN
            && node.children().any(|c| {
                c.kind() == SyntaxKind::PRIMITIVE_TYPE
                    && !c
                        .children_with_tokens()
                        .any(|e| e.kind() == SyntaxKind::VOID_KW)
            })
            && !parent_map
                .ancestors(node)
                .any(|a| a.kind() == SyntaxKind::RECORD_PATTERN)
        {
            gate(
                JavaFeature::PrimitivePatterns,
                context,
                node.text_range(),
                out,
            );
            return;
        }
        if node.kind() == SyntaxKind::TYPE_PATTERN
            && !node.children().any(|c| c.kind() == SyntaxKind::NAME)
        {
            return;
        }
        if node.kind() == SyntaxKind::RECORD_PATTERN {
            let nested = parent_map
                .ancestors(node)
                .any(|a| a.kind() == SyntaxKind::RECORD_PATTERN);
            if !nested {
                gate(JavaFeature::RecordPatterns, context, node.text_range(), out);
            }
            return;
        }
        let in_switch = parent_map
            .ancestors(node)
            .find(|ancestor| {
                matches!(
                    ancestor.kind(),
                    SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE | SyntaxKind::INSTANCEOF_EXPR
                )
            })
            .is_some_and(|owner| owner.kind() != SyntaxKind::INSTANCEOF_EXPR);
        if in_switch {
            gate(
                JavaFeature::PatternMatchingSwitch,
                context,
                node.text_range(),
                out,
            );
        } else if node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::INSTANCEOF_EXPR)
        {
            gate(
                JavaFeature::PatternMatchingInstanceof,
                context,
                node.text_range(),
                out,
            );
        }
    }
}

/// `import module M;` below the release that finalized module imports.
pub(super) struct ModuleImportVersionCheck;

impl SyntaxCheck for ModuleImportVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JModuleImportsBelowMinVersion,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
        ]
    }

    fn name(&self) -> &'static str {
        "JModuleImportVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() == SyntaxKind::IMPORT_MODULE_DECL {
            gate(JavaFeature::ModuleImports, context, node.text_range(), out);
        }
    }
}

/// A compact source file, a top-level method or field the parser wraps in an
/// implicitly declared class, below the release that finalized it.
pub(super) struct CompactSourceFileVersionCheck;

impl SyntaxCheck for CompactSourceFileVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JCompactSourceFileBelowMinVersion,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
        ]
    }

    fn name(&self) -> &'static str {
        "JCompactSourceFileVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        let implicit = node.kind() == SyntaxKind::CLASS_DECL
            && node
                .parent()
                .is_some_and(|p| p.kind() == SyntaxKind::SOURCE_FILE)
            && !node
                .children_with_tokens()
                .any(|c| matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::CLASS_KW));
        if implicit {
            let target_range = node
                .children()
                .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
                .and_then(|body| {
                    body.children().find(|c| {
                        matches!(
                            c.kind(),
                            SyntaxKind::METHOD_DECL
                                | SyntaxKind::FIELD_DECL
                                | SyntaxKind::CONSTRUCTOR_DECL
                                | SyntaxKind::INITIALIZER_BLOCK
                        )
                    })
                })
                .map_or_else(|| node.text_range(), |m| m.text_range());
            gate(JavaFeature::CompactSourceFiles, context, target_range, out);
        }
    }
}
