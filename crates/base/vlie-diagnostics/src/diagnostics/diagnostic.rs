// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::borrow::Cow;
use std::sync::Arc;

use smol_str::SmolStr;

use super::descriptor::JavacStage;
use super::{Counterpart, DiagnosticKind, Severity};
use vlie_core::FileId;
use vlie_syntax_kind::SyntaxKind;

/// The findings of the available stages of one file's analysis.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiagnosticReport {
    /// Findings in source order, including internal errors for failed stages.
    pub diagnostics: Arc<[Diagnostic]>,
    /// An unexpected failure prevented some diagnostic work from completing.
    pub partial: bool,
    /// Per-file availability was reduced by a parse cap.
    pub capped: bool,
}

/// A diagnostic produced by any Vlie pipeline stage.
///
/// The `kind` field is a flat [`Copy`] enum — no boxing, no sub-enums. `args`
/// and `context` are the only heap-allocated payloads: `args` holds the
/// runtime values interpolated into the kind's message template (e.g. the name
/// in `"cannot resolve '{0}'"`), and `context` is `None` for the overwhelming
/// majority of diagnostics — see [`DiagnosticContext`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Typed diagnostic kind.
    pub kind: DiagnosticKind,
    /// Byte range in the source file.
    pub range: text_size::TextRange,
    /// Message arguments, substituted positionally into the kind's message
    /// template at `{0}`, `{1}`, … Empty for diagnostics with a static message.
    pub args: Box<[SmolStr]>,
    /// What this diagnostic carries beside its message, such as related
    /// locations. `None` for a diagnostic with no extras.
    pub context: Option<Box<DiagnosticContext>>,
}

/// The rare extras a diagnostic can carry, boxed so the common diagnostic
/// that has none stays small. No field is part of the message.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiagnosticContext {
    /// Token kinds that would have been valid at the error position, which
    /// `vlie check` prints in its `agent` format. Empty where the parser
    /// records none.
    pub expected_tokens: Box<[SyntaxKind]>,
    /// The other locations a conflict involves, such as the first
    /// declaration of a redeclared name (REQ-3420).
    pub related: Box<[RelatedInformation]>,
    /// The offset whose enclosing declarations decide whether a
    /// `@SuppressWarnings` silences the diagnostic, when the compiler checks
    /// it in another declaration than the one it reports at (REQ-3434).
    /// `None` means the diagnostic's own start.
    pub suppression_at: Option<text_size::TextSize>,
    /// The compiler counterpart of this occurrence when the code's message
    /// describes its condition more precisely than the compiler does.
    pub counterpart: Option<Counterpart>,
    /// The javac stage that reports this one emission, where it differs from
    /// its code's [`DiagnosticKind::javac_stage`] (ADR-0414). `None` means
    /// the code's own stage.
    pub javac_stage: Option<JavacStage>,
    /// The offset at which javac reports the diagnostic, where that isn't
    /// its own start, such as a modifier error javac reports at the
    /// declaration's name (ADR-0530). `None` means the diagnostic's own
    /// start.
    pub reported_at: Option<text_size::TextSize>,
    /// The start of the token javac's parser stands at when it makes the
    /// check, for a syntax error it checks only once it has read the whole
    /// construct, such as `var a = 1, b;` reported at `var` after the
    /// declarators. `None` for every other diagnostic.
    pub checked_at: Option<text_size::TextSize>,
    /// Whether javac makes the check before it attributes the tree it
    /// reports at, so its error comes before every error that attributing
    /// that tree finds. `false` for every other diagnostic, which javac
    /// finds while or after it attributes the tree.
    pub before_attribution: bool,
    /// The text a quickfix code action puts in place of a range, for a diagnostic whose
    /// fix is a plain rewrite the analysis already computed. `None` for
    /// every diagnostic without one.
    pub replacement: Option<TextReplacement>,
}

/// A rewrite of source text: `text` in place of `range`. It holds owned data,
/// never a syntax node, so it can cross a query boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextReplacement {
    /// The range the rewrite replaces.
    pub range: text_size::TextRange,
    /// The text it puts there.
    pub text: SmolStr,
    /// The title an editor shows for the rewrite.
    pub title: SmolStr,
    /// The types the new text names by their simple names.
    pub names: Box<[TypeName]>,
}

/// A type a [`TextReplacement`]'s text names by its simple name, which the fix
/// spells in full where another declaration binds that name, and imports
/// where it needs an import and none binds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeName {
    /// The offset in the text where the simple name starts.
    pub at: u32,
    /// The qualified name of the type.
    pub fqn: SmolStr,
    /// Whether the type needs an import: `false` for a type of `java.lang`.
    pub import: bool,
}

/// A second location a diagnostic points to, as LSP's
/// `DiagnosticRelatedInformation` defines. It holds an owned file and range,
/// never a syntax node, so it can cross a query boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelatedInformation {
    /// The file holding the location.
    pub file: FileId,
    /// The location's byte range in that file.
    pub range: text_size::TextRange,
    /// What the location is, such as "first declared here".
    pub message: SmolStr,
}

impl Diagnostic {
    /// Creates a new diagnostic with no message arguments.
    ///
    /// # Panics (debug only)
    ///
    /// `range` must never be empty — every diagnostic must point at real
    /// source text a user can see and act on. A zero-width range means the
    /// emitting call site used a synthetic/desugared expression's own range
    /// instead of resolving to its nearest real ancestor (see
    /// `vlie-inference-bodies`'s `InferenceContext::expr_diagnostic_range`). A missing
    /// token or the end of the file is a point, which
    /// [`Diagnostic::at_point`] makes.
    pub fn new(kind: DiagnosticKind, range: text_size::TextRange) -> Self {
        debug_assert!(
            !range.is_empty(),
            "diagnostic {} has an empty range {range:?} — every diagnostic must point at real source text",
            kind.code()
        );
        Diagnostic {
            kind,
            range,
            args: Box::from([]),
            context: None,
        }
    }

    /// Creates a diagnostic at a point between two characters, with an empty
    /// range: where a missing token belongs, at the end of the token before
    /// it, or the end of the file, where javac reports it. It is the one
    /// diagnostic whose range holds no text.
    pub fn at_point(kind: DiagnosticKind, offset: text_size::TextSize) -> Self {
        Diagnostic {
            kind,
            range: text_size::TextRange::empty(offset),
            args: Box::from([]),
            context: None,
        }
    }

    /// Creates a diagnostic of a compilation as a whole, which has no
    /// position in any file, with message arguments (ADR-0545). Its range is
    /// empty at offset 0.
    pub fn of_compilation(kind: DiagnosticKind, args: impl IntoIterator<Item = SmolStr>) -> Self {
        Diagnostic {
            kind,
            range: text_size::TextRange::empty(0.into()),
            args: args.into_iter().collect(),
            context: None,
        }
    }

    /// Creates a diagnostic carrying message arguments, substituted positionally
    /// into the kind's `{0}`/`{1}`/… message template.
    ///
    /// # Panics (debug only)
    ///
    /// See [`Self::new`] — `range` must never be empty.
    pub fn with_args(
        kind: DiagnosticKind,
        range: text_size::TextRange,
        args: impl IntoIterator<Item = SmolStr>,
    ) -> Self {
        debug_assert!(
            !range.is_empty(),
            "diagnostic {} has an empty range {range:?} — every diagnostic must point at real source text",
            kind.code()
        );
        Diagnostic {
            kind,
            range,
            args: args.into_iter().collect(),
            context: None,
        }
    }

    /// Attaches expected-token context to this diagnostic (builder-style).
    /// Used only by the parser recovery call sites that choose to record what
    /// would have been valid at the error position.
    pub fn with_expected_tokens(mut self, expected: impl IntoIterator<Item = SyntaxKind>) -> Self {
        self.context.get_or_insert_default().expected_tokens = expected.into_iter().collect();
        self
    }

    /// Adds a related location (builder-style), such as the first
    /// declaration a redeclaration conflicts with (REQ-3420).
    pub fn with_related(
        mut self,
        file: FileId,
        range: text_size::TextRange,
        message: impl Into<SmolStr>,
    ) -> Self {
        let context = self.context.get_or_insert_default();
        let mut related = std::mem::take(&mut context.related).into_vec();
        related.push(RelatedInformation {
            file,
            range,
            message: message.into(),
        });
        context.related = related.into_boxed_slice();
        self
    }

    /// The related locations, empty for most diagnostics.
    pub fn related(&self) -> &[RelatedInformation] {
        self.context.as_ref().map_or(&[], |c| &c.related)
    }

    /// Makes the declarations enclosing `offset`, not the diagnostic's own
    /// range, decide its suppression (builder-style).
    pub fn with_suppression_at(mut self, offset: text_size::TextSize) -> Self {
        self.context.get_or_insert_default().suppression_at = Some(offset);
        self
    }

    /// The offset whose enclosing declarations decide the diagnostic's
    /// suppression: the one [`Self::with_suppression_at`] set, else its start.
    pub fn suppression_offset(&self) -> text_size::TextSize {
        self.context
            .as_ref()
            .and_then(|c| c.suppression_at)
            .unwrap_or(self.range.start())
    }

    /// Uses the compiler names of `kind` for this occurrence, while retaining
    /// its own Vlie code, message, and configuration (REQ-3427).
    pub fn with_counterpart_of(mut self, kind: DiagnosticKind) -> Self {
        let counterpart = kind.counterpart();
        if counterpart != self.kind.counterpart() {
            self.context.get_or_insert_default().counterpart = Some(counterpart);
        } else if let Some(context) = &mut self.context {
            context.counterpart = None;
        }
        self
    }

    /// The compiler counterpart of this occurrence, normally its code's.
    pub fn counterpart(&self) -> Counterpart {
        self.context
            .as_ref()
            .and_then(|c| c.counterpart)
            .unwrap_or_else(|| self.kind.counterpart())
    }

    /// Whether a Kotlin `@Suppress` entry silences this occurrence at `base`.
    /// Compiler names use its counterpart, and the other names use its code.
    pub fn suppressed_by_kotlinc_or_code(&self, name: &str, base: Severity) -> bool {
        self.kind
            .suppressed_by_kotlinc_counterpart_or_code(self.counterpart(), name, base)
    }

    /// Makes this emission one that `stage` reports, in place of its code's
    /// own stage (builder-style, ADR-0414).
    pub fn with_javac_stage(mut self, stage: JavacStage) -> Self {
        if Some(stage) != self.kind.javac_stage() {
            self.context.get_or_insert_default().javac_stage = Some(stage);
        }
        self
    }

    /// The javac stage that reports this emission: the one
    /// [`Self::with_javac_stage`] set, else its code's, or `None` when the
    /// stage follows the query that emitted it (ADR-0414).
    pub fn javac_stage(&self) -> Option<JavacStage> {
        self.context
            .as_ref()
            .and_then(|c| c.javac_stage)
            .or(self.kind.javac_stage())
    }

    /// Records the rewrite a quickfix code action applies, `text` in place of `range`
    /// (builder-style). It is no part of the message.
    pub fn with_replacement(mut self, replacement: TextReplacement) -> Self {
        self.context.get_or_insert_default().replacement = Some(replacement);
        self
    }

    /// The rewrite [`Self::with_replacement`] recorded, if any.
    pub fn replacement(&self) -> Option<&TextReplacement> {
        self.context.as_ref().and_then(|c| c.replacement.as_ref())
    }

    /// Records that javac reports this diagnostic at `offset`, outside the
    /// start of its own range, such as a modifier error javac reports at the
    /// declaration's name (builder-style, ADR-0530).
    pub fn with_reported_at(mut self, offset: text_size::TextSize) -> Self {
        if offset != self.range.start() {
            self.context.get_or_insert_default().reported_at = Some(offset);
        }
        self
    }

    /// The offset at which javac reports this diagnostic: the one
    /// [`Self::with_reported_at`] set, else its start.
    pub fn reported_at(&self) -> text_size::TextSize {
        self.context
            .as_ref()
            .and_then(|c| c.reported_at)
            .unwrap_or(self.range.start())
    }

    /// Records that javac's parser stands at the token starting at `offset`
    /// when it makes this check, past the construct it checks
    /// (builder-style). It orders the errors of a parse and is no position
    /// the diagnostic is reported at.
    pub fn with_checked_at(mut self, offset: text_size::TextSize) -> Self {
        self.context.get_or_insert_default().checked_at = Some(offset);
        self
    }

    /// The offset [`Self::with_checked_at`] set, or `None` for a diagnostic
    /// javac finds where it reports it.
    pub fn checked_at(&self) -> Option<text_size::TextSize> {
        self.context.as_ref().and_then(|c| c.checked_at)
    }

    /// Records that javac makes this check before it attributes the tree it
    /// reports at (builder-style). It decides which error of a position is
    /// kept and shows in no output.
    pub fn with_before_attribution(mut self) -> Self {
        self.context.get_or_insert_default().before_attribution = true;
        self
    }

    /// Whether [`Self::with_before_attribution`] marked this diagnostic.
    pub fn before_attribution(&self) -> bool {
        self.context.as_ref().is_some_and(|c| c.before_attribution)
    }

    /// Returns the machine-readable code string (e.g., `"J01065"`).
    pub fn code(&self) -> &'static str {
        self.kind.code()
    }

    /// Returns the human-readable diagnostic message.
    ///
    /// Substitutes each `args[i]` for the `{i}` placeholder in the kind's
    /// message template, scanning the template once so an argument's own text
    /// is never substituted again (REQ-3423). A placeholder with no argument
    /// stays as written. Allocates only when `args` is non-empty.
    pub fn message(&self) -> Cow<'static, str> {
        let template = self.kind.message();
        if self.args.is_empty() {
            return Cow::Borrowed(template);
        }
        let mut rendered = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(open) = rest.find('{') {
            rendered.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            let arg = (digits > 0 && after[digits..].starts_with('}'))
                .then(|| after[..digits].parse::<usize>().ok())
                .flatten()
                .and_then(|i| self.args.get(i));
            match arg {
                Some(arg) => {
                    rendered.push_str(arg);
                    rest = &after[digits + 1..];
                }
                None => {
                    rendered.push('{');
                    rest = after;
                }
            }
        }
        rendered.push_str(rest);
        Cow::Owned(rendered)
    }
}

/// Panics, in a build with debug assertions, when the check `check` emitted
/// a diagnostic in `emitted` whose kind its declared `codes` leave out.
///
/// A driver runs a check only while configuration enables one of its codes
/// (REQ-3915), and counts its executions by them, so a code a check emits
/// without declaring it runs ungated and uncounted. Each driver calls this
/// on the diagnostics every visit adds, so any test that runs the check
/// catches the omission.
pub fn debug_assert_declared_codes(check: &str, codes: &[DiagnosticKind], emitted: &[Diagnostic]) {
    if cfg!(debug_assertions)
        && let Some(undeclared) = emitted.iter().find(|d| !codes.contains(&d.kind))
    {
        panic!(
            "check {check} emitted {} ({:?}), which its codes() leave out",
            undeclared.kind.code(),
            undeclared.kind
        );
    }
}
