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

use vlie_common::{
    Diagnostic, DiagnosticKind, FeatureStatus, FileId, JavaFeature, JavacStage, Language,
    SyntaxKind,
};

use crate::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use crate::ast::java::ConstructorDecl;
use crate::parser::{AstNode, SyntaxNode};

/// Reports a use of `feature` at `range` when the file's release lacks it,
/// reading the feature table (ADR-0392). javac enables preview features only
/// at the compiling JDK's own release, so a release inside an older preview window
/// reports the feature's own code, as one below the window does, and a
/// preview of the compiling JDK's release reports the shared preview code
/// unless the module compiles with `--enable-preview`. Returns whether it reported.
///
/// javac reports a feature its source level lacks once per file, at the
/// first use, so a later use of a feature `out` already holds for this file
/// reports nothing. `out` is the file's diagnostics in source order, and each
/// diagnostic `gate` writes carries the feature's name as its first argument
/// to tell the features that share a code apart.
fn gate(
    feature: JavaFeature,
    context: &SyntaxContext,
    range: rowan::TextRange,
    out: &mut Vec<Diagnostic>,
) -> bool {
    gate_reported_at(feature, context, range, None, out)
}

/// [`gate`] for a use javac reports at `reported_at`, outside the construct
/// `range` covers (ADR-0531).
fn gate_reported_at(
    feature: JavaFeature,
    context: &SyntaxContext,
    range: rowan::TextRange,
    reported_at: Option<rowan::TextSize>,
    out: &mut Vec<Diagnostic>,
) -> bool {
    let release = context.java_version();
    let forced = context.target_versions().java_force_preview;
    let row = feature.row();
    let name = smol_str::SmolStr::new(row.name);
    let kind = match feature.status_in(context.target_versions()) {
        FeatureStatus::Final => return false,
        FeatureStatus::Preview if release == context.target_versions().java_compiler || forced => {
            if context.java_preview() {
                // javac's `checkSourceLevel` warns at every use of a preview
                // feature it accepts, which only `-XDforcePreview` makes of a
                // feature the release has.
                if forced {
                    let diagnostic =
                        Diagnostic::with_args(DiagnosticKind::PreviewFeatureUse, range, [name]);
                    out.push(match reported_at {
                        Some(offset) => diagnostic.with_reported_at(offset),
                        None => diagnostic,
                    });
                    return true;
                }
                return false;
            }
            DiagnosticKind::JPreviewFeatureDisabled
        }
        FeatureStatus::Preview | FeatureStatus::Absent => feature.row().code,
    };
    if out
        .iter()
        .any(|d| d.kind == kind && d.args.first() == Some(&name))
    {
        return true;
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
    true
}

/// The javac stage that checks a use of `feature`, a feature reported under
/// the shared code J27014 (ADR-0414): javac's parser checks most such uses,
/// and its attribution the rest.
fn shared_code_stage(feature: JavaFeature) -> JavacStage {
    match feature {
        JavaFeature::PrivateSafeVarargs
        | JavaFeature::DiamondWithAnonymousClass
        | JavaFeature::CaseNull
        | JavaFeature::FlexibleConstructorBodies
        | JavaFeature::JavaBaseTransitive
        | JavaFeature::StaticMembersOfInnerClasses
        | JavaFeature::ReifiableTypesInstanceof => JavacStage::Attribution,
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

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            _parent_map,
            &SyntaxContext::new(Default::default()),
            _file,
            _language,
            out,
        );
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
        // The `\s` escape came with text blocks, and javac checks it in any
        // string or character literal under that feature.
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

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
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

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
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
        }
    }
}

/// The `sealed` or `non-sealed` modifier of the class or interface whose
/// modifier list `node` is. javac reports the feature at that modifier, so a
/// `permits` clause on a class with neither is no use of it.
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

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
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

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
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
        if !matches!(
            node.kind(),
            SyntaxKind::TYPE_PATTERN | SyntaxKind::RECORD_PATTERN
        ) {
            return;
        }
        // A `TYPE_PATTERN` node is the parser's uniform shape for the type
        // half of `instanceof` — it wraps the checked type (`CLASS_TYPE`)
        // whether or not a binding variable follows, so a *plain*
        // `x instanceof Foo` (legal since Java 1.0) produces the exact same
        // node kind as a real Java-16+ pattern-matching
        // `x instanceof Foo f`. Only a `NAME` child (the bound identifier)
        // makes it an actual pattern; `RECORD_PATTERN` has no such bare-type
        // shape (deconstruction syntax requires Java 21 either way), so it
        // always counts.
        // JEP 507: a primitive type tested by `instanceof` or a `case`, with
        // or without a binding, is a preview feature. A record pattern's
        // primitive component (`R(int x)`) has been final since Java 21.
        if node.kind() == SyntaxKind::TYPE_PATTERN
            && node
                .children()
                .any(|c| c.kind() == SyntaxKind::PRIMITIVE_TYPE)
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
        // A record pattern is its own feature wherever it appears (JEP 440),
        // and an enclosing pattern already reported a nested one's release.
        if node.kind() == SyntaxKind::RECORD_PATTERN {
            let nested = parent_map
                .ancestors(node)
                .any(|a| a.kind() == SyntaxKind::RECORD_PATTERN);
            if !nested {
                gate(JavaFeature::RecordPatterns, context, node.text_range(), out);
            }
            return;
        }
        // The nearest `instanceof` or switch label owns the pattern: an
        // `instanceof` in a rule's body or in a guard is no case pattern.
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

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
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

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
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
            // javac reports `feature.implicit.classes` at the first top-level
            // method or field, even when a member type precedes it in the unit.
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

/// The `_` rules of JLS 3.9 and 6.1. From Java 9 on `_` is a keyword; from
/// the release that finalized unnamed variables it may declare an unnamed
/// local variable, exception parameter, lambda parameter or pattern binding,
/// and nothing else. Java 8 still accepts it as an identifier.
pub(super) struct UnderscoreCheck;

impl SyntaxCheck for UnderscoreCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JUnderscoreAsIdentifier,
            DiagnosticKind::JUnderscoreNotAllowed,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
            DiagnosticKind::JUnderscoreWithBrackets,
        ]
    }

    fn name(&self) -> &'static str {
        "JUnderscoreCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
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
        let is_underscore = match node.kind() {
            SyntaxKind::UNNAMED_PATTERN => true,
            SyntaxKind::NAME | SyntaxKind::NAME_REF => node
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .filter(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| t.text() == "_")
                .eq([true]),
            _ => false,
        };
        if !is_underscore || context.java_version() < vlie_common::JavaVersion(9) {
            return;
        }
        // An unnamed pattern's modifiers come before its `_`.
        let underscore = (node.kind() == SyntaxKind::UNNAMED_PATTERN)
            .then(|| {
                node.children_with_tokens()
                    .filter_map(|c| c.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
            })
            .flatten();
        let range = underscore.map_or(node.text_range(), |t| t.text_range());
        if may_declare_unnamed(node, parent_map) {
            gate(JavaFeature::UnnamedVariables, context, range, out);
            // An unnamed variable has no name to give array brackets to.
            if JavaFeature::UnnamedVariables.status(context.java_version()) == FeatureStatus::Final
                && node
                    .next_sibling()
                    .is_some_and(|next| next.kind() == SyntaxKind::DIMENSIONS)
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::JUnderscoreWithBrackets,
                    range,
                ));
            }
            return;
        }
        let kind = match JavaFeature::UnnamedVariables.status(context.java_version()) {
            FeatureStatus::Final => DiagnosticKind::JUnderscoreNotAllowed,
            _ => DiagnosticKind::JUnderscoreAsIdentifier,
        };
        out.push(Diagnostic::new(kind, range));
    }
}

/// Whether `_` at `node` stands where JLS 6.1 lets it declare an unnamed
/// variable: a local variable, including one of `for` or a resource, an
/// exception parameter, a lambda parameter, or a pattern.
fn may_declare_unnamed(node: &SyntaxNode, parent_map: &ParentMap) -> bool {
    use SyntaxKind::*;
    if node.kind() == UNNAMED_PATTERN {
        // An unnamed pattern is a record pattern's component (JLS 14.30.1).
        // javac also takes one with modifiers as a whole case label, as in
        // `case final _`, but never as the pattern of an `instanceof`.
        return match node.parent().map(|p| p.kind()) {
            Some(RECORD_PATTERN) => true,
            Some(SWITCH_CASE | SWITCH_RULE) => node.children().any(|c| c.kind() == MODIFIER_LIST),
            _ => false,
        };
    }
    if node.kind() != NAME {
        return false;
    }
    let Some(parent) = node.parent() else {
        return false;
    };
    match parent.kind() {
        // A catch parameter's or enhanced-for variable's name sits in the
        // clause itself, with no `PARAM` node around it.
        TYPE_PATTERN | LAMBDA_EXPR | LOCAL_VAR_DECL | CATCH_CLAUSE | FOR_EACH_STMT => true,
        PARAM_LIST => parent.parent().is_some_and(|p| p.kind() == LAMBDA_EXPR),
        DECLARATOR => parent.parent().is_some_and(|p| p.kind() == LOCAL_VAR_DECL),
        PARAM => {
            parent_map.ancestors(&parent).find_map(|a| match a.kind() {
                CATCH_CLAUSE | LAMBDA_EXPR | FOR_EACH_STMT | RESOURCE_LIST => Some(true),
                METHOD_DECL | CONSTRUCTOR_DECL | RECORD_DECL => Some(false),
                _ => None,
            }) == Some(true)
        }
        _ => false,
    }
}

/// J27014 — every feature of the feature table without a code of its own,
/// each found at the syntax that writes it and gated by `gate`.
pub(super) struct FeatureGateCheck;

impl SyntaxCheck for FeatureGateCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JFeatureBelowMinVersion,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
            DiagnosticKind::JModifierNotAllowed,
        ]
    }

    fn name(&self) -> &'static str {
        "JFeatureGateCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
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
        use SyntaxKind::*;
        let mut report_at =
            |feature: JavaFeature, range: rowan::TextRange, at: Option<rowan::TextSize>| {
                gate_reported_at(feature, context, range, at, out);
            };
        match node.kind() {
            METHOD_DECL => {
                let private = has_modifier(node, PRIVATE_KW);
                if private && enclosing_type_kind(node) == Some(INTERFACE_DECL) {
                    // javac's parser reports it at the `(` after the name,
                    // once it has read the declaration as a method.
                    let open = node
                        .children()
                        .find(|c| c.kind() == PARAM_LIST)
                        .and_then(|l| {
                            l.children_with_tokens()
                                .find(|e| e.kind() == L_PAREN)
                                .map(|e| e.text_range().start())
                        });
                    report_at(
                        JavaFeature::PrivateInterfaceMethods,
                        crate::positioning::declaration_header(node),
                        open,
                    );
                }
                if private
                    && !has_modifier(node, SyntaxKind::STATIC_KW)
                    && !has_modifier(node, SyntaxKind::FINAL_KW)
                    && has_annotation(node, "SafeVarargs")
                {
                    report_at(JavaFeature::PrivateSafeVarargs, name_range(node), None);
                }
            }
            NEW_EXPR => {
                // The diamond is the type argument list of the created type's
                // last segment, a child of its `CLASS_TYPE`.
                let diamond = node
                    .children()
                    .filter(|c| c.kind() == CLASS_TYPE)
                    .flat_map(|t| t.children())
                    .find(|c| {
                        c.kind() == TYPE_ARG_LIST
                            && !c.children().any(|a| a.kind() != SyntaxKind::ERROR)
                    });
                if let Some(diamond) = diamond
                    && node.children().any(|c| c.kind() == CLASS_BODY)
                {
                    report_at(
                        JavaFeature::DiamondWithAnonymousClass,
                        diamond.text_range(),
                        None,
                    );
                }
            }
            RESOURCE_LIST => {
                // A resource that declares nothing names a variable (JLS 14.20.3).
                for resource in node
                    .children()
                    .filter(|c| matches!(c.kind(), NAME_EXPR | FIELD_ACCESS_EXPR | THIS_EXPR))
                {
                    // javac's parser reports it at the token after the
                    // variable, once it has read that no declaration follows.
                    let after = resource
                        .last_token()
                        .and_then(|t| {
                            std::iter::successors(t.next_token(), |n| n.next_token())
                                .find(|n| !n.kind().is_trivia())
                        })
                        .map(|t| t.text_range().start());
                    report_at(
                        JavaFeature::TryResourceVariables,
                        resource.text_range(),
                        after,
                    );
                }
            }
            MODULE_DECL => report_at(
                JavaFeature::Modules,
                keyword_range(node, MODULE_KW_TEXT),
                None,
            ),
            // Below the release that restricts `var`, a lambda parameter's
            // `var` is a type name, so the lambda is explicitly typed.
            PARAM if context.java_version().restricts_type_name("var") => {
                if node.parent().is_some_and(|p| {
                    p.kind() == LAMBDA_EXPR || p.parent().is_some_and(|g| g.kind() == LAMBDA_EXPR)
                }) && node.children().any(|c| c.kind() == VAR_TYPE)
                {
                    // The parameter's declaration from `var` through its name,
                    // where javac reports it.
                    report_at(
                        JavaFeature::VarLambdaParameters,
                        crate::positioning::declaration_header(node),
                        None,
                    );
                }
            }
            SWITCH_CASE | SWITCH_RULE => {
                // javac reports a rule at its `->`, and a label list at its
                // second label.
                if node.kind() == SWITCH_RULE {
                    let arrow = node
                        .children_with_tokens()
                        .find(|e| e.kind() == ARROW)
                        .map_or_else(|| case_label_range(node), |a| a.text_range());
                    report_at(JavaFeature::SwitchRules, arrow, None);
                }
                if let Some(second) = node
                    .children_with_tokens()
                    .take_while(|e| !matches!(e.kind(), ARROW | COLON))
                    .skip_while(|e| e.kind() != COMMA)
                    .find(|e| e.as_node().is_some())
                {
                    report_at(
                        JavaFeature::SwitchMultipleCaseLabels,
                        second.text_range(),
                        None,
                    );
                }
                // A `null` label, before the `->` or `:`; a rule's body
                // after its `->` is an expression, as `default -> null;`.
                if let Some(null) = node
                    .children_with_tokens()
                    .take_while(|e| !matches!(e.kind(), ARROW | COLON))
                    .filter_map(|e| e.into_node())
                    .find(|c| {
                        c.kind() == LITERAL_EXPR
                            && c.children_with_tokens().any(|t| t.kind() == NULL_LITERAL)
                    })
                {
                    report_at(JavaFeature::CaseNull, null.text_range(), None);
                }
            }
            ENUM_DECL | RECORD_DECL | INTERFACE_DECL => {
                // Records report their own code at any position.
                if node.kind() != RECORD_DECL && node.parent().is_some_and(|p| p.kind() == BLOCK) {
                    report_at(
                        JavaFeature::LocalTypeDeclarations,
                        crate::positioning::declaration_header(node),
                        None,
                    );
                }
            }
            CONSTRUCTOR_DECL => {
                if let Some(call) = constructor_call_after_statements(node) {
                    report_at(JavaFeature::FlexibleConstructorBodies, call, None);
                }
            }
            CLASS_BODY => static_members_of_inner_class(node, context, out),
            MODULE_DIRECTIVE => {
                let tokens: Vec<_> = node
                    .descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| !t.kind().is_trivia())
                    .map(|t| t.text().to_string())
                    .collect();
                if tokens.first().map(String::as_str) == Some("requires")
                    && tokens.iter().any(|t| t == "transitive")
                    && tokens.ends_with(&["java".into(), ".".into(), "base".into(), ";".into()])
                {
                    report_at(JavaFeature::JavaBaseTransitive, node.text_range(), None);
                }
            }
            _ => {}
        }
    }
}

/// Below release 16 an inner class declares no static member but a constant
/// variable (JLS 8.1.3 of release 15): javac reports, while it attributes the
/// class, each static field or method and each member interface, enum or
/// record, and a `static` member class as a modifier not allowed there.
/// Unlike a gate it reports every member, not the first use in the file.
fn static_members_of_inner_class(
    body: &SyntaxNode,
    context: &SyntaxContext,
    out: &mut Vec<Diagnostic>,
) {
    use SyntaxKind::*;
    let feature = JavaFeature::StaticMembersOfInnerClasses;
    if feature.status(context.java_version()) == FeatureStatus::Final || !is_inner_class_body(body)
    {
        return;
    }
    let row = feature.row();
    for member in body.children() {
        let at = match member.kind() {
            FIELD_DECL if has_modifier(&member, STATIC_KW) && !declares_constant(&member) => member
                .descendants()
                .find(|d| d.kind() == NAME)
                .map_or_else(|| member.text_range(), |n| n.text_range()),
            METHOD_DECL if has_modifier(&member, STATIC_KW) => name_range(&member),
            INITIALIZER_BLOCK if member.children_with_tokens().any(|t| t.kind() == STATIC_KW) => {
                member.text_range()
            }
            INTERFACE_DECL | ENUM_DECL | ANNOTATION_DECL => declaration_keyword(&member),
            CLASS_DECL if has_modifier(&member, STATIC_KW) => {
                let modifier = member
                    .children()
                    .find(|c| c.kind() == MODIFIER_LIST)
                    .and_then(|ml| {
                        ml.children_with_tokens()
                            .filter_map(|e| e.into_token())
                            .find(|t| t.kind() == STATIC_KW)
                    });
                if let Some(modifier) = modifier {
                    // javac reports the modifier at the `class` keyword.
                    let class_kw = member
                        .children_with_tokens()
                        .filter_map(|e| e.into_token())
                        .find(|t| t.kind() == CLASS_KW);
                    let d =
                        Diagnostic::new(DiagnosticKind::JModifierNotAllowed, modifier.text_range());
                    out.push(match class_kw {
                        Some(kw) => d.with_reported_at(kw.text_range().start()),
                        None => d,
                    });
                }
                continue;
            }
            _ => continue,
        };
        out.push(
            Diagnostic::with_args(
                row.code,
                at,
                [
                    smol_str::SmolStr::new(row.name),
                    smol_str::SmolStr::new(row.release.0.to_string()),
                ],
            )
            .with_javac_stage(JavacStage::Attribution),
        );
    }
}

/// Whether `body` is an inner class's (JLS 8.1.3): a local or anonymous
/// class's, or a member class's that isn't `static` and isn't a member of an
/// interface, whose member classes are static.
fn is_inner_class_body(body: &SyntaxNode) -> bool {
    use SyntaxKind::*;
    let Some(owner) = body.parent() else {
        return false;
    };
    match owner.kind() {
        NEW_EXPR | ENUM_CONSTANT => true,
        CLASS_DECL => {
            if has_modifier(&owner, STATIC_KW) {
                return false;
            }
            match owner.parent().map(|p| p.kind()) {
                Some(BLOCK) => true,
                Some(CLASS_BODY) => owner
                    .parent()
                    .and_then(|outer_body| outer_body.parent())
                    .is_some_and(|outer| {
                        matches!(
                            outer.kind(),
                            CLASS_DECL | ENUM_DECL | RECORD_DECL | NEW_EXPR | ENUM_CONSTANT
                        )
                    }),
                _ => false,
            }
        }
        _ => false,
    }
}

/// Whether a `static` field declaration declares constant variables only: it
/// is `final`, of a primitive type or `String`, and each declarator has an
/// initializer built of literals, names and operators. A name may not be a
/// constant, so this can take a declaration javac rejects for one it
/// accepts, never the reverse.
fn declares_constant(field: &SyntaxNode) -> bool {
    use SyntaxKind::*;
    if !has_modifier(field, FINAL_KW) {
        return false;
    }
    let constant_type = field.children().any(|c| {
        c.kind() == PRIMITIVE_TYPE
            || (c.kind() == CLASS_TYPE && crate::positioning::source_text(&c) == "String")
    });
    let declarators: Vec<_> = field
        .children()
        .filter(|c| c.kind() == DECLARATOR)
        .collect();
    constant_type
        && !declarators.is_empty()
        && declarators.iter().all(|d| {
            let Some(init) = d
                .children()
                .find(|c| c.kind() != NAME && c.kind() != DIMENSIONS)
            else {
                return false;
            };
            init.descendants_with_tokens().all(|e| match e {
                rowan::NodeOrToken::Node(n) => matches!(
                    n.kind(),
                    LITERAL_EXPR
                        | NAME_EXPR
                        | NAME_REF
                        | FIELD_ACCESS_EXPR
                        | BINARY_EXPR
                        | UNARY_EXPR
                        | PAREN_EXPR
                        | TERNARY_EXPR
                        | CAST_EXPR
                        | PRIMITIVE_TYPE
                        | CLASS_TYPE
                ),
                rowan::NodeOrToken::Token(_) => true,
            })
        })
}

/// The keyword that starts a type declaration, after its modifiers.
fn declaration_keyword(node: &SyntaxNode) -> rowan::TextRange {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map_or_else(|| node.text_range(), |t| t.text_range())
}

/// The text of the `module` keyword, which the lexer reads as an identifier.
const MODULE_KW_TEXT: &str = "module";

fn has_modifier(node: &SyntaxNode, keyword: SyntaxKind) -> bool {
    node.children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .is_some_and(|ml| ml.children_with_tokens().any(|t| t.kind() == keyword))
}

fn has_annotation(node: &SyntaxNode, simple_name: &str) -> bool {
    crate::ast::java::modifier_annotations(node).any(|a| {
        a.syntax()
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| t.kind() == SyntaxKind::IDENT)
            .last()
            .is_some_and(|t| t.text() == simple_name)
    })
}

/// The kind of the type declaration whose body holds `node`.
/// The kind of the class `node` is a member of: its nearest enclosing type
/// declaration, where the body of an anonymous class or an enum constant
/// declares a class of its own (JLS 15.9.5, 8.9.1).
fn enclosing_type_kind(node: &SyntaxNode) -> Option<SyntaxKind> {
    node.ancestors().skip(1).find_map(|a| match a.kind() {
        SyntaxKind::CLASS_DECL
        | SyntaxKind::INTERFACE_DECL
        | SyntaxKind::ENUM_DECL
        | SyntaxKind::RECORD_DECL
        | SyntaxKind::ANNOTATION_DECL => Some(a.kind()),
        SyntaxKind::CLASS_BODY
            if a.parent().is_some_and(|p| {
                matches!(p.kind(), SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT)
            }) =>
        {
            Some(SyntaxKind::CLASS_DECL)
        }
        _ => None,
    })
}

/// The declaration's name, or the whole declaration where it has none.
fn name_range(node: &SyntaxNode) -> rowan::TextRange {
    node.children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .map_or_else(|| node.text_range(), |n| n.text_range())
}

/// The first token of `node` with the text `text`, or the whole node.
fn keyword_range(node: &SyntaxNode, text: &str) -> rowan::TextRange {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.text() == text)
        .map_or_else(|| node.text_range(), |t| t.text_range())
}

/// A switch label's `case` or `default` keyword.
fn case_label_range(node: &SyntaxNode) -> rowan::TextRange {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| matches!(t.kind(), SyntaxKind::CASE_KW | SyntaxKind::DEFAULT_KW))
        .map_or_else(|| node.text_range(), |t| t.text_range())
}

/// The explicit `super(...)` or `this(...)` call of the constructor `node`'s
/// body when a statement precedes it (JLS 8.8.7, JEP 513).
fn constructor_call_after_statements(node: &SyntaxNode) -> Option<rowan::TextRange> {
    let stmt = ConstructorDecl::cast(node.clone())?
        .body()?
        .explicit_constructor_invocation()?;
    stmt.syntax().prev_sibling()?;
    // javac reports the invocation the statements precede, at its `(`.
    Some(stmt.constructor_invocation()?.syntax().text_range())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::test_support::check_java_with_version;
    use vlie_common::{JavaVersion, TargetVersions};

    fn java(java: u8) -> TargetVersions {
        TargetVersions {
            java: JavaVersion(java),
            ..TargetVersions::default()
        }
    }

    #[test]
    fn text_block_fires_below_java_15() {
        let diags = check_java_with_version(
            r#"class T { String s = """ hi """; }"#,
            TextBlockCheck,
            java(12),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JTextBlockBelowMinVersion);
    }

    /// A record pattern in `instanceof` below release 21 is J27007, which
    /// javac 25 reports as `feature.not.supported.in.source.plural`.
    #[test]
    fn instanceof_record_pattern_fires_below_java_21() {
        let diags = check_java_with_version(
            "class T { void f(Object o) { if (o instanceof R(int x)) {} } record R(int x) {} }",
            PatternMatchingVersionCheck,
            java(20),
        );
        let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
        assert_eq!(kinds, [DiagnosticKind::JRecordPatternsBelowMinVersion]);
    }

    /// javac enables preview only at its latest release, so a release inside
    /// a feature's older preview window reports the feature's own code, as
    /// javac 25 does for records at release 15.
    #[test]
    fn text_block_in_an_older_preview_release_reports_its_own_code() {
        let diags = check_java_with_version(
            r#"class T { String s = """ hi """; }"#,
            TextBlockCheck,
            java(14),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JTextBlockBelowMinVersion);
    }

    #[test]
    fn text_block_ok_at_java_15() {
        let diags = check_java_with_version(
            r#"class T { String s = """ hi """; }"#,
            TextBlockCheck,
            java(15),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn record_fires_below_java_16() {
        let diags = check_java_with_version(
            "record Point(int x, int y) {}",
            RecordVersionCheck,
            java(13),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JRecordBelowMinVersion);
    }

    #[test]
    fn record_ok_at_java_16() {
        let diags = check_java_with_version(
            "record Point(int x, int y) {}",
            RecordVersionCheck,
            java(16),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn sealed_class_fires_below_java_17() {
        let diags = check_java_with_version(
            "sealed class Shape permits Circle {}",
            SealedClassVersionCheck,
            java(14),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JSealedClassBelowMinVersion);
        assert_eq!(diags[0].range, rowan::TextRange::new(0.into(), 6.into()));
    }

    #[test]
    fn non_sealed_class_fires_at_its_modifier_below_java_17() {
        let diags = check_java_with_version(
            "class Shape {} public non-sealed class Square extends Shape {}",
            SealedClassVersionCheck,
            java(16),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].range, rowan::TextRange::new(22.into(), 32.into()));
    }

    #[test]
    fn permits_without_a_sealing_modifier_is_no_sealed_class() {
        let diags = check_java_with_version(
            "class Shape permits Circle {}",
            SealedClassVersionCheck,
            java(16),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn sealed_class_ok_at_java_17() {
        let diags = check_java_with_version(
            "sealed class Shape permits Circle {}",
            SealedClassVersionCheck,
            java(17),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn switch_expression_fires_below_java_14() {
        let diags = check_java_with_version(
            "class T { int f(int x) { return switch (x) { default -> 0; }; } }",
            SwitchExpressionVersionCheck,
            java(11),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::JSwitchExpressionBelowMinVersion
        );
    }

    #[test]
    fn switch_expression_ok_at_java_14() {
        let diags = check_java_with_version(
            "class T { int f(int x) { return switch (x) { default -> 0; }; } }",
            SwitchExpressionVersionCheck,
            java(14),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn pattern_matching_instanceof_fires_below_java_16() {
        let diags = check_java_with_version(
            "class T { void f(Object o) { if (o instanceof String s) {} } }",
            PatternMatchingVersionCheck,
            java(13),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::JPatternMatchingInstanceofBelowMinVersion
        );
    }

    #[test]
    fn plain_instanceof_without_binding_is_ok_below_java_16() {
        // A plain `instanceof` with no bound variable is legal since Java
        // 1.0 — only the *pattern-matching* form (a bound identifier
        // following the type) needs Java 16+. The parser wraps both shapes
        // in the same `TYPE_PATTERN` node (with or without a trailing
        // `NAME` child), so a check keyed on node kind alone flagged every
        // plain `instanceof` as if it needed Java 16, regardless of
        // whether it actually bound anything.
        let diags = check_java_with_version(
            "class T { boolean f(Object o) { return o instanceof String; } }",
            PatternMatchingVersionCheck,
            java(8),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn pattern_matching_instanceof_ok_at_java_16() {
        let diags = check_java_with_version(
            "class T { void f(Object o) { if (o instanceof String s) {} } }",
            PatternMatchingVersionCheck,
            java(16),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn pattern_matching_switch_fires_below_java_21() {
        let diags = check_java_with_version(
            "class T { int f(Object o) { return switch (o) { case String s -> 1; default -> 0; }; } }",
            PatternMatchingVersionCheck,
            java(16),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::JPatternMatchingSwitchBelowMinVersion
        );
    }

    #[test]
    fn pattern_matching_switch_ok_at_java_21() {
        let diags = check_java_with_version(
            "class T { int f(Object o) { return switch (o) { case String s -> 1; default -> 0; }; } }",
            PatternMatchingVersionCheck,
            java(21),
        );
        assert!(diags.is_empty());
    }
}
