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
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_salsa::{Language, SourceFile};
use vlie_test_mocks::TestDb;

type Logs = Arc<Mutex<Option<Vec<String>>>>;

/// Run every request class on `file` at `at`, an identifier inside it, and
/// return which of the requests that resolve the identifier found it.
fn run_every_class(db: &TestDb, file: SourceFile, at: TextSize) -> [(&'static str, bool); 3] {
    let db = db.db();
    let document = SyntaxDocument::File(file);
    let content = file.content(db);
    let whole = TextRange::up_to(TextSize::of(content.as_ref()));
    // Syntax.
    vlie_ide_symbol_queries::document_symbols(db, &document);
    vlie_ide_symbol_queries::folding_ranges(db, &document);
    vlie_ide_symbol_queries::selection_ranges(db, &document, &[at]);
    // One document's semantics.
    let definition =
        !vlie_ide_navigation_targets::navigation_ext::definition(db, file, at).is_empty();
    vlie_ide_navigation_targets::navigation_ext::type_definition(db, file, at);
    vlie_ide_symbol_queries::highlights(db, &document, at);
    vlie_ide_decorations::inlay_hints::inlay_hints(db, file, whole, Default::default());
    vlie_ide_decorations::lenses::code_lenses(db, file);
    vlie_ide_semantic_tokens::semantic_tokens(db, &document, None);
    vlie_analysis::all_diagnostics(db, file);
    // Typing.
    vlie_ide_completion::completion(db, file, at);
    vlie_ide_signature::signature_help(db, file, at);
    let hover = vlie_ide_declaration_rendering::hover(db, file, at).is_some();
    // Workspace.
    let symbol = vlie_ide_symbol_queries::symbol_at(db, file, at);
    if let Some(symbol) = &symbol {
        vlie_ide_symbol_queries::find_references(db, symbol, true);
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
    for function in vlie_hir_queries::file_functions(db.db(), file) {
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
    let disabled = tracing::subscriber::with_default(
        tracing::subscriber::NoSubscriber::default(),
        check_invalidation,
    );
    let enabled = tracing::subscriber::with_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(std::io::sink)
            .finish(),
        check_invalidation,
    );
    assert_eq!(disabled, enabled, "logging changes query recomputation");
}

fn check_invalidation() -> Vec<Vec<String>> {
    let mut executions = Vec::new();
    for (language, edited, after, other, needle) in cases() {
        let logs: Logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        db.db_mut()
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let edited_file = db.add_file_lang(edited, language).0;
        let other_file = db.add_file_lang(other, language).0;
        db.seal_workspace();
        let at = TextSize::from(
            other
                .find(needle)
                .expect("the fixture contains the identifier to resolve") as u32,
        );
        let keys = keys_of(&db, other_file);
        // The warm run resolves the identifier and executes queries the
        // keys name, or the second run's empty match would prove nothing.
        *logs.lock() = Some(Vec::new());
        for (request, found) in run_every_class(&db, other_file, at) {
            assert!(found, "{language:?}: {request} found nothing at {needle:?}");
        }
        let query_names = || {
            let guard = logs.lock();
            let mut names: Vec<_> = guard
                .as_ref()
                .expect("query logging is active during the request run")
                .iter()
                .map(|event| query_name(event).to_owned())
                .collect();
            names.sort_unstable();
            names
        };
        executions.push(query_names());
        let warmed = reexecuted(&logs, &keys);
        assert!(
            !warmed.is_empty(),
            "{language:?}: no executed query matches the keys {keys:?}"
        );
        db.set_file_text(edited_file, after);
        *logs.lock() = Some(Vec::new());
        run_every_class(&db, other_file, at);
        executions.push(query_names());
        let leaked = reexecuted(&logs, &keys);
        assert!(leaked.is_empty(), "{language:?}: {leaked:#?}");
    }
    executions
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

/// The tracked queries that read a file's declarations through `item_tree`
/// and hold no source position of their own: the import map, its
/// diagnostics and a type's declaration. The persisted type-name projection
/// keeps its own content-hash dependency behind the declaration boundary.
const DECLARATION_READERS: [&str; 3] = ["file_import_map", "resolution_diagnostics", "type_decl"];

/// The names of the queries in `events`.
fn executed(events: &[String]) -> Vec<&str> {
    events.iter().map(|event| query_name(event)).collect()
}

/// One document of `language` whose comments the test edits: `header` sits
/// above the imports, `doc` inside the doc comment of `f` and `tag` in the
/// doc comment of `Marked`, which a Java `@deprecated` block tag deprecates.
/// `lib.Util` is a workspace class, so the import resolves with no
/// diagnostic that records a position.
fn commented(language: Language, header: &str, doc: &str, tag: &str) -> String {
    match language {
        Language::Java => format!(
            "{header}package app;\n\
             import lib.Util;\n\
             class Edited {{\n\
             \x20   /** Counts.{doc} */\n\
             \x20   @Deprecated int f(@SuppressWarnings(\"x\") int p) {{ return p; }}\n\
             \x20   Util names;\n\
             \x20   int g() {{ return f(1); }}\n\
             }}\n\
             /** Marked.{tag} */\n\
             class Marked {{}}\n"
        ),
        _ => format!(
            "{header}package app\n\
             import lib.Util\n\
             class Edited {{\n\
             \x20   /** Counts.{doc} */\n\
             \x20   @Deprecated(\"old\") fun f(x: Int = 2): Int = x\n\
             \x20   val names: Util? = null\n\
             \x20   fun g(): Int = f(1)\n\
             }}\n\
             /** Marked.{tag} */\n\
             class Marked\n"
        ),
    }
}

/// The offset of the call `f(1)` in a document [`commented`] makes.
fn call_of_f(text: &str) -> TextSize {
    TextSize::from(text.find("f(1").expect("the document calls f") as u32)
}

/// Edits `file` to `text` and returns the names of the queries the requests
/// then execute, at the same call of `f` wherever the edit moved it.
fn edit_and_run(db: &mut TestDb, logs: &Logs, file: SourceFile, text: &str) -> Vec<String> {
    db.set_file_text(file, text);
    let at = call_of_f(text);
    *logs.lock() = Some(Vec::new());
    run_every_class(db, file, at);
    let logged = logs.lock().take().unwrap_or_default();
    executed(&logged).into_iter().map(str::to_owned).collect()
}

/// A comment edit, one that changes the file's length before the imports,
/// the annotations and the declarations, backdates `item_tree`, so the
/// queries that read the declarations stay memoized (REQ-1371). The queries
/// that carry source positions, `full_cst`, `function_body` and the
/// inference over a body, legitimately run again when the comment moves a
/// body. Toggling Java's `@deprecated` block tag changes `ItemTree` and
/// runs its readers again.
#[test]
fn a_doc_comment_edit_leaves_the_declaration_readers_memoized() {
    let library = "package lib;\npublic class Util {}\n";
    for language in [Language::Java, Language::Kotlin] {
        let logs: Logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        db.db_mut()
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let before = commented(language, "", "", "");
        let file = db.add_file_lang(&before, language).0;
        db.add_file_lang(library, language);
        db.seal_workspace();
        let at = call_of_f(&before);
        *logs.lock() = Some(Vec::new());
        for (request, found) in run_every_class(&db, file, at) {
            assert!(found, "{language:?}: {request} found nothing");
        }
        let warmed = executed(&logs.lock().take().unwrap_or_default())
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        for reader in DECLARATION_READERS {
            assert!(
                warmed.iter().any(|name| name == reader),
                "{language:?}: the warm run never executed {reader}: {warmed:?}"
            );
        }

        // A header above the imports and longer doc comments move every
        // declaration, and the imports with them.
        let edited = commented(
            language,
            "/* a license header, long enough to move every offset */\n",
            " More words, which are longer.",
            " Longer.",
        );
        let ran = edit_and_run(&mut db, &logs, file, &edited);
        assert!(
            ran.iter().any(|name| name == "unversioned_item_tree"),
            "{language:?}: the edit re-extracts the tree, which backdates: {ran:?}"
        );
        assert!(
            !ran.iter().any(|name| name == "item_tree"),
            "{language:?}: item_tree ran again, so its tree changed: {ran:?}"
        );
        for reader in DECLARATION_READERS {
            assert!(
                !ran.iter().any(|name| name == reader),
                "{language:?}: {reader} ran again after a comment edit: {ran:?}"
            );
        }
    }
}

/// A Java `@deprecated` block tag deprecates the declaration (JLS 9.6.4.6),
/// so toggling it changes `ItemTree` and the readers of the declarations run
/// again, where an ordinary comment edit leaves them memoized.
#[test]
fn toggling_a_deprecated_doc_tag_reruns_the_declaration_readers() {
    let library = "package lib;\npublic class Util {}\n";
    let logs: Logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    db.db_mut()
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let before = commented(Language::Java, "", "", "");
    let file = db.add_file_lang(&before, Language::Java).0;
    db.add_file_lang(library, Language::Java);
    db.seal_workspace();
    let at = call_of_f(&before);
    run_every_class(&db, file, at);
    let tagged = commented(Language::Java, "", "", "\n * @deprecated Use Edited.");
    let ran = edit_and_run(&mut db, &logs, file, &tagged);
    assert!(ran.iter().any(|name| name == "item_tree"), "{ran:?}");
    for reader in ["file_import_map", "type_decl"] {
        assert!(
            ran.iter().any(|name| name == reader),
            "{reader} did not run again after `@deprecated` was added: {ran:?}"
        );
    }
}

/// A modular workspace: a `module-info.java` and Java and Kotlin sources of
/// module `app`, with one editable source file of each language.
fn modular_workspace(logs: &Logs) -> (TestDb, SourceFile, SourceFile, SourceFile) {
    let mut db = TestDb::with_logs(logs.clone());
    let (module_info, _) = db.add_file_at(
        "app/module-info.java",
        "module app { exports app; }\n",
        Language::Java,
    );
    let (edited, _) = db.add_file_at(
        "app/app/Edited.java",
        "package app;\n\
         import java.util.List;\n\
         public class Edited {\n\
         \x20   int f() { return 1; }\n\
         }\n",
        Language::Java,
    );
    db.add_file_at(
        "app/app/Other.java",
        "package app;\npublic class Other {}\n",
        Language::Java,
    );
    let (kotlin, _) = db.add_file_at(
        "app/app/Kotlin.kt",
        "package app\nclass Kotlin { fun f(): Int = 1 }\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    (db, module_info, edited, kotlin)
}

/// The descriptor and compilation queries that may execute after a source
/// edit. Compare their names independent of execution order, keeping counts.
fn assert_module_queries(logs: &Logs, expected: &[&str], text: &str) {
    let logged = logs.lock().take().expect("query execution log");
    let mut actual: Vec<&str> = executed(&logged)
        .into_iter()
        .filter(|query| {
            [
                "compilation_diagnostics",
                "descriptor_modules",
                "descriptor_nodes",
                "module_graph",
                "source_modules",
            ]
            .contains(query)
        })
        .collect();
    actual.sort_unstable();
    assert_eq!(
        actual, expected,
        "queries recomputed after editing to {text}"
    );
}

/// Edit a file, request the graph, and verify every graph query that reruns.
fn assert_graph_edit(
    db: &mut TestDb,
    logs: &Logs,
    file: SourceFile,
    text: &str,
    expected: &[&str],
) {
    db.set_file_text(file, text);
    *logs.lock() = Some(Vec::new());
    vlie_analysis::module_graph::module_graph(db.db());
    assert_module_queries(logs, expected, text);
}

/// The workspace module graph stays memoized across Java and Kotlin
/// method-body edits (REQ-1060), non-package declaration and import edits,
/// and descriptor trivia edits. Changes to package or graph-relevant
/// descriptor declarations recompute it (REQ-2821).
#[test]
fn the_module_graph_reruns_only_for_a_package_or_module_info_edit() {
    let logs: Logs = Arc::new(Mutex::new(None));
    let (mut db, module_info, edited, kotlin) = modular_workspace(&logs);
    let graph = vlie_analysis::module_graph::module_graph(db.db());
    assert_eq!(graph.modules.len(), 1, "one named module");
    assert!(
        graph.modules[0].packages.iter().any(|p| p == "app"),
        "the file's package is attributed to the module"
    );

    let body = "package app;\n\
                import java.util.List;\n\
                public class Edited {\n\
                \x20   int f() { return 12345; }\n\
                }\n";
    assert_graph_edit(&mut db, &logs, edited, body, &[]);
    assert_graph_edit(
        &mut db,
        &logs,
        kotlin,
        "package app\nclass Kotlin { fun f(): Int = 12345 }\n",
        &[],
    );

    assert_graph_edit(
        &mut db,
        &logs,
        module_info,
        "/* module documentation */\nmodule app { exports /* package */ app; }\n",
        &["descriptor_nodes"],
    );

    let declaration = "package app;\n\
                       import java.util.List;\n\
                       import java.util.Map;\n\
                       public class Edited {\n\
                       \x20   int f() { return 1; }\n\
                       \x20   long g;\n\
                       }\n\
                       class Extra {}\n";
    assert_graph_edit(&mut db, &logs, edited, declaration, &[]);

    let moved = "package app.sub;\npublic class Edited {}\n";
    assert_graph_edit(&mut db, &logs, edited, moved, &["module_graph"]);
    let graph = vlie_analysis::module_graph::module_graph(db.db());
    assert!(graph.modules[0].packages.iter().any(|p| p == "app.sub"));

    let changed_descriptor = ["descriptor_nodes", "module_graph", "source_modules"];
    assert_graph_edit(
        &mut db,
        &logs,
        module_info,
        "module app { exports app; exports app.sub; }\n",
        &changed_descriptor,
    );
    let graph = vlie_analysis::module_graph::module_graph(db.db());
    assert!(
        graph.modules[0]
            .exports
            .iter()
            .any(|e| e.package == "app.sub"),
        "the rebuilt graph holds the new export"
    );
    assert_graph_edit(
        &mut db,
        &logs,
        module_info,
        "@Deprecated(forRemoval = true) module app { exports app; exports app.sub; }\n",
        &changed_descriptor,
    );
    let graph = vlie_analysis::module_graph::module_graph(db.db());
    assert_eq!(
        graph.modules[0].deprecation,
        Some(vlie_analysis::module_graph::Deprecation::ForRemoval)
    );
}

/// Compilation option checks depend on module declarations and the
/// compilation configuration, but not the module's source packages.
#[test]
fn compilation_diagnostics_follow_descriptor_changes_only() {
    let logs: Logs = Arc::new(Mutex::new(None));
    let (mut db, module_info, edited, kotlin) = modular_workspace(&logs);
    let javac =
        vlie_salsa::JavacOptions::parse(&["--add-reads".to_string(), "app=java.base".to_string()]);
    let options = vlie_salsa::CompilerOptions::new(
        db.db(),
        Default::default(),
        Default::default(),
        Arc::new(javac),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(options);
    let original = vlie_analysis::compilation_diagnostics(db.db());

    let reruns = |db: &mut TestDb, file, text, expected: &[&str]| {
        db.set_file_text(file, text);
        *logs.lock() = Some(Vec::new());
        let result = vlie_analysis::compilation_diagnostics(db.db());
        assert_module_queries(&logs, expected, text);
        result
    };

    for (file, text, expected) in [
        (
            edited,
            "package app; import java.util.List; public class Edited { int f() { return 12345; } }",
            &[][..],
        ),
        (edited, "package app.sub; class Edited {}", &[][..]),
        (
            kotlin,
            "package app\nclass Kotlin { fun f(): Int = 12345 }",
            &[][..],
        ),
        (
            module_info,
            "/* comment */\nmodule app { exports app; }",
            &["descriptor_nodes"][..],
        ),
    ] {
        let result = reruns(&mut db, file, text, expected);
        assert_eq!(result, original);
    }

    reruns(
        &mut db,
        module_info,
        "module renamed { exports app; }",
        &[
            "compilation_diagnostics",
            "descriptor_modules",
            "descriptor_nodes",
            "source_modules",
        ],
    );
}

#[test]
fn a_warm_document_check_does_not_execute_memoized_analysis_stages() {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::registry::LookupSpan;

    #[derive(Default, Clone)]
    struct Stages(Arc<Mutex<Vec<String>>>);

    impl<S: tracing::Subscriber + for<'a> LookupSpan<'a>> tracing_subscriber::Layer<S> for Stages {
        fn on_new_span(
            &self,
            attrs: &tracing::span::Attributes<'_>,
            _id: &tracing::Id,
            _ctx: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if attrs.metadata().target() != vlie_runtime::stage_spans::TARGET {
                return;
            }
            struct Stage<'a>(&'a mut Vec<String>);
            impl tracing::field::Visit for Stage<'_> {
                fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn std::fmt::Debug) {}
                fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                    if field.name() == "stage" {
                        self.0.push(value.to_owned());
                    }
                }
            }
            attrs.record(&mut Stage(&mut self.0.lock()));
        }
    }

    for (language, source, _, _, _) in cases() {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        db.db_mut()
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let stages = Stages::default();
        let subscriber = tracing_subscriber::registry().with(stages.clone());
        tracing::subscriber::with_default(subscriber, || {
            let check = || {
                vlie_lsp::diagnostics::file_diagnostics(
                    db.db(),
                    &[file],
                    Default::default(),
                    &vlie_lsp::server::UriMapper::default(),
                )
            };
            let first = check();
            assert!(stages.0.lock().iter().any(|stage| stage == "inference"));
            stages.0.lock().clear();
            let second = check();
            assert_eq!(first, second);
            // Composition is deliberately outside Salsa to isolate stage panics.
            assert_eq!(*stages.0.lock(), ["collection"]);
        });
    }
}

/// REQ-1345: a warm completion inside a small method must not lex the
/// unrelated methods of a large file again to recover the cursor context.
#[test]
fn warm_completion_does_not_relex_the_whole_document() {
    let tokens_lexed = || {
        vlie_parse_queries::counters::snapshot()
            .iter()
            .find(|count| count.name == "tokens_lexed")
            .unwrap()
            .value
    };
    let cases = [
        (
            Language::Java,
            "class Example {\n    int value = 42;\n    int target() { return this.va; }\n",
            "    int unrelated{n}() { return 1; }\n",
        ),
        (
            Language::Kotlin,
            "class Example {\n    val value = 42\n    fun target(): Int { return this.va }\n",
            "    fun unrelated{n}(): Int { return 1 }\n",
        ),
    ];
    let mut excessive = Vec::new();
    for (language, head, method) in cases {
        let mut text = head.to_owned();
        for n in 0..200 {
            text.push_str(&method.replace("{n}", &n.to_string()));
        }
        text.push_str("}\n");
        let at = TextSize::of(&head[..head.find("this.va").unwrap() + "this.va".len()]);
        let mut db = TestDb::new();
        let file = db.add_file_lang(&text, language).0;
        db.seal_workspace();
        let whole =
            vlie_parse_queries::token_cache::TokenSnapshot::lex(language, Arc::from(text.as_str()))
                .tokens()
                .len() as u64;
        let first = vlie_ide_completion::completion(db.db(), file, at);
        assert!(
            first.items.iter().any(|item| item.label == "value"),
            "{language:?}"
        );
        let before = tokens_lexed();
        let repeated = vlie_ide_completion::completion(db.db(), file, at);
        let lexed = tokens_lexed() - before;
        assert_eq!(first.items, repeated.items, "{language:?}");
        // Leave room for cursor recovery and other short, request-local
        // parses, while ruling out a parse of the unrelated methods.
        if lexed >= whole / 4 {
            excessive.push((language, lexed, whole));
        }
    }
    assert!(
        excessive.is_empty(),
        "warm completion re-lexed unrelated methods \
         (language, tokens lexed, whole document tokens): {excessive:?}"
    );
}

/// One document of `language` with two methods/functions: `first`, whose body
/// receives a trivia-only `insert` (whitespace or a comment that changes the
/// body's byte length), and `second`, which sits after `first` so every offset
/// inside `second` shifts without changing `second`'s tokens or semantics.
fn trivia_body_fixture(language: Language, insert: &str) -> String {
    match language {
        Language::Java => format!(
            "package app;\n\
             import lib.Util;\n\
             class Edited extends Util {{\n\
             \x20   Util field;\n\
             \x20   @Override public int base() {{ return 1; }}\n\
             \x20   int first(int p) {{\n\
             \x20       int x = p + 1;{insert}\n\
             \x20       return x;\n\
             \x20   }}\n\
             \x20   int second(int q) {{\n\
             \x20       var y = q + 2; int bad = true; first(3);\n\
             \x20       return first(y);\n\
             \x20   }}\n\
             }}\n"
        ),
        _ => format!(
            "package app\n\
             import lib.Util\n\
             class Edited : Util() {{\n\
             \x20   val field: Util? = null\n\
             \x20   override fun base(): Int = 1\n\
             \x20   fun first(p: Int): Int {{\n\
             \x20       val x = p + 1{insert}\n\
             \x20       return x\n\
             \x20   }}\n\
             \x20   fun second(q: Int): Int {{\n\
             \x20       val y = q + 2; val bad: Boolean = 42\n\
             \x20       return first(y)\n\
             \x20   }}\n\
             }}\n"
        ),
    }
}

/// Extract sorted, deduplicated query names from `events`, optionally
/// filtered to events whose database key matches `key_filter`.
fn logged_queries(events: &[String], key_filter: Option<&str>) -> Vec<String> {
    let mut names: Vec<String> = events
        .iter()
        .filter(|event| key_filter.is_none_or(|key| event.contains(key)))
        .map(|event| query_name(event).to_owned())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// A downstream memo that reads only HIR and sites. It stays memoized
/// when both of those results backdate.
#[salsa::tracked]
fn body_layout_probe<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
) -> usize {
    let body = vlie_hir_queries::function_body(db, func);
    let sites = vlie_hir_queries::body_sites(db, func);
    body.body.exprs.len() + sites.kotlin().local_class_scopes().len()
}

/// REQ-1158: whitespace-only and comment-only edits inside a Java method body
/// or Kotlin function body backdate `item_tree` and leave declaration readers
/// memoized (`file_import_map`, `resolution_diagnostics`, `type_decl`,
/// `supertypes_in_view`, `override_table`, and `module_graph`), while
/// body-relative HIR and sites backdate for a later body, leaving its
/// inference and inlay hints memoized even when its file position shifts.
/// The file-facing diagnostic and hint positions shift with the declaration.
#[test]
fn trivia_only_body_edits_leave_declaration_readers_memoized() {
    let edits = [
        ("whitespace", "        \n        "),
        ("comment", " /* trivia-only comment inside body */"),
        ("expression", ""),
    ];
    for language in [Language::Java, Language::Kotlin] {
        let library = match language {
            Language::Java => {
                "package lib;\npublic class Util { public int base() { return 0; } }\n"
            }
            _ => "package lib\nopen class Util { open fun base(): Int = 0 }\n",
        };
        let logs: Logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        db.db_mut()
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let before = trivia_body_fixture(language, "");
        let file = db.add_file_lang(&before, language).0;
        db.add_file_lang(library, language);
        db.seal_workspace();

        *logs.lock() = Some(Vec::new());
        let functions = vlie_hir_queries::file_functions(db.db(), file);
        let tree = vlie_item_tree::queries::item_tree(db.db(), file);
        let find_fn = |name: &str| {
            functions
                .iter()
                .copied()
                .find(|f| {
                    f.function_item(db.db(), tree)
                        .is_some_and(|item| item.name.as_str() == name)
                })
                .unwrap_or_else(|| panic!("{language:?}: missing function {name}"))
        };
        let first_key = format!("({:?})", find_fn("first").as_id());
        let second_key = format!("({:?})", find_fn("second").as_id());

        let warm_at =
            |text: &str| TextSize::from(text.find("first(y)").expect("second calls first") as u32);
        let run_all = |db: &TestDb, text: &str| {
            let results = run_every_class(db, file, warm_at(text));
            let _ = vlie_analysis::module_graph::module_graph(db.db());
            let tree = vlie_item_tree::queries::item_tree(db.db(), file);
            let second = vlie_hir_queries::file_functions(db.db(), file)
                .into_iter()
                .find(|f| {
                    f.function_item(db.db(), tree)
                        .is_some_and(|item| item.name.as_str() == "second")
                })
                .expect("second body");
            let _ = body_layout_probe(db.db(), second);
            results
        };
        for (request, found) in run_all(&db, &before) {
            assert!(found, "{language:?}: warm {request} found nothing");
        }
        let warm_events = logs.lock().take().unwrap_or_default();
        let warmed = logged_queries(&warm_events, None);
        let memoized_readers: &[&str] = match language {
            Language::Java => &[
                "file_import_map",
                "resolution_diagnostics",
                "type_decl",
                "supertypes_in_view",
                "inherited_methods_acyclic",
                "member_closure",
                "module_graph",
            ],
            _ => &[
                "file_import_map",
                "resolution_diagnostics",
                "type_decl",
                "supertypes_in_view",
                "build_table",
                "module_graph",
            ],
        };
        for &reader in memoized_readers {
            assert!(
                warmed.iter().any(|name| name == reader),
                "{language:?}: warm run never executed {reader}: {warmed:?}"
            );
        }

        let second_warmed = logged_queries(&warm_events, Some(&second_key));
        for memo in [
            "function_body",
            "body_sites",
            "body_layout_probe",
            "inference_acyclic",
            "body_hints",
        ] {
            assert!(
                second_warmed.iter().any(|name| name == memo),
                "{language:?}: warm second never executed {memo}: {second_warmed:?}"
            );
        }

        let positions = |db: &TestDb, text: &str| {
            let at = TextSize::of(&text[..text.find("second(").expect("second declaration")]);
            let diagnostics = vlie_analysis::all_diagnostics(db.db(), file)
                .iter()
                .filter(|d| d.range.start() >= at && matches!(d.code(), "J08001" | "K08001"))
                .cloned()
                .collect::<Vec<_>>();
            let hints = vlie_ide_decorations::inlay_hints::inlay_hints(
                db.db(),
                file,
                TextRange::new(at, TextSize::of(text)),
                Default::default(),
            );
            assert!(
                !diagnostics.is_empty(),
                "{language:?}: missing later-body diagnostic"
            );
            assert!(!hints.is_empty(), "{language:?}: missing later-body hint");
            let use_at = warm_at(text) + TextSize::of("first(");
            let definitions =
                vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, use_at);
            let name_at = TextSize::of(&text[..text.find("y = q").expect("local declaration")]);
            assert_eq!(definitions.len(), 1, "{language:?}: local definition");
            let vlie_ide_symbol_queries::Destination::Workspace(target) = &definitions[0] else {
                panic!("{language:?}: expected workspace local definition");
            };
            assert_eq!(
                target.focus_range,
                TextRange::at(name_at, TextSize::of("y"))
            );
            (diagnostics, hints)
        };
        let (before_diagnostics, before_hints) = positions(&db, &before);

        for (edit_kind, insert) in edits {
            let after = if edit_kind == "expression" {
                trivia_body_fixture(language, insert).replace("p + 1", "p + 1000")
            } else {
                trivia_body_fixture(language, insert)
            };
            db.set_file_text(file, &after);
            *logs.lock() = Some(Vec::new());
            run_all(&db, &after);
            let events = logs.lock().take().unwrap_or_default();
            let all = logged_queries(&events, None);
            let first_ran = logged_queries(&events, Some(&first_key));
            let second_ran = logged_queries(&events, Some(&second_key));

            // Declaration readers stay memoized via `item_tree` backdating.
            assert!(
                all.iter().any(|name| name == "unversioned_item_tree"),
                "{language:?}/{edit_kind}: unversioned_item_tree should re-extract and backdate: {all:?}"
            );
            assert!(
                !all.iter().any(|name| name == "item_tree"),
                "{language:?}/{edit_kind}: item_tree must backdate: {all:?}"
            );
            for &reader in memoized_readers {
                assert!(
                    !all.iter().any(|name| name == reader),
                    "{language:?}/{edit_kind}: declaration reader {reader} re-executed: {all:?}"
                );
            }

            for expected in [
                "function_body",
                "body_sites",
                "inference_acyclic",
                "body_hints",
            ] {
                assert!(
                    first_ran.iter().any(|name| name == expected),
                    "{language:?}/{edit_kind}: edited body did not run {expected}: {first_ran:?}"
                );
            }
            for memo in [
                "body_layout_probe",
                "inference_acyclic",
                "inference_cyclic_inner",
                "inference_complete_inner",
                "body_hints",
            ] {
                assert!(
                    !second_ran.iter().any(|name| name == memo),
                    "{language:?}/{edit_kind}: shifted body re-executed {memo}: {second_ran:?}"
                );
            }
            let shift = TextSize::of(after.as_str()) - TextSize::of(before.as_str());
            let (diagnostics, hints) = positions(&db, &after);
            assert_eq!(
                diagnostics,
                before_diagnostics
                    .iter()
                    .cloned()
                    .map(|d| vlie_hir_queries::diagnostic_at(d, shift))
                    .collect::<Vec<_>>()
            );
            assert_eq!(
                hints,
                before_hints
                    .iter()
                    .cloned()
                    .map(|mut hint| {
                        hint.offset += shift;
                        hint
                    })
                    .collect::<Vec<_>>()
            );
        }
    }
}

/// Exercise the tracked cyclic and completing passes, which the ordinary
/// explicit-return `second` body does not need.
#[test]
fn shifted_cyclic_and_completing_inference_stays_memoized() {
    for (language, source, expected) in [
        (
            Language::Java,
            "class A { int first() { return 1; } int second() { class Local {} int bad = true; return 3; } }",
            "inference_cyclic_inner",
        ),
        (
            Language::Kotlin,
            "fun first(): Int { return 1 }\nfun second() = 3",
            "inference_cyclic_inner",
        ),
        (
            Language::Kotlin,
            "fun first(): Int { return 1 }\nfun runNow(block: () -> Unit) { block() }\nfun second() { var count = 0; runNow { count = 1 } }",
            "inference_complete_inner",
        ),
    ] {
        let logs: Logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        db.db_mut()
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let tree = vlie_item_tree::queries::item_tree(db.db(), file);
        let second = vlie_hir_queries::file_functions(db.db(), file)
            .into_iter()
            .find(|f| {
                f.function_item(db.db(), tree)
                    .is_some_and(|item| item.name.as_str() == "second")
            })
            .expect("second body");
        let key = format!("({:?})", second.as_id());
        let read = |db: &TestDb, text: &str| {
            let _ = vlie_analysis::all_diagnostics(db.db(), file);
            let _ = vlie_ide_decorations::inlay_hints::inlay_hints(
                db.db(),
                file,
                TextRange::up_to(TextSize::of(text)),
                Default::default(),
            );
        };
        *logs.lock() = Some(Vec::new());
        read(&db, source);
        let warmed = logged_queries(&logs.lock().take().unwrap_or_default(), Some(&key));
        assert!(
            warmed.iter().any(|name| name == expected),
            "{language:?}: warm second never executed {expected}: {warmed:?}"
        );
        for replacement in ["1    ", "1 /* longer comment */", "1000"] {
            let edited = source.replacen('1', replacement, 1);
            db.set_file_text(file, &edited);
            *logs.lock() = Some(Vec::new());
            read(&db, &edited);
            let ran = logged_queries(&logs.lock().take().unwrap_or_default(), Some(&key));
            for memo in [
                "inference_acyclic",
                "inference_cyclic_inner",
                "inference_complete_inner",
                "body_hints",
            ] {
                assert!(
                    !ran.iter().any(|name| name == memo),
                    "{language:?}/{replacement}: shifted second re-executed {memo}: {ran:?}"
                );
            }
        }
    }
}
