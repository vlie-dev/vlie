// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The invalidation test (REQ-9880, REQ-3003, ADR-0442): an edit inside one
//! document's method body, one that changes the body's length, re-executes
//! no query keyed by another document, for every request class, in Java and
//! Kotlin.
//!
//! The database logs each query it executes. Every request class runs on
//! the unedited document once to warm it, the other document's body
//! changes, and the classes run again: a query keyed by the unedited file,
//! or by one of its bodies, that executes again recomputed a result the
//! edit couldn't change.

use std::sync::Arc;

use parking_lot::Mutex;
use rowan::{TextRange, TextSize};
use salsa::plumbing::AsId;
use vlie_salsa::{Language, SourceFile, TestDb};
use vlie_service::document::SyntaxDocument;

type Logs = Arc<Mutex<Option<Vec<String>>>>;

/// Run every request class on `file` at `at`, an identifier inside it, and
/// return which of the requests that resolve the identifier found it.
fn run_every_class(db: &TestDb, file: SourceFile, at: TextSize) -> [(&'static str, bool); 3] {
    let db = db.db();
    let document = SyntaxDocument::File(file);
    let content = file.content(db);
    let whole = TextRange::up_to(TextSize::of(content.as_ref()));
    // Syntax.
    vlie_service::document_symbols(db, &document);
    vlie_service::folding_ranges(db, &document);
    vlie_service::selection_ranges(db, &document, &[at]);
    // One document's semantics.
    let definition = !vlie_service::definition(db, file, at).is_empty();
    vlie_service::type_definition(db, file, at);
    vlie_service::highlights(db, &document, at);
    vlie_service::inlay_hints::inlay_hints(db, file, whole, Default::default());
    vlie_service::lenses::code_lenses(db, file);
    vlie_service::semantic_tokens(db, &document);
    vlie_analysis::all_diagnostics(db, file);
    // Typing.
    vlie_service::completion(db, file, at);
    vlie_service::signature_help(db, file, at);
    let hover = vlie_service::hover(db, file, at).is_some();
    // Workspace.
    let symbol = vlie_service::symbol_at(db, file, at);
    if let Some(symbol) = &symbol {
        vlie_service::find_references(db, symbol, true);
    }
    [
        ("symbol_at", symbol.is_some()),
        ("definition", definition),
        ("hover", hover),
    ]
}

/// The name of the query a logged event executes.
fn query_name(event: &str) -> &str {
    let after = event.split("database_key:").nth(1).unwrap_or(event).trim();
    after.split(['(', ' ']).next().unwrap_or(after)
}

/// The keys that name `file` or one of its bodies, as a logged query's key
/// spells them.
fn keys_of(db: &TestDb, file: SourceFile) -> Vec<String> {
    let mut keys = vec![format!("({:?})", file.as_id())];
    for function in vlie_hir::all_file_functions(db.db(), file) {
        keys.push(format!("({:?})", function.as_id()));
    }
    keys
}

/// The logged queries keyed by one of `keys`, emptying the log.
fn reexecuted(logs: &Logs, keys: &[String]) -> Vec<String> {
    let logged = logs.lock().take().unwrap_or_default();
    logged
        .into_iter()
        .filter(|event| keys.iter().any(|key| event.contains(key.as_str())))
        .collect()
}

/// A query keyed by `file` that reads every workspace file's text, which
/// an edit to any other file therefore re-executes.
#[salsa::tracked]
fn reads_every_file(db: &dyn vlie_salsa::Db, file: SourceFile) -> usize {
    let _ = file.content(db);
    db.workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|id| db.lookup_file(id))
        .map(|other| other.content(db).len())
        .sum()
}

/// The two documents of each language: one edited inside its first
/// method's body, and one that doesn't use it, with an identifier to ask
/// about. The edit changes the body's length, so every declaration after
/// it, a second method, an annotated member, a defaulted parameter and a
/// sibling class, moves in the file while staying the same declaration.
fn cases() -> [(
    Language,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
); 2] {
    [
        (
            Language::Java,
            "import java.util.List;\n\
             class Edited {\n\
             \x20   int f() { return 1; }\n\
             \x20   @Deprecated int g(@SuppressWarnings(\"x\") int p) { return p; }\n\
             \x20   List<String> names;\n\
             }\n\
             enum Mode { ON(1), OFF(2); Mode(int v) {} }\n",
            "import java.util.List;\n\
             class Edited {\n\
             \x20   int f() { int longer = 2; longer += 40; return longer; }\n\
             \x20   @Deprecated int g(@SuppressWarnings(\"x\") int p) { return p; }\n\
             \x20   List<String> names;\n\
             }\n\
             enum Mode { ON(1), OFF(2); Mode(int v) {} }\n",
            "class Other { int count; int g() { return count + 1; } }\n",
            "count + 1",
        ),
        (
            Language::Kotlin,
            "import kotlin.math.max\n\
             class Edited {\n\
             \x20   fun f(): Int { return 1 }\n\
             \x20   @Deprecated(\"old\") fun g(x: Int = 2): Int = max(x, 1)\n\
             \x20   val names: List<String> = emptyList()\n\
             }\n\
             enum class Mode(val v: Int) { ON(1), OFF(2) }\n",
            "import kotlin.math.max\n\
             class Edited {\n\
             \x20   fun f(): Int {\n\
             \x20       val longer = 2\n\
             \x20       return longer + 40\n\
             \x20   }\n\
             \x20   @Deprecated(\"old\") fun g(x: Int = 2): Int = max(x, 1)\n\
             \x20   val names: List<String> = emptyList()\n\
             }\n\
             enum class Mode(val v: Int) { ON(1), OFF(2) }\n",
            "class Other {\n    val count = 1\n    fun g(): Int { return count + 1 }\n}\n",
            "count + 1",
        ),
    ]
}

/// REQ-9880: an edit to one document's method body re-executes no query
/// keyed by the other document, for every request class.
#[test]
fn an_edit_recomputes_nothing_for_another_document() {
    for (language, edited, after, other, needle) in cases() {
        let logs: Logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        db.db_mut()
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let edited_file = db.add_file_lang(edited, language).0;
        let other_file = db.add_file_lang(other, language).0;
        db.seal_workspace();
        let at = TextSize::from(other.find(needle).unwrap() as u32);
        let keys = keys_of(&db, other_file);
        // The warm run resolves the identifier and executes queries the
        // keys name, or the second run's empty match would prove nothing.
        *logs.lock() = Some(Vec::new());
        for (request, found) in run_every_class(&db, other_file, at) {
            assert!(found, "{language:?}: {request} found nothing at {needle:?}");
        }
        let warmed = reexecuted(&logs, &keys);
        assert!(
            !warmed.is_empty(),
            "{language:?}: no executed query matches the keys {keys:?}"
        );
        db.set_file_text(edited_file, after);
        *logs.lock() = Some(Vec::new());
        run_every_class(&db, other_file, at);
        let leaked = reexecuted(&logs, &keys);
        assert!(leaked.is_empty(), "{language:?}: {leaked:#?}");
    }
}

/// The test's own check: a query keyed by the other document that reads
/// the edited one is caught.
#[test]
fn a_query_that_reads_the_edited_document_is_caught() {
    for (language, edited, after, other, _) in cases() {
        let logs: Logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        db.db_mut()
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let edited_file = db.add_file_lang(edited, language).0;
        let other_file = db.add_file_lang(other, language).0;
        db.seal_workspace();
        reads_every_file(db.db(), other_file);
        let keys = keys_of(&db, other_file);
        db.set_file_text(edited_file, after);
        *logs.lock() = Some(Vec::new());
        reads_every_file(db.db(), other_file);
        assert!(!reexecuted(&logs, &keys).is_empty(), "{language:?}");
    }
}

/// An edit to a doc comment, one that changes the file's length before the
/// annotations and declarations after it, re-executes no query that reads
/// the file's declarations.
#[test]
fn a_doc_comment_edit_recomputes_no_semantic_query() {
    let java = |header: &str, doc: &str| {
        format!(
            "{header}import java.util.List;\n\
             class Edited {{\n\
             \x20   /** Counts.{doc} */\n\
             \x20   @Deprecated int f(@SuppressWarnings(\"x\") int p) {{ return p; }}\n\
             \x20   List<String> names;\n\
             \x20   int g() {{ return f(1); }}\n\
             }}\n"
        )
    };
    let kotlin = |header: &str, doc: &str| {
        format!(
            "{header}import kotlin.math.max\n\
             class Edited {{\n\
             \x20   /** Counts.{doc} */\n\
             \x20   @Deprecated(\"old\") fun f(x: Int = 2): Int = max(x, 1)\n\
             \x20   fun g(): Int = f(1)\n\
             }}\n"
        )
    };
    type Render<'a> = &'a dyn Fn(&str, &str) -> String;
    let cases: [(Language, Render, &str); 2] = [
        (Language::Java, &java, "f(1"),
        (Language::Kotlin, &kotlin, "f(1"),
    ];
    for (language, render, needle) in cases {
        let logs: Logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        db.db_mut()
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let before = render("", "");
        let file = db.add_file_lang(&before, language).0;
        db.seal_workspace();
        let at = TextSize::from(before.find(needle).unwrap() as u32);
        let keys = keys_of(&db, file);
        for (request, found) in run_every_class(&db, file, at) {
            assert!(found, "{language:?}: {request} found nothing");
        }
        // A longer doc comment shifts every declaration after it.
        db.set_file_text(file, &render("", " More words, which are longer."));
        *logs.lock() = Some(Vec::new());
        run_every_class(&db, file, at);
        let ran = reexecuted(&logs, &keys);
        // The queries that read the declarations `ItemTree` holds, and
        // not the positions a body's tree carries, stay memoized.
        let semantic: Vec<_> = ran
            .iter()
            .filter(|event| {
                matches!(
                    query_name(event),
                    "inference"
                        | "file_import_map"
                        | "resolution_diagnostics"
                        | "lookup_class_decl"
                )
            })
            .collect();
        assert!(semantic.is_empty(), "{language:?}: {semantic:#?}");
    }
}
