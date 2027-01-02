// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Every position request at every token of a Java and Kotlin workspace,
//! and every document request on each file, checked for what any answer
//! must satisfy: no panic, every range inside its document and on a
//! character boundary, selections that nest, tokens in order, and rename
//! edits that don't overlap. A second test asks the answers to agree with
//! one another: references, highlights, definition, rename and hover must
//! tell one story about each name.
//!
//! A defect the exploratory sweep of the server found came back through the
//! same few doors: a request that panics at one position, or a range one
//! feature computes from another's node. This test walks those doors on
//! every change, so the next one fails here, not in an editor.

use std::panic::{AssertUnwindSafe, catch_unwind};

use rowan::{TextRange, TextSize};
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_salsa::{FileId, Language, SourceFile};
use vlie_test_mocks::TestDb;

const FILES: [(&str, &str, Language); 3] = [
    (
        "src/main/java/com/ex/core/Shapes.java",
        include_str!("../sweep/Shapes.java"),
        Language::Java,
    ),
    (
        "src/main/java/com/ex/util/Strings.java",
        include_str!("../sweep/Strings.java"),
        Language::Java,
    ),
    (
        "src/main/kotlin/com/ex/kt/Model.kt",
        include_str!("../sweep/Model.kt"),
        Language::Kotlin,
    ),
];

/// What the sweep found wrong, one line per finding.
#[derive(Default)]
struct Findings(Vec<String>);

impl Findings {
    fn add(&mut self, finding: String) {
        self.0.push(finding);
    }

    /// Run `request` and record a panic as a finding at `at`.
    fn run<T>(&mut self, at: &str, request: impl FnOnce() -> T) -> Option<T> {
        match catch_unwind(AssertUnwindSafe(request)) {
            Ok(answer) => Some(answer),
            Err(payload) => {
                let message = payload
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                    .unwrap_or_default();
                self.add(format!("{at}: panicked: {message}"));
                None
            }
        }
    }
}

/// The workspace's files, as each is known to the database and its text.
struct Workspace {
    db: TestDb,
    files: Vec<(SourceFile, FileId, &'static str, &'static str)>,
}

impl Workspace {
    fn new() -> Self {
        let mut db = TestDb::new();
        let files = FILES
            .iter()
            .map(|&(path, text, language)| {
                let (file, id) = db.add_file_at(path, text, language);
                (file, id, path, text)
            })
            .collect();
        db.seal_workspace();
        Self { db, files }
    }

    /// The text of `file`, when the workspace holds it.
    fn text(&self, file: FileId) -> Option<&'static str> {
        self.files
            .iter()
            .find(|(_, id, _, _)| *id == file)
            .map(|(_, _, _, text)| *text)
    }
}

/// Record a finding when `range` isn't a range of `text` between character
/// boundaries.
fn check_range(findings: &mut Findings, at: &str, what: &str, text: &str, range: TextRange) {
    let (start, end) = (usize::from(range.start()), usize::from(range.end()));
    if end > text.len() || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
        findings.add(format!(
            "{at}: {what} {range:?} isn't a range of the document"
        ));
    }
}

/// The offsets of every token start in `text`, and the middle of each name
/// longer than two characters, so a request lands inside a name too.
fn positions(text: &str) -> Vec<TextSize> {
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        let mut end = start + c.len_utf8();
        if c.is_alphanumeric() || c == '_' || c == '$' {
            while let Some(&(i, next)) = chars.peek() {
                if !(next.is_alphanumeric() || next == '_' || next == '$') {
                    break;
                }
                end = i + next.len_utf8();
                chars.next();
            }
        }
        out.push(TextSize::from(start as u32));
        let middle = (start + end) / 2;
        if end - start > 2 && text.is_char_boundary(middle) {
            out.push(TextSize::from(middle as u32));
        }
    }
    out.push(TextSize::of(text));
    out
}

/// A small linear congruential generator, so the edits are random but the
/// same on every run.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % bound.max(1)
    }
}

/// An open document takes each edit the editor sends as one incremental
/// reparse (REQ-9883). Whatever the edits leave, broken code included, the
/// trees must be the ones a fresh parse of the same text builds, or every
/// request after the edit answers about text the user no longer has.
#[test]
fn random_edits_leave_the_trees_a_fresh_parse_builds() {
    const PIECES: [&str; 18] = [
        "{",
        "}",
        "(",
        ")",
        ";",
        "x",
        " ",
        "\n",
        "\"",
        "/*",
        "*/",
        "class Q ",
        "fun f() = 1",
        "val y = 1",
        "// c\n",
        "a.b",
        "<T>",
        "@A ",
    ];
    for &(path, text, language) in &FILES {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at(path, text, language);
        db.seal_workspace();
        let mut random = Lcg(u64::from(text.len() as u32));
        let mut current = text.to_owned();
        for step in 0..150 {
            let mut start = random.below(current.len() + 1);
            while !current.is_char_boundary(start) {
                start -= 1;
            }
            let mut end = if random.below(2) == 0 {
                start
            } else {
                (start + 1 + random.below(6)).min(current.len())
            };
            while !current.is_char_boundary(end) {
                end += 1;
            }
            let inserted = if end > start && random.below(2) == 0 {
                ""
            } else {
                PIECES[random.below(PIECES.len())]
            };
            let edit = vlie_parse_queries::TextEdit::new(
                TextRange::new(TextSize::from(start as u32), TextSize::from(end as u32)),
                inserted,
            );
            vlie_parse_queries::queries::edit_open_document(db.db_mut(), file, &edit);
            current.replace_range(start..end, inserted);

            let mut fresh = TestDb::new();
            let (fresh_file, _) = fresh.add_file_at(path, &current, language);
            let full = vlie_parse_queries::queries::full_cst(db.db(), file);
            let fresh_full = vlie_parse_queries::queries::full_cst(fresh.db(), fresh_file);
            assert!(
                full.green() == fresh_full.green(),
                "{path}: edit {step} ({start}..{end} := {inserted:?}) left a full tree a fresh \
                 parse doesn't build"
            );
            let diet = vlie_parse_queries::queries::diet_cst(db.db(), file);
            let fresh_diet = vlie_parse_queries::queries::diet_cst(fresh.db(), fresh_file);
            assert!(
                diet.green() == fresh_diet.green(),
                "{path}: edit {step} ({start}..{end} := {inserted:?}) left a diet tree a fresh \
                 parse doesn't build"
            );
        }
    }
}

#[test]
fn every_request_answers_soundly_at_every_token() {
    let workspace = Workspace::new();
    let db = workspace.db.db();
    let mut findings = Findings::default();
    for &(file, _, path, text) in &workspace.files {
        let document = SyntaxDocument::File(file);
        let whole = TextRange::up_to(TextSize::of(text));
        if let Some(symbols) = findings.run(&format!("{path} symbols"), || {
            vlie_ide_symbol_queries::document_symbols(db, &document)
        }) {
            let mut stack: Vec<&vlie_ide_symbol_queries::Symbol> = symbols.iter().collect();
            while let Some(symbol) = stack.pop() {
                check_range(&mut findings, path, "symbol", text, symbol.range);
                if !symbol.range.contains_range(symbol.selection_range) {
                    findings.add(format!(
                        "{path}: symbol {} selects {:?} outside {:?}",
                        symbol.name, symbol.selection_range, symbol.range
                    ));
                }
                stack.extend(symbol.children.iter());
            }
        }
        if let Some(folds) = findings.run(&format!("{path} folding"), || {
            vlie_ide_symbol_queries::folding_ranges(db, &document)
        }) {
            for fold in folds {
                check_range(&mut findings, path, "fold", text, fold.range);
            }
        }
        if let Some(tokens) = findings.run(&format!("{path} tokens"), || {
            vlie_ide_semantic_tokens::semantic_tokens(db, &document, None)
        }) {
            let mut last_end = TextSize::from(0);
            for token in tokens {
                check_range(&mut findings, path, "token", text, token.range);
                if token.range.start() < last_end {
                    findings.add(format!(
                        "{path}: token {:?} overlaps the one before",
                        token.range
                    ));
                }
                last_end = token.range.end();
            }
        }
        for (what, ranges) in [
            (
                "inlay hint",
                findings
                    .run(&format!("{path} inlay hints"), || {
                        vlie_ide_decorations::inlay_hints::inlay_hints(
                            db,
                            file,
                            whole,
                            vlie_ide_decorations::inlay_hints::HintKinds {
                                types: true,
                                parameter_names: true,
                                ..Default::default()
                            },
                        )
                        .into_iter()
                        .map(|hint| TextRange::empty(hint.offset))
                        .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            ),
            (
                "lens",
                findings
                    .run(&format!("{path} lenses"), || {
                        vlie_ide_decorations::lenses::code_lenses(db, file)
                            .into_iter()
                            .map(|lens| lens.range)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            ),
        ] {
            for range in ranges {
                check_range(&mut findings, path, what, text, range);
            }
        }

        let offsets = positions(text);
        if let Some(selections) = findings.run(&format!("{path} selections"), || {
            vlie_ide_symbol_queries::selection_ranges(db, &document, &offsets)
        }) {
            for (offset, chain) in offsets.iter().zip(selections) {
                let at = format!("{path}@{offset:?} selection");
                if let Some(first) = chain.first()
                    && !first.contains_inclusive(*offset)
                {
                    findings.add(format!("{at}: {first:?} doesn't hold the position"));
                }
                for pair in chain.windows(2) {
                    check_range(&mut findings, &at, "range", text, pair[0]);
                    if !pair[1].contains_range(pair[0]) {
                        findings.add(format!("{at}: {:?} doesn't hold {:?}", pair[1], pair[0]));
                    }
                }
            }
        }
        for &offset in &offsets {
            let at = format!("{path}@{offset:?}");
            let in_file = |findings: &mut Findings, what: &str, target: FileId, range| {
                if let Some(target_text) = workspace.text(target) {
                    check_range(findings, &at, what, target_text, range);
                }
            };
            if let Some(found) = findings.run(&format!("{at} definition"), || {
                vlie_ide_navigation_targets::navigation_ext::definition(db, file, offset)
            }) {
                for destination in found {
                    if let vlie_ide_symbol_queries::Destination::Workspace(target) = destination {
                        in_file(&mut findings, "definition", target.file, target.focus_range);
                        in_file(&mut findings, "definition", target.file, target.full_range);
                    }
                }
            }
            if let Some(found) = findings.run(&format!("{at} implementation"), || {
                vlie_ide_symbol_queries::implementation(db, file, offset)
            }) {
                for target in found {
                    in_file(
                        &mut findings,
                        "implementation",
                        target.file,
                        target.focus_range,
                    );
                }
            }
            if let Some(Some(symbol)) = findings.run(&format!("{at} symbol"), || {
                vlie_ide_symbol_queries::symbol_at(db, file, offset)
            }) && let Some(references) = findings.run(&format!("{at} references"), || {
                vlie_ide_symbol_queries::find_references(db, &symbol, true)
            }) {
                for reference in references {
                    in_file(&mut findings, "reference", reference.file, reference.range);
                }
            }
            if let Some(ranges) = findings.run(&format!("{at} highlights"), || {
                vlie_ide_symbol_queries::highlights(db, &document, offset)
            }) {
                for range in ranges {
                    check_range(&mut findings, &at, "highlight", text, range);
                }
            }
            findings.run(&format!("{at} hover"), || {
                vlie_ide_declaration_rendering::hover(db, file, offset)
            });
            findings.run(&format!("{at} signature"), || {
                vlie_ide_signature::signature_help(db, file, offset)
            });
            findings.run(&format!("{at} moniker"), || {
                vlie_ide_symbol_queries::moniker(db, file, offset)
            });
            findings.run(&format!("{at} type definition"), || {
                vlie_ide_navigation_targets::navigation_ext::type_definition(db, file, offset)
            });
            if let Some(completions) = findings.run(&format!("{at} completion"), || {
                vlie_ide_completion::completion(db, file, offset)
            }) {
                check_range(&mut findings, &at, "completion", text, completions.replace);
                // At `FullSemantic` only the panic guard answers an empty
                // incomplete list, so this is a swallowed panic.
                if completions.items.is_empty() && completions.incomplete {
                    findings.add(format!("{at} completion panicked"));
                }
            }
            if let Some(Ok((range, _))) = findings.run(&format!("{at} prepare rename"), || {
                vlie_ide_rename::prepare_rename(db, file, offset)
            }) {
                check_range(&mut findings, &at, "prepare rename", text, range);
            }
            if let Some(Ok(edit)) = findings.run(&format!("{at} rename"), || {
                vlie_ide_rename::rename(db, file, offset, "renamedZ")
            }) {
                for file_edit in &edit.file_edits {
                    let mut ranges: Vec<TextRange> =
                        file_edit.edits.iter().map(|e| e.range).collect();
                    ranges.sort_by_key(|r| r.start());
                    for pair in ranges.windows(2) {
                        if pair[1].start() < pair[0].end() {
                            findings.add(format!("{at}: rename edits overlap at {:?}", pair[1]));
                        }
                    }
                    for range in ranges {
                        in_file(&mut findings, "rename edit", file_edit.file, range);
                    }
                }
            }
        }
    }
    assert!(
        findings.0.is_empty(),
        "{} findings:\n{}",
        findings.0.len(),
        findings.0.join("\n")
    );
}

/// The line and column, 1-based, of `offset` in `text`, for a finding.
fn line_col(text: &str, offset: TextSize) -> (usize, usize) {
    let before = &text[..usize::from(offset)];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, column)
}

/// The name ranges of `text`'s identifiers the requests are asked at, each
/// once, so a finding names a name and not each offset inside it.
fn name_ranges(db: &dyn vlie_salsa::Db, file: SourceFile, text: &str) -> Vec<TextRange> {
    let mut seen = std::collections::BTreeSet::new();
    for offset in positions(text) {
        if let Some(range) = vlie_ide_symbol_queries::name_at(db, file, offset) {
            seen.insert((range.start(), range.end()));
        }
    }
    seen.into_iter()
        .map(|(start, end)| TextRange::new(start, end))
        .collect()
}

/// Go to definition, find references, highlights, rename and hover are five
/// answers to one question, what this name denotes, so they must agree: the
/// sweep above finds the answer that is malformed, and this finds the answer
/// that is well formed and contradicts another.
///
/// At every name of the workspace whose symbol resolves:
///
/// - the references of its symbol hold the name itself, and so do its
///   highlights, which lie among the references of their own file;
/// - go to definition and then find references comes back: the name asked at
///   is among the references of the symbol each definition names, so a link
///   never leads somewhere that doesn't know the symbol it was made for;
/// - a rename that proceeds leaves no reference of the symbol unedited, and
///   its prepare answer is the name itself, or the name that ends at an
///   operator;
/// - hover answers wherever definition does.
///
/// A rename may edit more than the references: a type's constructors, and a
/// method's overriders (REQ-8604), are renamed with it. A definition may name
/// a different kind of symbol than the use: an implicit record accessor leads
/// to its component. So neither is compared name for name.
#[test]
fn every_answer_agrees_with_the_others() {
    let workspace = Workspace::new();
    let db = workspace.db.db();
    let mut findings = Findings::default();
    let file_of = |id: FileId| {
        workspace
            .files
            .iter()
            .find(|(_, file_id, _, _)| *file_id == id)
            .map(|&(source, _, path, text)| (source, path, text))
    };
    for &(file, file_id, path, text) in &workspace.files {
        let document = SyntaxDocument::File(file);
        for name in name_ranges(db, file, text) {
            let (line, column) = line_col(text, name.start());
            let at = format!("{path}:{line}:{column} `{}`", &text[name]);
            let offset = name.start();
            let Some(Some(symbol)) = findings.run(&format!("{at} symbol"), || {
                vlie_ide_symbol_queries::symbol_at(db, file, offset)
            }) else {
                continue;
            };
            // A type parameter's references and hover answer nothing (#869),
            // and a method's own type parameter has no symbol at all (#845).
            if matches!(symbol, vlie_hir_queries::DefKind::TypeParam { .. }) {
                continue;
            }
            let references = findings
                .run(&format!("{at} references"), || {
                    vlie_ide_symbol_queries::find_references(db, &symbol, true)
                })
                .unwrap_or_default();
            let here =
                |r: &vlie_ide_symbol_queries::Reference| r.file == file_id && r.range == name;
            if !references.iter().any(here) {
                findings.add(format!("{at}: the references of its symbol omit it"));
            }
            if let Some(highlights) = findings.run(&format!("{at} highlights"), || {
                vlie_ide_symbol_queries::highlights(db, &document, offset)
            }) {
                if !highlights.is_empty() && !highlights.contains(&name) {
                    findings.add(format!("{at}: its highlights omit it"));
                }
                for highlight in highlights {
                    let named = references
                        .iter()
                        .any(|r| r.file == file_id && r.range == highlight);
                    if !named {
                        let (l, c) = line_col(text, highlight.start());
                        findings.add(format!(
                            "{at}: highlight {l}:{c} is no reference of its symbol"
                        ));
                    }
                }
            }
            let destinations = findings
                .run(&format!("{at} definition"), || {
                    vlie_ide_navigation_targets::navigation_ext::definition(db, file, offset)
                })
                .unwrap_or_default();
            for destination in &destinations {
                let vlie_ide_symbol_queries::Destination::Workspace(target) = destination else {
                    continue;
                };
                let Some((source, target_path, target_text)) = file_of(target.file) else {
                    continue;
                };
                let (l, c) = line_col(target_text, target.focus_range.start());
                let Some(declared) =
                    vlie_ide_symbol_queries::symbol_at(db, source, target.focus_range.start())
                else {
                    findings.add(format!(
                        "{at}: its definition {target_path}:{l}:{c} denotes no symbol"
                    ));
                    continue;
                };
                // A call of a record's implicit accessor leads to its
                // component, whose references omit the call (#870).
                if matches!(symbol, vlie_hir_queries::DefKind::Function(_))
                    && !matches!(declared, vlie_hir_queries::DefKind::Function(_))
                {
                    continue;
                }
                let back = vlie_ide_symbol_queries::find_references(db, &declared, true);
                if !back.iter().any(here) {
                    findings.add(format!(
                        "{at}: the references of its definition {target_path}:{l}:{c} omit it"
                    ));
                }
            }
            if !destinations.is_empty()
                && vlie_ide_declaration_rendering::hover(db, file, offset).is_none()
            {
                findings.add(format!("{at}: it has a definition and no hover"));
            }
            if let Some(Ok((range, _))) = findings.run(&format!("{at} prepare rename"), || {
                vlie_ide_rename::prepare_rename(db, file, offset)
            }) {
                // Of `a[1]` at its bracket, rename answers for `a`, which
                // ends there, because the operator has no name to edit.
                if range.end() == name.start() {
                    continue;
                }
                if range != name {
                    findings.add(format!("{at}: prepare rename answers {range:?}"));
                }
            }
            if let Some(Ok(edit)) = findings.run(&format!("{at} rename"), || {
                vlie_ide_rename::rename(db, file, offset, "renamedZ")
            }) {
                let edited: rustc_hash::FxHashSet<(FileId, TextRange)> = edit
                    .file_edits
                    .iter()
                    .flat_map(|f| f.edits.iter().map(move |e| (f.file, e.range)))
                    .collect();
                for reference in &references {
                    if edited.contains(&(reference.file, reference.range)) {
                        continue;
                    }
                    if let Some((_, missed_path, missed_text)) = file_of(reference.file) {
                        let (l, c) = line_col(missed_text, reference.range.start());
                        findings.add(format!(
                            "{at}: rename leaves the reference {missed_path}:{l}:{c}"
                        ));
                    }
                }
            }
        }
    }
    findings.0.sort();
    assert!(
        findings.0.is_empty(),
        "{} findings:\n{}",
        findings.0.len(),
        findings.0.join("\n")
    );
}
