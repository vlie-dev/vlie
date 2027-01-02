// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa tracked queries for parsing and diagnostics.
//!
//! Provides [`ParseResult`], [`diet_cst`], [`full_cst`],
//! and the diagnostic phase queries [`lexer_diagnostics`], [`parser_diagnostics`],
//! [`full_parser_diagnostics`], [`syntax_check_diagnostics`], and
//! [`syntax_diagnostics`].
//!
//! See `project/specs/SPC-0470-parse-queries.md` for
//! the phase boundaries this module implements.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_runtime::counters::AnalysisPhase;
use vlie_salsa::{Db, Language, SourceFile};
use vlie_syntax::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::ParseMode;
use crate::analysis::{ParentMap, builtin_syntax_checks, run_enabled_checks};
use vlie_lexing::lexer::Lexed;
use vlie_lexing::token_cache::{Edit as TokenEdit, TokenCache, TokenSnapshot};

pub use vlie_syntax::ParseResult;

/// The one lex of a file's current text, which [`lexer_diagnostics`],
/// [`diet_cst`] and [`full_cst`] share (REQ-6215). On a single ranged
/// open-document edit, reuses the incrementally updated token snapshot carried
/// on `SourceFile::reparse_base` when its base matches the previous revision's
/// content hash; otherwise lexes from scratch. A body reparse reads its body's
/// tokens from it.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn lexed(db: &dyn Db, file: SourceFile) -> Arc<TokenSnapshot> {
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
        Language::Java => vlie_lexing::lexer::java::token_stream(content).into(),
        Language::Kotlin | Language::KotlinScript => {
            vlie_lexing::lexer::kotlin::token_stream(content).into()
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
    vlie_runtime::phase_spans::phase_span(AnalysisPhase::Parsing, || {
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

/// How many errors the lexer and the parser report in `content`, the text of
/// the file at `path`. The parser reports none where the lexer already
/// reported a fault, so only both together tell whether an edit adds one.
pub fn text_error_count(path: &str, content: &str, language: Language) -> usize {
    let lexed = lex_text(content, language);
    let parse = parse_lexed(path, content, &lexed, language, ParseMode::Full);
    lexed.diagnostics.len() + parse.errors.len()
}

/// [`text_error_count`] of `file`'s current text.
pub fn file_error_count(db: &dyn Db, file: SourceFile) -> usize {
    lexed(db, file).diagnostics().len() + full_cst(db, file).errors.len()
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
        Language::Java => vlie_parser_java::parse_java_at_lexed_raw(path, content, lexed, mode),
        Language::Kotlin => vlie_parser_kotlin::parse_kotlin_lexed_raw(content, lexed, mode),
        Language::KotlinScript => {
            vlie_parser_kotlin::parse_kotlin_script_lexed_raw(content, lexed, mode)
        }
        Language::Unknown | Language::Scala | Language::Groovy | Language::Clojure => {
            ParseResult::empty()
        }
    }
}

/// Sorts `diagnostics` by position, then code, and keeps every one of them
/// (REQ-1273).
/// Sort diagnostics deterministically by range then diagnostic code.
pub fn sorted(mut diagnostics: Vec<Diagnostic>) -> Arc<[Diagnostic]> {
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
fn with_undecodable(undecodable: &vlie_core::Undecodable, lexed: &[Diagnostic]) -> Vec<Diagnostic> {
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
                d.kind.default_severity() != vlie_diagnostics::Severity::Error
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
    vlie_runtime::phase_spans::phase_span(AnalysisPhase::SemanticChecks, || {
        crate::counters::SYNTAX_CHECK_FILES.incr();
        let root = parse.cst();
        let parent_map = ParentMap::build(&root);
        let target_versions = vlie_salsa::resolve_target_versions(db, file.file_id(db));
        let enabled = |kind| check_enabled(db, file, kind);
        let mut diagnostics = run_enabled_checks(
            &root,
            &parent_map,
            file.file_id(db),
            language,
            checks,
            target_versions,
            &enabled,
        );
        // A check can emit several codes after one of them is explicitly
        // enabled. Apply the per-package policy to each doclint finding.
        diagnostics.retain(|diagnostic| {
            diagnostic.kind.doclint_group().is_none() || enabled(diagnostic.kind)
        });
        Arc::from(diagnostics)
    })
}

/// Whether the configured check runs for this parsed source file. The
/// build's package-specific doclint policy resolves the declared name only
/// when the earlier configuration and group decisions require it.
pub fn check_enabled(db: &dyn Db, file: SourceFile, kind: DiagnosticKind) -> bool {
    vlie_salsa::check_enabled_in_package(db, file.file_id(db), kind, || {
        java_declared_package(db, file)
    })
}

#[salsa::tracked(returns(clone))]
fn java_declared_package(db: &dyn Db, file: SourceFile) -> String {
    java_package_name(&diet_cst(db, file).cst())
}

/// The name segments of a Java package declaration or Kotlin package
/// directive. Package annotations are outside the direct name segments.
/// Java's Unicode escapes and Kotlin's identifier backticks are decoded
/// here, where the syntax language is known.
pub fn package_name_segments(node: &SyntaxNode) -> impl Iterator<Item = SmolStr> + '_ {
    node.children_with_tokens()
        .filter_map(|element| match element {
            rowan::NodeOrToken::Node(node)
                if matches!(
                    node.kind(),
                    SyntaxKind::NAME
                        | SyntaxKind::NAME_REF
                        | SyntaxKind::KT_NAME
                        | SyntaxKind::KT_NAME_REF
                ) =>
            {
                node.children_with_tokens()
                    .filter_map(|element| element.into_token())
                    .find(|token| token.kind() == SyntaxKind::IDENT)
            }
            rowan::NodeOrToken::Token(token) if token.kind() == SyntaxKind::IDENT => Some(token),
            _ => None,
        })
        .map(|token| crate::identifier_token_name(&token))
}

/// The declared Java package of a source-file CST, or the empty name for
/// the unnamed package.
fn java_package_name(root: &SyntaxNode) -> String {
    let Some(package) = root
        .children()
        .find(|node| node.kind() == SyntaxKind::PACKAGE_DECL)
    else {
        return String::new();
    };
    let mut name = String::new();
    for segment in package_name_segments(&package) {
        if !name.is_empty() {
            name.push('.');
        }
        name.push_str(segment.as_str());
    }
    name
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
    let mut versions = None;
    let mut target_versions = || {
        *versions.get_or_insert_with(|| vlie_salsa::resolve_target_versions(db, file.file_id(db)))
    };
    for error in parser_errors.iter() {
        // A semicolon before an import is an error from Java 21 and a
        // warning below it (JLS 7.3), and the parse can't know the release.
        if error.kind == DiagnosticKind::JExtraneousSemicolon
            && target_versions().java < vlie_core::JavaVersion::V21
        {
            let kind = DiagnosticKind::JExtraneousSemicolonBeforeImport;
            if check_enabled(db, file, kind) {
                vlie_runtime::counters::record_check(kind);
                let mut warning = error.clone();
                warning.kind = kind;
                diagnostics.push(staged(warning, JavacStage::Syntax));
            }
            continue;
        }
        // The parse can't know the compiler that builds the file.
        let change = match error.kind {
            DiagnosticKind::KDuplicateSuspendModifier => {
                Some(vlie_core::KotlincChange::RepeatedSuspendInType)
            }
            DiagnosticKind::KNullableTypeMultiple => {
                Some(vlie_core::KotlincChange::RedundantNullable)
            }
            _ => None,
        };
        if change.is_some_and(|change| !target_versions().kotlinc_has(change)) {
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
            vlie_runtime::counters::record_check(DiagnosticKind::KNullableTypeMultiple);
        }
        diagnostics.push(staged(error.clone(), JavacStage::Syntax));
    }
    // javac's log keeps one error at each offset, and a token a check finds
    // missing yields to the error the parser found there first.
    let parser_offsets: FxHashSet<TextSize> =
        parser_errors.iter().map(Diagnostic::reported_at).collect();
    diagnostics.extend(
        syntax_check_diagnostics(db, file)
            .iter()
            .filter(|d| !(d.range.is_empty() && parser_offsets.contains(&d.reported_at())))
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
    let _stage =
        vlie_runtime::stage_spans::stage_span("parse", "diet_cst", || (file.trace_path(db), None));
    reparse_from_base(db, file, ParseMode::Diet)
        .unwrap_or_else(|| run_parser(db, file, ParseMode::Diet))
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
        vlie_runtime::stage_spans::stage_span("parse", "full_cst", || (file.trace_path(db), None));
    // Observe actual execution, including parses forced by unrelated features.
    // Neither the timing nor the observation cache participates in the query result.
    db.full_parse_observations()
        .measure(file.file_id(db), file.content_hash(db), || {
            vlie_runtime::alloc_stats::measure_allocs(
                vlie_runtime::alloc_stats::Phase::Parse,
                || {
                    reparse_from_base(db, file, ParseMode::Full)
                        .unwrap_or_else(|| run_parser(db, file, ParseMode::Full))
                },
            )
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
    content_hash: vlie_core::ContentHash,
    language: Language,
) -> Option<Arc<TokenSnapshot>> {
    let cached = base.tokens.as_deref()?;
    if base.language != language
        || cached.language != language
        || content_hash.is_unknown()
        || cached.content_hash != content_hash
        || cached.base_content_hash.is_unknown()
        || cached.base_content_hash != vlie_core::ContentHash::of(&base.old_text)
    {
        return None;
    }
    if !Arc::ptr_eq(&cached.source, content) && cached.source.as_ref() != content.as_ref() {
        return None;
    }
    if !base_leads_to_content(base, content) {
        return None;
    }
    from_salsa_snapshot(cached)
}

/// Convert a Salsa-free [`TokenSnapshot`] into owned Salsa input data without
/// copying `source`, `tokens`, `offsets`, or `diagnostics`.
fn to_salsa_snapshot(
    snapshot: &TokenSnapshot,
    base_content_hash: vlie_core::ContentHash,
    content_hash: vlie_core::ContentHash,
) -> Option<vlie_salsa::TokenCacheSnapshot> {
    let checkpoints = snapshot.encode_checkpoints()?;
    Some(vlie_salsa::TokenCacheSnapshot {
        base_content_hash,
        content_hash,
        language: snapshot.language(),
        source: Arc::clone(snapshot.source_arc()),
        tokens: Arc::clone(snapshot.tokens_arc()),
        offsets: Arc::clone(snapshot.offsets_arc()),
        diagnostics: Arc::clone(snapshot.diagnostics_arc()),
        checkpoints,
    })
}

/// Reconstruct a validated [`TokenSnapshot`] from owned Salsa input data.
fn from_salsa_snapshot(cached: &vlie_salsa::TokenCacheSnapshot) -> Option<Arc<TokenSnapshot>> {
    TokenSnapshot::from_raw_parts(
        cached.language,
        Arc::clone(&cached.source),
        Arc::clone(&cached.tokens),
        Arc::clone(&cached.offsets),
        Arc::clone(&cached.diagnostics),
        &cached.checkpoints,
    )
}

/// Incrementally update `old_lex` across `edit` when `old_hash` matches
/// `old_text` and the edit coordinates fit in `u32`.
fn updated_token_snapshot(
    old_lex: &Arc<TokenSnapshot>,
    old_text: &Arc<str>,
    old_hash: vlie_core::ContentHash,
    new_text: &Arc<str>,
    new_hash: vlie_core::ContentHash,
    edit: &crate::TextEdit,
) -> Option<Arc<vlie_salsa::TokenCacheSnapshot>> {
    if old_hash.is_unknown() || old_hash != vlie_core::ContentHash::of(old_text) {
        return None;
    }
    let token_edit = TokenEdit::of(edit)?;
    let mut cache = TokenCache::from_snapshot(Arc::clone(old_lex));
    let _ = cache.edit(Arc::clone(new_text), &[token_edit]);
    to_salsa_snapshot(cache.snapshot(), old_hash, new_hash).map(Arc::new)
}

/// The incremental `mode` parse of `file` from its reparse base, or `None`
/// when it has none, the base doesn't lead to the file's text or the reparser
/// declines.
///
/// A Java module descriptor is never spliced: it has no bodies to reparse, and
/// its tree is the module entry point's, not a compilation unit's.
fn reparse_from_base(db: &dyn Db, file: SourceFile, mode: ParseMode) -> Option<ParseResult> {
    let base = file.reparse_base(db)?;
    if file.language(db) == Language::Java && crate::is_java_module_info_path(file.path(db)) {
        return None;
    }
    if base.language != file.language(db) || !base_leads_to_content(&base, file.content(db)) {
        return None;
    }
    let edit = crate::TextEdit::new(base.edit_range, base.inserted.clone());
    let (old_green, old_errors) = match mode {
        ParseMode::Full => (&base.green, &base.errors),
        ParseMode::Diet => (&base.diet_green, &base.diet_errors),
    };
    let tokens = lexed(db, file);
    let (green, errors) =
        crate::incremental_reparse(old_green, old_errors, &base.old_text, &edit, &tokens, mode)?;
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
    let new_hash = vlie_core::ContentHash::of(&new_text);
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

/// The diet tree memo's default capacity, matching its `lru` attribute, and
/// what `[analysis] diet_trees` overrides.
const DIET_CAPACITY: usize = vlie_core::config_defaults::DIET_TREES;

/// Keep at most `trees` diet trees in memory, or every tree when `trees` is
/// `0`, as `[analysis] diet_trees` asks.
pub fn set_diet_capacity(db: &mut dyn Db, trees: usize) {
    diet_cst::set_lru_capacity(db, trees);
}

/// Size this crate's memo capacities for `budget`.
///
/// See [`vlie_core::MemoBudget::Pool`] for why the pool term is sized not
/// to change anything at today's core counts.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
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
