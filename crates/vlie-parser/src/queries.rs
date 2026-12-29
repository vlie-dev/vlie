// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa tracked queries for parsing and diagnostics.
//!
//! Provides [`ParseResult`], [`diet_cst`], [`full_cst`], [`expanded_cst`],
//! and the diagnostic phase queries [`lexer_diagnostics`], [`parser_diagnostics`],
//! [`full_parser_diagnostics`], [`syntax_check_diagnostics`], and
//! [`syntax_diagnostics`].
//!
//! See `project/specs/SPC-0470-parse-queries.md` for
//! the phase boundaries this module implements.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::counters::AnalysisPhase;
use vlie_common::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_salsa::{Db, Language, SourceFile};

use crate::analysis::{ParentMap, builtin_syntax_checks, run_enabled_checks};
use crate::lexer::Lexed;
use crate::parser::{parse_java_at_lexed, parse_kotlin_lexed, parse_kotlin_script_lexed};
use crate::token_cache::{Edit as TokenEdit, TokenCache, TokenSnapshot};
use crate::{ParseMode, SyntaxNode as ParserSyntaxNode};

/// Result of a parse query: a green tree plus parser diagnostics.
///
/// Stores [`rowan::GreenNode`] (which is `Send + Sync`) rather than
/// [`crate::SyntaxNode`] because Rowan syntax nodes are `!Send + !Sync`.
/// Call [`ParseResult::cst()`] to obtain a [`crate::SyntaxNode`] when needed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseResult {
    green: Arc<rowan::GreenNode>,
    pub errors: Arc<[Diagnostic]>,
}

impl ParseResult {
    pub fn new(green: rowan::GreenNode, errors: Arc<[Diagnostic]>) -> Self {
        Self {
            green: Arc::new(green),
            errors,
        }
    }

    pub fn empty() -> Self {
        let green = rowan::GreenNode::new(
            rowan::SyntaxKind(0),
            std::iter::empty::<rowan::NodeOrToken<rowan::GreenNode, rowan::GreenToken>>(),
        );
        Self {
            green: Arc::new(green),
            errors: Arc::from([]),
        }
    }

    /// Get the concrete syntax tree root node.
    pub fn cst(&self) -> ParserSyntaxNode {
        ParserSyntaxNode::new_root((*self.green).clone())
    }

    /// Get the underlying green node (for incremental reparsing).
    pub fn green(&self) -> &rowan::GreenNode {
        &self.green
    }
}

/// The one lex of a file's current text, which [`lexer_diagnostics`],
/// [`diet_cst`] and [`full_cst`] share (REQ-6215). On a single ranged
/// open-document edit, reuses the incrementally updated token snapshot carried
/// on `SourceFile::reparse_base` when its base matches the previous revision's
/// content hash; otherwise lexes from scratch. A body reparse lexes only its
/// own slice and doesn't read it.
#[salsa::tracked(lru = 128, returns(clone))]
fn lexed(db: &dyn Db, file: SourceFile) -> Arc<TokenSnapshot> {
    let content = file.content(db);
    let content_hash = file.content_hash(db);
    let language = file.language(db);
    if let Some(base) = file.reparse_base(db)
        && let Some(snapshot) = snapshot_from_reparse_base(&base, content, content_hash, language)
    {
        return snapshot;
    }
    TokenSnapshot::lex(language, Arc::clone(content))
}

fn lex_text(content: &str, language: Language) -> Lexed {
    match language {
        Language::Java => crate::lexer::java::token_stream(content).into(),
        Language::Kotlin | Language::KotlinScript => {
            crate::lexer::kotlin::token_stream(content).into()
        }
        Language::Unknown | Language::Scala | Language::Groovy | Language::Clojure => {
            Lexed::empty()
        }
    }
}

/// Parse `file`'s current text in `mode` from its shared lex.
fn run_parser(db: &dyn Db, file: SourceFile, mode: ParseMode) -> ParseResult {
    // Read the lex outside the parsing span, which times the parser alone.
    let snapshot = lexed(db, file);
    let lexed = Lexed::from_snapshot(&snapshot);
    match mode {
        ParseMode::Full => crate::counters::FULL_PARSES.incr(),
        ParseMode::Diet => crate::counters::DIET_PARSES.incr(),
    }
    vlie_common::phase_spans::phase_span(AnalysisPhase::Parsing, || {
        parse_lexed(
            file.path(db),
            file.content(db),
            &lexed,
            file.language(db),
            mode,
        )
    })
}

/// Parses `content` of the file at `path`, outside any database. A Java file
/// named `module-info.java` takes the module entry point, in either mode
/// (REQ-9002). A language Vlie has no parser for gives [`ParseResult::empty`].
pub fn parse_text(path: &str, content: &str, language: Language, mode: ParseMode) -> ParseResult {
    parse_lexed(path, content, &lex_text(content, language), language, mode)
}

/// [`parse_text`] over `lexed`, the lex of `content` in `language`.
fn parse_lexed(
    path: &str,
    content: &str,
    lexed: &Lexed,
    language: Language,
    mode: ParseMode,
) -> ParseResult {
    match language {
        Language::Java => {
            let parse = parse_java_at_lexed(path, content, lexed, mode);
            ParseResult::new(parse.green().clone(), parse.errors().into())
        }
        Language::Kotlin => {
            let parse = parse_kotlin_lexed(content, lexed, mode);
            ParseResult::new(parse.green().clone(), parse.errors().into())
        }
        Language::KotlinScript => {
            let parse = parse_kotlin_script_lexed(content, lexed, mode);
            ParseResult::new(parse.green().clone(), parse.errors().into())
        }
        Language::Unknown | Language::Scala | Language::Groovy | Language::Clojure => {
            ParseResult::empty()
        }
    }
}

/// Sorts `diagnostics` by position, then code, and keeps every one of them
/// (REQ-1273).
fn sorted(mut diagnostics: Vec<Diagnostic>) -> Arc<[Diagnostic]> {
    diagnostics.sort_by_key(|d| (d.range.start(), d.code()));
    Arc::from(diagnostics)
}

/// Lexer-emitted diagnostics for a file.
///
/// Lexing is identical for diet and full parse modes, so this query reads the
/// lex both of them parse from rather than either parse query's output. It is
/// the cheapest diagnostic phase and is safe to run for every file, including
/// background indexing.
///
/// A Java file's byte sequences its encoding couldn't map come first, as
/// `J00033` at the U+FFFD that stands for each (REQ-4074): javac's decoder
/// reports them before the scanner reads the text, and javac keeps one error
/// per position, so the lexer's own error at such a position, `J00001` for
/// the U+FFFD in code, isn't reported (REQ-4076).
#[salsa::tracked(lru = 128, returns(clone))]
pub fn lexer_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let diagnostics = Arc::clone(lexed(db, file).diagnostics_arc());
    if file.language(db) == Language::Java
        && let Some(undecodable) = file.undecodable(db)
    {
        return Arc::from(with_undecodable(&undecodable, &diagnostics));
    }
    diagnostics
}

/// `J00033` for each of `undecodable`'s sequences, then each of `lexed`
/// except an error at a position a sequence is reported at.
fn with_undecodable(
    undecodable: &vlie_common::Undecodable,
    lexed: &[Diagnostic],
) -> Vec<Diagnostic> {
    let replacement = TextSize::of('\u{FFFD}');
    let mut diagnostics: Vec<Diagnostic> = undecodable
        .sequences
        .iter()
        .map(|sequence| {
            let start = TextSize::from(sequence.offset);
            Diagnostic::with_args(
                DiagnosticKind::IllegalCharForEncoding,
                TextRange::at(start, replacement),
                [SmolStr::new(sequence.hex()), undecodable.encoding.clone()],
            )
        })
        .collect();
    // The sequences are in text order, so their starts are sorted.
    let reported: Vec<TextSize> = diagnostics.iter().map(|d| d.range.start()).collect();
    diagnostics.extend(
        lexed
            .iter()
            .filter(|d| {
                d.kind.default_severity() != vlie_common::Severity::Error
                    || reported.binary_search(&d.range.start()).is_err()
            })
            .cloned(),
    );
    diagnostics
}

/// Parser-emitted diagnostics for a file.
///
/// Built on [`diet_cst`], not [`full_cst`]: background indexing must
/// never trigger a full parse, only the declaration-only diet parse it
/// already needs for `item_tree`. Open files get the complete picture
/// (including body-level parser errors) via [`syntax_diagnostics`], which
/// is built on `full_cst` instead.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn parser_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    diet_cst(db, file).errors
}

/// Parser-emitted diagnostics for a file, read from the full parse.
///
/// An errors-only projection over [`full_cst`]: the diagnostics compare equal
/// across edits that change the tree but not the errors, so Salsa backdates
/// the value and [`syntax_diagnostics`] doesn't re-run (REQ-8153). Unlike
/// [`parser_diagnostics`] it includes body-level parser errors, so it is for
/// open or explicitly requested files only.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn full_parser_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    full_cst(db, file).errors
}

/// Built-in syntax analysis diagnostics for a file.
///
/// Runs the per-language built-in [`SyntaxCheck`](crate::analysis::SyntaxCheck)
/// registry over the full CST. Callers must restrict this query to open or
/// explicitly requested files — it is not safe to run on every file in a
/// large workspace on every keystroke.
///
/// A check that reports only a configurable diagnostic runs only when the
/// resolved configuration leaves that diagnostic on (REQ-3915). Asking reads
/// the configuration inside this query, so changing it re-runs the query.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn syntax_check_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let language = file.language(db);
    let checks = builtin_syntax_checks(language);
    if checks.is_empty() {
        return Arc::from([]);
    }
    let parse = full_cst(db, file);
    vlie_common::phase_spans::phase_span(AnalysisPhase::SemanticChecks, || {
        crate::counters::SYNTAX_CHECK_FILES.incr();
        let root = parse.cst();
        let parent_map = ParentMap::build(&root);
        let target_versions = vlie_salsa::resolve_target_versions(db, file.file_id(db));
        Arc::from(run_enabled_checks(
            &root,
            &parent_map,
            file.file_id(db),
            language,
            checks,
            target_versions,
            &|kind| vlie_salsa::check_enabled(db, file.file_id(db), kind),
        ))
    })
}

/// Phase 0 diagnostic aggregation for open files.
///
/// Combines [`lexer_diagnostics`], full-parse-based parser diagnostics, and
/// [`syntax_check_diagnostics`], then sorts them, keeping every one
/// (REQ-1273). Unlike [`parser_diagnostics`], the parser diagnostics here
/// come from the full parse, through [`full_parser_diagnostics`], so
/// body-level parser errors are included — this query is for open/requested
/// files only, which already pay for a full parse. It reads the parse only
/// through that projection, so an edit that leaves the three diagnostic
/// streams unchanged leaves this result reused (REQ-8153).
///
/// The parser finds a redundant nullable marker (`T??`, K12012) while it
/// builds the tree, which has to happen whatever the configuration says, so
/// the finding costs nothing extra. Its check is the decision to report it,
/// made here against the resolved configuration (REQ-3915); the parse itself
/// never reads the configuration, so its tree stays the same under any
/// setting.
///
/// Each Java finding carries the javac stage that reports it (ADR-0414): the
/// one its code or its emission names, else the stage of the list it comes
/// from, so a rewrite here keeps the stage of the finding it rewrites.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn syntax_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let java = file.language(db) == Language::Java;
    let staged = |d: Diagnostic, stage: JavacStage| {
        if java && d.javac_stage().is_none() {
            d.with_javac_stage(stage)
        } else {
            d
        }
    };
    let mut diagnostics = Vec::new();
    diagnostics.extend(
        lexer_diagnostics(db, file)
            .iter()
            .map(|d| staged(d.clone(), JavacStage::Lexer)),
    );
    let parser_errors = full_parser_diagnostics(db, file);
    let mut redundant_nullable = None;
    let mut java_version = None;
    for error in parser_errors.iter() {
        // A semicolon before an import is an error from Java 21 and a
        // warning below it (JLS 7.3), and the parse can't know the release.
        if error.kind == DiagnosticKind::JExtraneousSemicolon
            && *java_version.get_or_insert_with(|| {
                vlie_salsa::resolve_target_versions(db, file.file_id(db)).java
            }) < vlie_common::JavaVersion::V21
        {
            let kind = DiagnosticKind::JExtraneousSemicolonBeforeImport;
            if vlie_salsa::check_enabled(db, file.file_id(db), kind) {
                vlie_common::counters::record_check(kind);
                let mut warning = error.clone();
                warning.kind = kind;
                diagnostics.push(staged(warning, JavacStage::Syntax));
            }
            continue;
        }
        if error.kind == DiagnosticKind::KNullableTypeMultiple {
            let report = *redundant_nullable.get_or_insert_with(|| {
                vlie_salsa::check_enabled(
                    db,
                    file.file_id(db),
                    DiagnosticKind::KNullableTypeMultiple,
                )
            });
            if !report {
                continue;
            }
            vlie_common::counters::record_check(DiagnosticKind::KNullableTypeMultiple);
        }
        diagnostics.push(staged(error.clone(), JavacStage::Syntax));
    }
    // javac's log keeps one error at each offset, and a token a check finds
    // missing yields to the error the parser found there first.
    let parser_reports_at = |d: &Diagnostic| {
        parser_errors
            .iter()
            .any(|error| error.reported_at() == d.reported_at())
    };
    diagnostics.extend(
        syntax_check_diagnostics(db, file)
            .iter()
            .filter(|d| !(d.range.is_empty() && parser_reports_at(d)))
            .map(|d| staged(d.clone(), JavacStage::Attribution)),
    );
    sorted(diagnostics)
}

/// Diet-parse a source file (declarations only, bodies elided).
///
/// When the file's last change was one edit of an open document inside one
/// skipped body, only that body's stub is re-lexed and spliced into the
/// previous diet tree (REQ-9912). The result equals a fresh diet parse either
/// way (REQ-1039).
///
/// Its memo is bounded (REQ-9897): a closed file keeps its item tree and
/// drops its diet tree when evicted, and parses it again if a query needs it.
#[salsa::tracked(lru = 1024, returns(clone))]
pub fn diet_cst(db: &dyn Db, file: SourceFile) -> ParseResult {
    let content = file.content(db);
    let language = file.language(db);
    let path = file.path(db);
    let _stage =
        vlie_common::stage_spans::stage_span("parse", "diet_cst", || (path.as_str(), None));
    if let Some(base) = file.reparse_base(db)
        && let Some(parse) = reparse_from(
            &base,
            path,
            content,
            file.content_hash(db),
            language,
            ParseMode::Diet,
        )
    {
        return parse;
    }
    run_parser(db, file, ParseMode::Diet)
}

/// Full-parse a source file (complete CST with all method bodies).
///
/// When the file's last change was one edit of an open document, and that
/// edit lies inside one method or function body, only that body is reparsed
/// and spliced into the previous tree (REQ-9883). The result equals a fresh
/// parse of the same text either way (REQ-1039).
#[salsa::tracked(lru = 64, returns(clone))]
pub fn full_cst(db: &dyn Db, file: SourceFile) -> ParseResult {
    let _stage =
        vlie_common::stage_spans::stage_span("parse", "full_cst", || (file.trace_path(db), None));
    // Observe actual execution, including parses forced by unrelated features.
    // Neither the timing nor the observation cache participates in the query result.
    db.full_parse_observations()
        .measure(file.file_id(db), file.content_hash(db), || {
            vlie_common::alloc_stats::measure_allocs(vlie_common::alloc_stats::Phase::Parse, || {
                let content = file.content(db);
                let language = file.language(db);
                let path = file.path(db);
                if let Some(base) = file.reparse_base(db)
                    && let Some(parse) = reparse_from(
                        &base,
                        path,
                        content,
                        file.content_hash(db),
                        language,
                        ParseMode::Full,
                    )
                {
                    return parse;
                }
                run_parser(db, file, ParseMode::Full)
            })
        })
}

/// Whether applying `base.edit_range` and `base.inserted` to `base.old_text`
/// produces `content` byte-for-byte.
fn base_leads_to_content(base: &vlie_salsa::ReparseBase, content: &str) -> bool {
    let start = usize::from(base.edit_range.start());
    let end = usize::from(base.edit_range.end());
    let Some(removed) = end.checked_sub(start) else {
        return false;
    };
    let Some(remaining) = base.old_text.len().checked_sub(removed) else {
        return false;
    };
    let Some(expected_len) = remaining.checked_add(base.inserted.len()) else {
        return false;
    };
    let Some(inserted_end) = start.checked_add(base.inserted.len()) else {
        return false;
    };
    expected_len == content.len()
        && base
            .old_text
            .get(..start)
            .is_some_and(|prefix| content.get(..start) == Some(prefix))
        && content.get(start..inserted_end) == Some(&*base.inserted)
        && base
            .old_text
            .get(end..)
            .is_some_and(|suffix| content.get(inserted_end..) == Some(suffix))
}

/// Reuse the incrementally updated token snapshot carried on `base` when it
/// matches the current file content, content hash, language, and previous
/// revision's content hash.
fn snapshot_from_reparse_base(
    base: &vlie_salsa::ReparseBase,
    content: &Arc<str>,
    content_hash: vlie_common::ContentHash,
    language: Language,
) -> Option<Arc<TokenSnapshot>> {
    let cached = base.tokens.as_deref()?;
    if base.language != language
        || cached.language != language
        || content_hash.is_unknown()
        || cached.content_hash != content_hash
        || cached.base_content_hash.is_unknown()
        || cached.base_content_hash != vlie_common::ContentHash::of(&base.old_text)
    {
        return None;
    }
    if !Arc::ptr_eq(&cached.source, content) && cached.source.as_ref() != content.as_ref() {
        return None;
    }
    if !base_leads_to_content(base, content) {
        return None;
    }
    TokenSnapshot::from_salsa_snapshot(cached)
}

/// Incrementally update `old_lex` across `edit` when `old_hash` matches
/// `old_text` and the edit coordinates fit in `u32`.
fn updated_token_snapshot(
    old_lex: &Arc<TokenSnapshot>,
    old_text: &Arc<str>,
    old_hash: vlie_common::ContentHash,
    new_text: &Arc<str>,
    new_hash: vlie_common::ContentHash,
    edit: &crate::TextEdit,
) -> Option<Arc<vlie_salsa::TokenCacheSnapshot>> {
    if old_hash.is_unknown() || old_hash != vlie_common::ContentHash::of(old_text) {
        return None;
    }
    let old_start = u32::from(edit.range.start());
    let old_end = u32::from(edit.range.end());
    let new_len = u32::try_from(edit.new_text.len()).ok()?;
    let token_edit = TokenEdit {
        old_start,
        old_end,
        new_start: old_start,
        new_len,
    };
    let mut cache = TokenCache::from_snapshot(Arc::clone(old_lex));
    let _ = cache.edit(Arc::clone(new_text), &[token_edit]);
    cache
        .snapshot()
        .to_salsa_snapshot(old_hash, new_hash)
        .map(Arc::new)
}

/// The incremental `mode` parse of `content` from `base`, or `None` when the
/// base doesn't lead to `content` or the reparser declines.
///
/// A Java module descriptor is never spliced: it has no bodies to reparse, and
/// its tree is the module entry point's, not a compilation unit's.
fn reparse_from(
    base: &vlie_salsa::ReparseBase,
    path: &str,
    content: &Arc<str>,
    content_hash: vlie_common::ContentHash,
    language: Language,
    mode: ParseMode,
) -> Option<ParseResult> {
    if language == Language::Java && crate::is_java_module_info_path(path) {
        return None;
    }
    if base.language != language || !base_leads_to_content(base, content) {
        return None;
    }
    let edit = crate::TextEdit::new(base.edit_range, base.inserted.clone());
    let (old_green, old_errors) = match mode {
        ParseMode::Full => (&base.green, &base.errors),
        ParseMode::Diet => (&base.diet_green, &base.diet_errors),
    };
    let snapshot = snapshot_from_reparse_base(base, content, content_hash, language);
    let (green, errors) = crate::parser::reparse::incremental_reparse_with_snapshot(
        old_green,
        old_errors,
        &base.old_text,
        &edit,
        language,
        mode,
        snapshot.as_deref(),
    )?;
    Some(ParseResult::new(green, Arc::from(errors)))
}

/// Apply one edit to an open document, keeping its current full and diet
/// parses and incrementally updated token snapshot as the base the next
/// `lexed`, [`full_cst`], and [`diet_cst`] read from (REQ-6215, REQ-9883,
/// REQ-9912).
///
/// The caller is the change pipeline's handler for an editor's change event,
/// which coalesces the ranged changes of one notification into `edit`. A
/// reload from disk or a whole-document change sets the content directly
/// instead, and clears the base so the next parse starts fresh.
///
/// # Panics
///
/// Panics if the edit range is not within the current text on UTF-8
/// character boundaries. No input is changed in that case.
pub fn edit_open_document<D: Db>(db: &mut D, file: SourceFile, edit: &crate::TextEdit) {
    use salsa::Setter;
    let old_text = file.content(db).clone();
    assert!(
        old_text
            .get(usize::from(edit.range.start())..usize::from(edit.range.end()))
            .is_some(),
        "open-document edit range must be within the current text on UTF-8 character boundaries"
    );
    let old = full_cst(db, file);
    let old_diet = diet_cst(db, file);
    let old_lex = lexed(db, file);
    let old_hash = file.content_hash(db);
    let new_text: Arc<str> = Arc::from(crate::apply_edits(&old_text, std::slice::from_ref(edit)));
    let new_hash = vlie_common::ContentHash::of(&new_text);
    let tokens = updated_token_snapshot(&old_lex, &old_text, old_hash, &new_text, new_hash, edit);
    let base = vlie_salsa::ReparseBase {
        language: file.language(db),
        green: old.green().clone(),
        errors: old.errors.clone(),
        diet_green: old_diet.green().clone(),
        diet_errors: old_diet.errors.clone(),
        old_text,
        edit_range: edit.range,
        inserted: edit.new_text.clone(),
        tokens,
    };
    file.set_reparse_base(db)
        .with_durability(salsa::Durability::LOW)
        .to(Some(Arc::new(base)));
    file.set_content_hash(db)
        .with_durability(salsa::Durability::LOW)
        .to(new_hash);
    file.set_text(db)
        .with_durability(salsa::Durability::LOW)
        .to(vlie_salsa::SourceText::Loaded(new_text));
    db.set_file_durability(file.file_id(db), salsa::Durability::LOW);
    // An editor's text has no bytes, so no sequence of them stays
    // undecodable (REQ-8271).
    if file.raw_undecodable(db).is_some() {
        file.set_raw_undecodable(db)
            .with_durability(salsa::Durability::LOW)
            .to(None);
    }
}

/// Macro expansion query (currently a passthrough).
///
/// Returns the diet-parse result unchanged. Future Groovy AST / Kotlin
/// compiler plugins will replace this with real macro expansion. It holds the
/// same tree as [`diet_cst`], so it shares that query's bound.
#[salsa::tracked(lru = 1024, returns(clone))]
pub fn expanded_cst(db: &dyn Db, file: SourceFile) -> ParseResult {
    diet_cst(db, file)
}

/// Ergonomic trait for parse query access.
///
/// Automatically implemented for any type implementing [`salsa::Database`].
pub trait ParseDb: Db {
    fn diet_cst(&self, file: SourceFile) -> ParseResult;
    fn full_cst(&self, file: SourceFile) -> ParseResult;
    fn expanded_cst(&self, file: SourceFile) -> ParseResult;
    fn lexer_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]>;
    fn parser_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]>;
    fn syntax_check_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]>;
    fn syntax_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]>;
}

impl<T> ParseDb for T
where
    T: Db,
{
    fn diet_cst(&self, file: SourceFile) -> ParseResult {
        diet_cst(self, file)
    }

    fn full_cst(&self, file: SourceFile) -> ParseResult {
        full_cst(self, file)
    }

    fn expanded_cst(&self, file: SourceFile) -> ParseResult {
        expanded_cst(self, file)
    }

    fn lexer_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]> {
        lexer_diagnostics(self, file)
    }

    fn parser_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]> {
        parser_diagnostics(self, file)
    }

    fn syntax_check_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]> {
        syntax_check_diagnostics(self, file)
    }

    fn syntax_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]> {
        syntax_diagnostics(self, file)
    }
}

/// The diet tree memo's default capacity, matching its `lru` attribute, and
/// what `[analysis] diet_trees` overrides.
const DIET_CAPACITY: usize = vlie_common::config_defaults::DIET_TREES;

/// Keep at most `trees` diet trees in memory, or every tree when `trees` is
/// `0`, as `[analysis] diet_trees` asks.
pub fn set_diet_capacity(db: &mut dyn Db, trees: usize) {
    diet_cst::set_lru_capacity(db, trees);
    expanded_cst::set_lru_capacity(db, trees);
}

/// Size this crate's memo capacities for `budget`.
///
/// See [`vlie_common::MemoBudget::Pool`] for why the pool term is sized not
/// to change anything at today's core counts.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
    // A full CST is the largest thing any query retains, so it gets the
    // smallest per-worker allowance.
    if let Some(cap) = budget.capacity(64, 4) {
        full_cst::set_lru_capacity(db, cap);
    }
    // Diet trees are read across files, wherever a declaration's location is
    // resolved back to its node, so the allowance is wide enough that a
    // worker's neighborhood of referenced files stays parsed.
    if let Some(cap) = budget.capacity(DIET_CAPACITY, 64) {
        diet_cst::set_lru_capacity(db, cap);
        expanded_cst::set_lru_capacity(db, cap);
    }
    let Some(others) = budget.capacity(128, 8) else {
        return;
    };
    lexed::set_lru_capacity(db, others);
    lexer_diagnostics::set_lru_capacity(db, others);
    parser_diagnostics::set_lru_capacity(db, others);
    full_parser_diagnostics::set_lru_capacity(db, others);
    syntax_check_diagnostics::set_lru_capacity(db, others);
    syntax_diagnostics::set_lru_capacity(db, others);
}

#[cfg(test)]
mod module_dispatch_tests;

#[cfg(test)]
mod token_cache_tests;

#[cfg(test)]
mod trivia_edit_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use salsa::Setter as _;
    use std::sync::Arc;
    use vlie_common::ContentHash;
    use vlie_salsa::{AvailabilityLevel, Language, SourceFile, VlieDatabase};

    fn setup_db() -> VlieDatabase {
        let mut db = VlieDatabase::new();
        db.set_availability(AvailabilityLevel::FullyParsed);
        db
    }

    #[test]
    fn parse_result_empty() {
        let result = ParseResult::empty();
        assert!(result.errors.is_empty());
    }

    #[test]
    fn diet_parse_java_simple() {
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(1);
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from("package com.example; public class Foo {}"),
            ContentHash::of("package com.example; public class Foo {}"),
            Language::Java,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let result = diet_cst(&db, db.lookup_file(file_id).unwrap());
        assert!(result.errors.is_empty());
        assert!(result.cst().text().to_string().contains("Foo"));
    }

    #[test]
    fn diet_parse_kotlin_simple() {
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(2);
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from("package com.example\nclass Foo"),
            ContentHash::of("package com.example\nclass Foo"),
            Language::Kotlin,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let result = diet_cst(&db, db.lookup_file(file_id).unwrap());
        assert!(result.errors.is_empty());
    }

    #[test]
    fn full_parse_java_simple() {
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(3);
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from("package com.example; public class Foo { void bar() {} }"),
            ContentHash::of("package com.example; public class Foo { void bar() {} }"),
            Language::Java,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let result = full_cst(&db, db.lookup_file(file_id).unwrap());
        assert!(result.errors.is_empty());
        assert!(result.cst().text().to_string().contains("bar"));
    }

    /// REQ-6215: the lexer diagnostics and both parse modes share one lex of
    /// each revision of a file.
    #[test]
    fn a_revision_is_lexed_once_for_diagnostics_and_both_parses() {
        let logs = Arc::default();
        let mut db = VlieDatabase::with_logs(Arc::clone(&logs));
        db.set_availability(AvailabilityLevel::FullyParsed);
        for (index, (language, first, second)) in [
            (Language::Java, "class A {}", "class A { '' }"),
            (Language::Kotlin, "class A", "class A { val c = '' }"),
        ]
        .into_iter()
        .enumerate()
        {
            let file_id = vlie_common::FileId::new(index as u32);
            let file = SourceFile::new(
                &db,
                file_id,
                vlie_salsa::SourceText::from(first),
                ContentHash::of(first),
                language,
                smol_str::SmolStr::default(),
            );
            db.insert_file(file_id, file);
            for text in [first, second] {
                file.set_text(&mut db)
                    .to(vlie_salsa::SourceText::from(text));
                *logs.lock() = Some(Vec::new());

                let lexer = lexer_diagnostics(&db, file);
                diet_cst(&db, file);
                full_cst(&db, file);

                let events = logs.lock().take().unwrap_or_default();
                let lexes = events.iter().filter(|e| e.contains("lexed(")).count();
                assert_eq!(lexes, 1, "input: {language:?} {text:?}: {events:?}");
                assert_eq!(lexer.is_empty(), text == first, "input: {text:?}");
            }
        }
    }

    #[test]
    fn expand_macros_passthrough() {
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(4);
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from("package com.example; public class Foo {}"),
            ContentHash::of("package com.example; public class Foo {}"),
            Language::Java,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let expanded = expanded_cst(&db, db.lookup_file(file_id).unwrap());
        let diet = diet_cst(&db, db.lookup_file(file_id).unwrap());

        assert_eq!(expanded.cst().text(), diet.cst().text());
        assert_eq!(expanded.errors.len(), diet.errors.len());
    }

    #[test]
    fn parse_result_empty_is_valid() {
        let result = ParseResult::empty();
        assert!(result.errors.is_empty());
        assert_eq!(result.cst().text().to_string(), "");
    }

    #[test]
    fn diet_parse_returns_errors_for_invalid_syntax() {
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(9);
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from("public class { }"),
            ContentHash::of("public class { }"),
            Language::Java,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let result = diet_cst(&db, db.lookup_file(file_id).unwrap());
        // Should produce CST even with errors
        assert!(!result.cst().text().to_string().is_empty());
    }

    #[test]
    fn full_parse_lru_attribute_is_present() {
        // This test just verifies the LRU attribute compiles.
        // Actual LRU behavior is tested by salsa internals.
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(10);
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from("class Foo {}"),
            ContentHash::of("class Foo {}"),
            Language::Java,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        // Call twice to potentially exercise LRU path
        let _ = full_cst(&db, db.lookup_file(file_id).unwrap());
        let _ = full_cst(&db, db.lookup_file(file_id).unwrap());
    }

    /// Verifies that `ParseResult` equality is structural (tree comparison), not
    /// pointer-based. If `rowan::GreenNode`'s `PartialEq` were pointer-based,
    /// Salsa would fail to backdate identical parse trees, triggering unnecessary
    /// re-computation on every keystroke for unchanged files.
    #[test]
    fn parse_result_equality_is_structural() {
        let source = "package com.example; public class Foo {}";
        let result1 = parse_text("A.java", source, Language::Java, ParseMode::Diet);
        let result2 = parse_text("A.java", source, Language::Java, ParseMode::Diet);

        // Two independent parses of identical source must compare equal so that
        // Salsa can backdate the memoized value without propagating invalidation.
        assert_eq!(
            result1, result2,
            "ParseResult equality must be structural, not pointer-based"
        );

        // A whitespace-only change must also compare equal (diet parse elides bodies).
        let source_ws = "package com.example; public class Foo {   }";
        let result3 = parse_text("A.java", source_ws, Language::Java, ParseMode::Diet);
        // Diet parse may or may not consider whitespace — at minimum, same source = same tree.
        let result4 = parse_text("A.java", source_ws, Language::Java, ParseMode::Diet);
        assert_eq!(
            result3, result4,
            "same whitespace source must produce equal ParseResult"
        );
    }

    fn insert_java(db: &mut VlieDatabase, file_id: u32, content: &str) -> SourceFile {
        insert_file(db, file_id, content, Language::Java)
    }

    fn insert_kotlin(db: &mut VlieDatabase, file_id: u32, content: &str) -> SourceFile {
        insert_file(db, file_id, content, Language::Kotlin)
    }

    fn insert_file(
        db: &mut VlieDatabase,
        file_id: u32,
        content: &str,
        language: Language,
    ) -> SourceFile {
        let id = vlie_common::FileId::new(file_id);
        let sf = SourceFile::new(
            db,
            id,
            vlie_salsa::SourceText::from(content),
            ContentHash::of(content),
            language,
            smol_str::SmolStr::default(),
        );
        db.insert_file(id, sf);
        sf
    }

    #[test]
    fn lexer_diagnostics_reports_invalid_character() {
        let mut db = setup_db();
        let sf = insert_java(&mut db, 20, "class Foo { int x = `; }");

        let diagnostics = lexer_diagnostics(&db, sf);
        assert!(
            !diagnostics.is_empty(),
            "backtick is not valid Java and must produce a lexer diagnostic"
        );
    }

    /// REQ-4074, REQ-4076: each undecodable sequence is `J00033` at its
    /// U+FFFD with its bytes and encoding, and the `J00001` the U+FFFD in
    /// code draws isn't reported; an editor's edit clears them.
    #[test]
    fn lexer_diagnostics_reports_undecodable_bytes_in_place_of_the_lexer_error() {
        use salsa::Setter;
        let mut db = setup_db();
        let text = "class A { int x = 1 \u{fffd}+ 2; }";
        let sf = insert_java(&mut db, 40, text);
        let offset = text.find('\u{fffd}').unwrap() as u32;
        assert!(
            lexer_diagnostics(&db, sf)
                .iter()
                .any(|d| d.kind == DiagnosticKind::JUnexpectedChar),
            "a U+FFFD in code is an illegal character to the lexer"
        );
        let undecodable = vlie_common::Undecodable {
            encoding: SmolStr::new("UTF-8"),
            sequences: Box::from([vlie_common::UndecodableSequence {
                offset,
                bytes: Box::from([0xFEu8].as_slice()),
            }]),
        };
        sf.set_raw_undecodable(&mut db)
            .to(Some(Arc::new(undecodable)));
        let diagnostics = lexer_diagnostics(&db, sf);
        let codes: Vec<&str> = diagnostics.iter().map(|d| d.code()).collect();
        assert_eq!(codes, ["J00033"]);
        assert_eq!(u32::from(diagnostics[0].range.start()), offset);
        assert_eq!(
            diagnostics[0].message(),
            "The bytes FE don't encode a character in UTF-8, so the file reads U+FFFD here. Save the file as UTF-8, or compile it with the encoding it is written in."
        );

        let edit = crate::TextEdit::new(rowan::TextRange::empty(0.into()), " ");
        edit_open_document(&mut db, sf, &edit);
        assert!(
            lexer_diagnostics(&db, sf)
                .iter()
                .all(|d| d.kind != DiagnosticKind::IllegalCharForEncoding)
        );
    }

    #[test]
    fn lexer_diagnostics_empty_for_valid_source() {
        let mut db = setup_db();
        let sf = insert_java(&mut db, 21, "class Foo {}");

        assert!(lexer_diagnostics(&db, sf).is_empty());
    }

    #[test]
    fn parser_diagnostics_is_built_on_diet_parse() {
        let mut db = setup_db();
        // A body-only syntax error is invisible to diet parse (bodies are
        // stubbed out), so parser_diagnostics must not report it — this is
        // the whole point of basing it on diet_cst rather than full_cst.
        let sf = insert_java(&mut db, 22, "class Foo { void bar() { ( } }");

        let diet_errors = diet_cst(&db, sf).errors;
        let parser_diags = parser_diagnostics(&db, sf);
        assert_eq!(parser_diags.len(), diet_errors.len());
        assert_eq!(*parser_diags, *diet_errors);
    }

    #[test]
    fn syntax_check_diagnostics_reports_builtin_check() {
        let mut db = setup_db();
        let sf = insert_java(&mut db, 23, "class Foo { void bar(int... a, int b) {} }");

        let diagnostics = syntax_check_diagnostics(&db, sf);
        assert!(
            !diagnostics.is_empty(),
            "varargs not in last position must be reported by the syntax analysis"
        );
    }

    #[test]
    fn syntax_diagnostics_includes_body_level_parser_errors() {
        let mut db = setup_db();
        // diet_cst stubs the body, so parser_diagnostics misses this error;
        // syntax_diagnostics is built on full_cst and must catch it.
        let sf = insert_java(&mut db, 24, "class Foo { void bar() { ( } }");

        let aggregate = syntax_diagnostics(&db, sf);
        let diet_based = parser_diagnostics(&db, sf);
        assert!(
            aggregate.len() >= diet_based.len(),
            "full-parse-based aggregate must not lose diagnostics diet_cst already finds"
        );
        assert!(
            !aggregate.is_empty(),
            "unmatched paren inside a method body must surface via syntax_diagnostics"
        );
    }

    #[test]
    fn syntax_diagnostics_is_sorted_and_deduplicated_by_phase() {
        let mut db = setup_db();
        let sf = insert_java(&mut db, 25, "class Foo {}");

        let diagnostics = syntax_diagnostics(&db, sf);
        let mut sorted = diagnostics.to_vec();
        sorted.sort_by_key(|d| (d.range.start(), d.code()));
        assert_eq!(*diagnostics, *sorted);
    }

    /// The queries a log names, in execution order.
    fn executed(logs: &Arc<parking_lot::Mutex<Option<Vec<String>>>>, query: &str) -> usize {
        let needle = format!("{query}(");
        logs.lock()
            .as_ref()
            .map(|events| events.iter().filter(|e| e.contains(&needle)).count())
            .unwrap_or(0)
    }

    /// REQ-8153: an edit that changes the tree and leaves the lexer, parser
    /// and validator findings as they were reuses the aggregate.
    #[test]
    fn syntax_diagnostics_is_reused_when_its_inputs_are_unchanged() {
        for (language, name, source) in [
            (
                Language::Java,
                "Reuse.java",
                "class A { void f() { int x = 1; } }\n",
            ),
            (
                Language::Kotlin,
                "Reuse.kt",
                "class A { fun f() { val x = 1 } }\n",
            ),
        ] {
            let logs = Arc::new(parking_lot::Mutex::new(None));
            let mut db = VlieDatabase::with_logs(logs.clone());
            db.set_availability(AvailabilityLevel::FullyParsed);
            let sf = insert_file(&mut db, 40, source, language);
            let before = syntax_diagnostics(&db, sf);
            assert!(before.is_empty(), "{name}: {before:?}");

            // A trailing comment changes the tree and no finding.
            let edited: Arc<str> = Arc::from(format!("{source}// edited\n"));
            sf.set_text(&mut db)
                .to(vlie_salsa::SourceText::Loaded(edited.clone()));
            sf.set_content_hash(&mut db).to(ContentHash::of(&edited));
            *logs.lock() = Some(Vec::new());
            let after = syntax_diagnostics(&db, sf);
            assert_eq!(*after, *before, "{name}");
            assert!(executed(&logs, "full_cst") > 0, "{name}: the edit reparsed");
            assert_eq!(executed(&logs, "full_parser_diagnostics"), 1, "{name}");
            assert_eq!(executed(&logs, "syntax_check_diagnostics"), 1, "{name}");
            assert_eq!(
                executed(&logs, "syntax_diagnostics"),
                0,
                "{name}: unchanged inputs must leave the aggregate reused"
            );
        }
    }

    /// Reuse holds for nonempty values too: a trailing edit after findings
    /// of all three streams leaves each stream's value, and the aggregate,
    /// as they were.
    #[test]
    fn syntax_diagnostics_is_reused_when_nonempty_inputs_are_unchanged() {
        let source = "class A { String s = \"\\q\"; void f(int... a, int b) { int c = ; } }\n";
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = VlieDatabase::with_logs(logs.clone());
        db.set_availability(AvailabilityLevel::FullyParsed);
        let sf = insert_java(&mut db, 43, source);
        assert!(!lexer_diagnostics(&db, sf).is_empty(), "a lexer finding");
        assert!(
            !full_parser_diagnostics(&db, sf).is_empty(),
            "a parser finding"
        );
        assert!(
            !syntax_check_diagnostics(&db, sf).is_empty(),
            "a validator finding"
        );
        let before = syntax_diagnostics(&db, sf);

        let edited: Arc<str> = Arc::from(format!("{source}// edited\n"));
        sf.set_text(&mut db)
            .to(vlie_salsa::SourceText::Loaded(edited.clone()));
        sf.set_content_hash(&mut db).to(ContentHash::of(&edited));
        *logs.lock() = Some(Vec::new());
        let after = syntax_diagnostics(&db, sf);
        assert_eq!(*after, *before);
        assert_eq!(executed(&logs, "full_parser_diagnostics"), 1);
        assert_eq!(executed(&logs, "syntax_check_diagnostics"), 1);
        assert_eq!(executed(&logs, "syntax_diagnostics"), 0);
    }

    /// An edit that changes a finding re-runs the aggregate.
    #[test]
    fn syntax_diagnostics_reruns_when_a_parser_error_changes() {
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = VlieDatabase::with_logs(logs.clone());
        db.set_availability(AvailabilityLevel::FullyParsed);
        let sf = insert_java(&mut db, 41, "class A { void f() { } }\n");
        assert!(syntax_diagnostics(&db, sf).is_empty());

        let edited: Arc<str> = Arc::from("class A { void f() { ( } }\n");
        sf.set_text(&mut db)
            .to(vlie_salsa::SourceText::Loaded(edited.clone()));
        sf.set_content_hash(&mut db).to(ContentHash::of(&edited));
        *logs.lock() = Some(Vec::new());
        assert!(!syntax_diagnostics(&db, sf).is_empty());
        assert_eq!(executed(&logs, "syntax_diagnostics"), 1);
    }

    /// REQ-1837, REQ-1838: the queries background indexing runs never run
    /// the validator or its aggregate; only a request for them does.
    #[test]
    fn indexing_queries_never_run_the_syntax_validator() {
        let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
        let mut db = VlieDatabase::with_logs(logs.clone());
        db.set_availability(AvailabilityLevel::FullyParsed);
        let sf = insert_java(&mut db, 42, "class A { void f(int... a, int b) { } }\n");
        let _ = lexer_diagnostics(&db, sf);
        let _ = parser_diagnostics(&db, sf);
        let _ = diet_cst(&db, sf);
        assert_eq!(executed(&logs, "syntax_check_diagnostics"), 0);
        assert_eq!(executed(&logs, "syntax_diagnostics"), 0);
        assert_eq!(executed(&logs, "full_cst"), 0);

        assert!(!syntax_diagnostics(&db, sf).is_empty());
        assert_eq!(executed(&logs, "syntax_check_diagnostics"), 1);
        assert_eq!(executed(&logs, "syntax_diagnostics"), 1);
    }

    #[test]
    fn lexer_diagnostics_reports_invalid_character_kotlin() {
        let mut db = setup_db();
        let sf = insert_kotlin(&mut db, 26, "class Foo { val x = `; }");

        let diagnostics = lexer_diagnostics(&db, sf);
        assert!(
            !diagnostics.is_empty(),
            "backtick-prefixed garbage is not a valid Kotlin token"
        );
    }

    #[test]
    fn parser_diagnostics_is_built_on_diet_parse_kotlin() {
        let mut db = setup_db();
        let sf = insert_kotlin(&mut db, 27, "class Foo { fun bar() { ( } }");

        let diet_errors = diet_cst(&db, sf).errors;
        let parser_diags = parser_diagnostics(&db, sf);
        assert_eq!(*parser_diags, *diet_errors);
    }

    #[test]
    fn parser_diagnostics_tracks_missing_kotlin_function_body() {
        let mut db = setup_db();
        let header = "class A {\n    fun f(): Int";
        let source = format!("{header}\n}}");
        let sf = insert_kotlin(&mut db, 41, &source);
        let missing_body_ranges = |diagnostics: &[Diagnostic]| {
            diagnostics
                .iter()
                .filter(|d| d.kind == DiagnosticKind::KConcreteFunctionWithoutBody)
                .map(|d| d.range)
                .collect::<Vec<_>>()
        };

        let ranges = missing_body_ranges(&parser_diagnostics(&db, sf));
        assert_eq!(
            ranges.len(),
            1,
            "diet diagnostics must report the missing body"
        );
        assert_eq!(missing_body_ranges(&full_cst(&db, sf).errors), ranges);
        assert_eq!(missing_body_ranges(&syntax_diagnostics(&db, sf)), ranges);

        let body = " = 1";
        let start = TextSize::of(header);
        let insert = crate::TextEdit::new(TextRange::empty(start), body);
        edit_open_document(&mut db, sf, &insert);
        assert!(missing_body_ranges(&parser_diagnostics(&db, sf)).is_empty());

        let remove = crate::TextEdit::new(TextRange::at(start, TextSize::of(body)), "");
        edit_open_document(&mut db, sf, &remove);
        assert_eq!(missing_body_ranges(&parser_diagnostics(&db, sf)), ranges);
    }

    /// javac's error for a rejected `var` array lets it report the `;` missing
    /// past the initializer's own error, and an error the parser found at the
    /// same offset stands for it.
    #[test]
    fn a_rejected_var_array_reports_its_missing_semicolon_once() {
        let mut db = setup_db();
        let mut missing_after = |id: u32, declaration: &str| {
            let source = format!("class A {{ void f() {{ {declaration} }} }}");
            let sf = insert_java(&mut db, id, &source);
            syntax_diagnostics(&db, sf)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::JExpectedSemicolon)
                .map(|d| source[..usize::from(d.range.start())].to_string())
                .map(|before| {
                    before
                        .trim_start_matches("class A { void f() { ")
                        .to_string()
                })
                .collect::<Vec<_>>()
        };

        assert_eq!(missing_after(40, "var a[] = 1 + );"), ["var a[] = 1 +"]);
        assert_eq!(missing_after(41, "var[] a = 1 + );"), ["var[] a = 1 +"]);
        assert_eq!(missing_after(42, "var a[] = {1} int b;"), ["var a[] = {1}"]);
        assert!(missing_after(43, "var a = 1 + );").is_empty());
        assert!(missing_after(44, "var a = 1, b = c.);").is_empty());
        assert!(missing_after(45, "var a[] = {1};").is_empty());
    }

    #[test]
    fn syntax_check_diagnostics_reports_builtin_check_kotlin() {
        let mut db = setup_db();
        // A `val` property cannot declare a setter (K02012).
        let sf = insert_kotlin(
            &mut db,
            28,
            "class Foo { val x: Int = 1\n    set(value) { field = value } }",
        );

        let diagnostics = syntax_check_diagnostics(&db, sf);
        assert!(
            !diagnostics.is_empty(),
            "val with setter must be reported by the Kotlin syntax analysis"
        );
    }

    #[test]
    fn syntax_check_diagnostics_empty_for_languages_without_checks() {
        let mut db = setup_db();
        let sf = insert_file(&mut db, 29, "anything", Language::Unknown);

        assert!(syntax_check_diagnostics(&db, sf).is_empty());
    }

    #[test]
    fn syntax_diagnostics_includes_lexer_diagnostics() {
        let mut db = setup_db();
        let sf = insert_java(&mut db, 30, "class Foo { int x = `; }");

        let aggregate = syntax_diagnostics(&db, sf);
        let lexer_diags = lexer_diagnostics(&db, sf);
        assert!(!lexer_diags.is_empty());
        // The aggregate stamps each Java finding with its javac stage, so a
        // lexer finding is found by its code and range.
        for diag in lexer_diags.iter() {
            assert!(
                aggregate
                    .iter()
                    .any(|d| d.kind == diag.kind && d.range == diag.range),
                "syntax_diagnostics must include every lexer diagnostic"
            );
        }
    }

    #[test]
    fn syntax_diagnostics_keeps_every_finding_of_a_file() {
        use vlie_common::DiagnosticKind;

        let mut db = setup_db();
        let source = format!("class Foo {{ void bar() {{ {} }} }}", "break; ".repeat(150));
        let sf = insert_java(&mut db, 26, &source);

        let breaks = syntax_diagnostics(&db, sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::JBreakOutsideSwitchOrLoop)
            .count();
        assert_eq!(breaks, 150);
    }

    #[test]
    fn sorted_orders_by_range_then_code() {
        use vlie_common::DiagnosticKind;

        let diagnostics = vec![
            Diagnostic::new(
                DiagnosticKind::JUnexpectedChar,
                rowan::TextRange::new(5.into(), 6.into()),
            ),
            Diagnostic::new(
                DiagnosticKind::JPrematureEOF,
                rowan::TextRange::new(0.into(), 1.into()),
            ),
        ];

        let result = sorted(diagnostics);
        assert_eq!(result[0].range.start(), 0.into());
        assert_eq!(result[1].range.start(), 5.into());
    }
}
