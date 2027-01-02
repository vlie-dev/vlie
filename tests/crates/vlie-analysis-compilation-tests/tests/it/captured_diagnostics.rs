// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The diagnostics the build's own javac reported in the last sync: which
//! keys have a code, where a position lands in the text, and what makes an
//! entry stale.

use std::sync::Arc;

use salsa::Setter as _;
use smol_str::SmolStr;
use vlie_analysis_compilation::external::{CAPTURED_KINDS, captured_kind, file_diagnostics};
use vlie_core::ContentHash;
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_salsa::{ExternalDiagnostic, ExternalPosition, Producer};

use crate::project::{Options, Project, captured, described};

const FILE: &str = "app/main/A.java";
const ERROR: &str = "compiler.err.proc.messager";
const WARNING: &str = "compiler.warn.proc.messager";

/// The keys only a running processor produces, as javac's
/// `compiler.properties` names them.
#[test]
fn each_key_of_a_running_processor_has_one_code() {
    use DiagnosticKind::*;

    let keys = [
        ("err.proc.messager", ProcessorError),
        ("warn.proc.messager", ProcessorWarning),
        ("warn.proc.file.create.last.round", ProcessorFileInLastRound),
        ("warn.proc.file.reopening", ProcessorFileReopening),
        ("warn.proc.illegal.file.name", ProcessorIllegalFileName),
        (
            "warn.proc.suspicious.class.name",
            ProcessorSuspiciousClassName,
        ),
        ("warn.proc.type.recreate", ProcessorTypeRecreate),
        ("warn.proc.unclosed.type.files", ProcessorUnclosedTypeFiles),
        (
            "warn.proc.duplicate.option.name",
            ProcessorDuplicateOptionName,
        ),
        (
            "warn.proc.duplicate.supported.annotation",
            ProcessorDuplicateSupportedAnnotation,
        ),
        ("warn.proc.use.implicit", ProcessorUseImplicit),
        (
            "warn.proc.processor.incompatible.source.version",
            ProcessorIncompatibleSourceVersion,
        ),
        (
            "warn.proc.redundant.types.with.wildcard",
            ProcessorRedundantTypesWithWildcard,
        ),
        (
            "warn.proc.malformed.supported.string",
            ProcessorMalformedSupportedString,
        ),
        (
            "warn.proc.unmatched.processor.options",
            ProcessorUnmatchedOptions,
        ),
        (
            "warn.proc.annotations.without.processors",
            ProcessorAnnotationsWithoutProcessors,
        ),
    ];
    for (key, kind) in keys {
        let found = captured_kind(&format!("compiler.{key}"), key.starts_with("err."));
        assert_eq!(found, Some(kind), "{key}");
    }
    assert_eq!(CAPTURED_KINDS, keys.map(|(_, kind)| kind));
    for key in [
        "proc.messager",
        "compiler.note.proc.messager",
        "compiler.misc.proc.messager",
        "compiler.warn.proc.messager.more",
        // A live check owns it.
        "compiler.warn.proc.proc-only.requested.no.procs",
        "",
    ] {
        assert_eq!(captured_kind(key, false), None, "{key}");
    }
}

/// An entry of `key` at `position` in the file `project` holds at `path`.
fn positioned(project: &Project, path: &str, key: &str, position: Position) -> ExternalDiagnostic {
    let (line, column, offset_utf16) = match position {
        Position::Index(offset) => (1, 1, Some(offset)),
        Position::At(line, column) => (line, column, None),
    };
    ExternalDiagnostic {
        position: Some(ExternalPosition {
            file: project.id(path),
            line,
            column,
            offset_utf16,
            text_hash: ContentHash::of(project.file(path).content(project.db.db())),
        }),
        ..captured(None, key, Some("q.Proc"))
    }
}

#[derive(Clone, Copy, Debug)]
enum Position {
    /// An index into the UTF-16 units of the text.
    Index(u32),
    /// A line and a column, both from one.
    At(u32, u32),
}

/// The text a captured error at `position` covers in the one file `text`.
fn covered(text: &str, position: Position) -> Option<(usize, String)> {
    let project = Project::new(&[(FILE, text)]);
    let entry = positioned(&project, FILE, ERROR, position);
    let project = project.captured(vec![entry], Vec::new());
    let found = file_diagnostics(project.db.db(), project.file(FILE));
    assert!(found.len() <= 1);
    found.first().map(|diagnostic| {
        let (start, end) = (
            diagnostic.range.start().into(),
            diagnostic.range.end().into(),
        );
        (start, text[start..end].to_owned())
    })
}

/// A producer gives a position and no length, so the finding covers the word
/// there, or the one character, or the last one where the text has ended.
#[test]
fn a_finding_covers_the_word_or_character_at_its_position() {
    let text = "class A { int $b_1 = -é2; }";
    for (pattern, covers) in [
        ("class A", "class"),
        ("lass A", "lass"),
        ("$b_1", "$b_1"),
        (" = ", " "),
        ("-é", "-"),
        ("é2", "é2"),
    ] {
        let at = text.find(pattern).unwrap();
        let units = text[..at].encode_utf16().count() as u32;
        let found = covered(text, Position::Index(units));
        assert_eq!(found, Some((at, covers.to_owned())), "{pattern}");
    }
    let end = text.encode_utf16().count() as u32;
    assert_eq!(
        covered(text, Position::Index(end)),
        Some((text.len() - 1, "}".to_owned()))
    );
    assert_eq!(covered(text, Position::Index(end + 1)), None);
    assert_eq!(
        covered("x é", Position::Index(3)),
        Some((2, "é".to_owned()))
    );
    assert_eq!(covered("", Position::Index(0)), None);
}

/// javac counts in UTF-16 code units, of which a character outside the basic
/// plane has two; either of them is a position at that character.
#[test]
fn an_index_within_a_surrogate_pair_is_at_its_character() {
    let text = "/*😀*/ class A {}";
    let at = |units| covered(text, Position::Index(units));
    assert_eq!(at(1), Some((1, "*".to_owned())));
    assert_eq!(at(2), Some((2, "😀".to_owned())), "its first unit");
    assert_eq!(at(3), Some((2, "😀".to_owned())), "its second unit");
    assert_eq!(at(4), Some((6, "*".to_owned())));
    assert_eq!(at(7), Some((9, "class".to_owned())));
    // The pair ends the text.
    assert_eq!(
        covered("//😀", Position::Index(4)),
        Some((2, "😀".to_owned()))
    );
    assert_eq!(
        covered("//😀", Position::Index(3)),
        Some((2, "😀".to_owned()))
    );
}

/// `DiagnosticSource.getColumnNumber` counts code units from one, and after
/// a tab from the next multiple of 8.
#[test]
fn a_column_counts_tabs_and_code_units_as_javac_does() {
    for (text, line, column, covers) in [
        ("int a;", 1, 1, "int"),
        ("int a;", 1, 5, "a"),
        ("\tint a;", 1, 9, "int"),
        ("\tint a;", 1, 13, "a"),
        ("  \tint a;", 1, 9, "int"),
        ("1234567\tint a;", 1, 9, "int"),
        ("12345678\tint a;", 1, 17, "int"),
        ("\t\tint a;", 1, 17, "int"),
        ("/*é*/int a;", 1, 6, "int"),
        ("/*😀*/int a;", 1, 7, "int"),
        ("class A {\n  int a;\n}", 2, 3, "int"),
        ("class A {\r\n\tint a;\r\n}", 2, 9, "int"),
        // Within a tab's width is at the text after it.
        ("\tint a;", 1, 5, "int"),
        // A producer that counts from zero means the start.
        ("int a;", 0, 0, "int"),
    ] {
        let found = covered(text, Position::At(line, column)).map(|(_, covers)| covers);
        assert_eq!(
            found.as_deref(),
            Some(covers),
            "{text:?} at {line}:{column}"
        );
    }
    let line_end = covered("int a;\r\nint b;", Position::At(1, 40));
    assert_eq!(
        line_end,
        Some((6, "\r".to_owned())),
        "a column past the line stays on it"
    );
    assert_eq!(covered("int a;\n", Position::At(3, 1)), None);
}

/// `PsiDiagnosticUtils.offsetToLineAndColumn` counts each code unit of the
/// line once, a tab like any other, so the two compilers give one place on a
/// line with a tab two columns.
#[test]
fn each_compiler_counts_the_columns_of_one_line_its_own_way() {
    let text = "class A {\n\t/*😀*/int\ta;\n}";
    let project = Project::new(&[(FILE, text)]);
    let covers = |producer: Producer, column| {
        let entry = ExternalDiagnostic {
            producer,
            ..positioned(&project, FILE, ERROR, Position::At(2, column))
        };
        let project = Project::new(&[(FILE, text)]).captured(vec![entry], Vec::new());
        let found = file_diagnostics(project.db.db(), project.file(FILE));
        let range = found[0].range;
        text[range.start().into()..range.end().into()].to_owned()
    };
    for (word, javac, kotlinc) in [("/", 9, 2), ("😀", 11, 4), ("int", 15, 8), ("a", 25, 12)] {
        let build_javac = Producer::BuildJavac { processor: None };
        assert_eq!(covers(build_javac, javac), word, "javac's column {javac}");
        assert_eq!(
            covers(Producer::BuildKotlinc, kotlinc),
            word,
            "kotlinc's column {kotlinc}"
        );
    }
}

/// The message says what javac said, which processor said it and when.
#[test]
fn a_finding_carries_the_message_the_processor_and_the_sync() {
    let project = Project::new(&[(FILE, "class A {}")]);
    let entry = |key| positioned(&project, FILE, key, Position::Index(6));
    let kotlinc = ExternalDiagnostic {
        producer: Producer::BuildKotlinc,
        ..entry(ERROR)
    };
    let malformed = entry("compiler.warn.proc.malformed.supported.string");
    let project_entries = vec![entry(ERROR), entry(WARNING), kotlinc, malformed];
    let project = project.captured(project_entries, Vec::new());
    let found = file_diagnostics(project.db.db(), project.file(FILE));
    assert_eq!(
        found.iter().map(described).collect::<Vec<_>>(),
        [
            "ProcessorError(said, q.Proc, noon)",
            "ProcessorWarning(said, q.Proc, noon)",
            "ProcessorError(said, , noon)",
            "ProcessorMalformedSupportedString(said (reported by the build's javac at sync noon))",
        ]
    );
}

/// An entry says something about one file,
/// by a key that has a code, and only while the text is what javac read.
#[test]
fn an_entry_of_another_file_key_or_text_is_dropped() {
    const OTHER: &str = "app/main/B.java";
    let project = Project::new(&[(FILE, "class A {}"), (OTHER, "class B {}")]);
    let current = positioned(&project, FILE, ERROR, Position::Index(0));
    let stale = ExternalDiagnostic {
        position: current.position.clone().map(|position| ExternalPosition {
            text_hash: ContentHash::of("class A { }"),
            ..position
        }),
        ..current.clone()
    };
    let keyless = ExternalDiagnostic {
        key: SmolStr::new("compiler.err.cant.resolve"),
        ..current.clone()
    };
    let unpositioned = ExternalDiagnostic {
        position: None,
        ..current.clone()
    };
    for (what, entry, expected) in [
        ("current", current, 1),
        ("stale", stale, 0),
        ("no code", keyless, 0),
        ("no position", unpositioned, 0),
        (
            "another file",
            positioned(&project, OTHER, ERROR, Position::Index(0)),
            0,
        ),
    ] {
        let project = Project::new(&[(FILE, "class A {}"), (OTHER, "class B {}")])
            .captured(vec![entry], Vec::new());
        let found = file_diagnostics(project.db.db(), project.file(FILE));
        assert_eq!(found.len(), expected, "{what}");
    }
    let without_capture = file_diagnostics(project.db.db(), project.file(FILE));
    assert!(without_capture.is_empty());
}

/// An edit drops the entries of the edited file alone, undoing it brings them
/// back, and the next sync replaces them.
#[test]
fn a_files_findings_follow_its_text_and_the_capture() {
    const OTHER: &str = "app/main/B.java";
    let project = Project::new(&[(FILE, "class A {}"), (OTHER, "class B {}")]);
    let entries = [FILE, OTHER].map(|path| positioned(&project, path, ERROR, Position::Index(0)));
    let mut project = project.captured(entries.to_vec(), Vec::new());
    let query = ["file_diagnostics"];
    let count = |project: &Project| {
        [FILE, OTHER].map(|path| file_diagnostics(project.db.db(), project.file(path)).len())
    };
    assert_eq!(count(&project), [1, 1]);

    project.edit(FILE, "class A { }");
    let (counts, ran) = project.executed(&query, count);
    assert_eq!(counts, [0, 1]);
    assert_eq!(ran, query);
    let (_, ran) = project.executed(&query, count);
    assert!(ran.is_empty(), "nothing changed since");

    project.edit(FILE, "class A {}");
    assert_eq!(count(&project), [1, 1]);

    let input = project.db.db().external_diagnostics().unwrap();
    input
        .set_entries(project.db.db_mut())
        .to(Arc::from([entries[1].clone()]));
    assert_eq!(count(&project), [0, 1]);
}

/// What a compilation reports with no position belongs to the module whose
/// compilation reported it, at the level that module's files give its code.
#[test]
fn an_entry_without_a_position_is_a_finding_of_its_module() {
    let kind = DiagnosticKind::ProcessorWarning;
    let build = || {
        Project::new(&[(FILE, "class A {}"), ("lib/main/B.java", "class B {}")])
            .modules(&[("app", &[]), ("lib", &[])])
            .options(Options::default().module("app", &[]).module("lib", &[]))
            .captured(
                vec![
                    captured(Some("app"), WARNING, Some("q.Proc")),
                    captured(Some("lib"), WARNING, None),
                    captured(None, WARNING, None),
                    captured(Some("app"), "compiler.warn.unknown", None),
                ],
                Vec::new(),
            )
    };
    let app = "app: ProcessorWarning(said, q.Proc, noon)";
    let lib = "lib: ProcessorWarning(said, , noon)";
    let nobody = "ProcessorWarning(said, , noon)";
    assert_eq!(build().found(&[kind]), [app, lib, nobody]);
    let off = build().levels(&[("app/**", kind, None)]);
    assert_eq!(off.found(&[kind]), [lib, nobody]);

    let raised = build().levels(&[("lib/**", kind, Some(Severity::Error))]);
    let found = vlie_analysis_compilation::compilation::compilation_diagnostics(raised.db.db());
    let levels: Vec<_> = found
        .iter()
        .filter(|finding| finding.diagnostic.kind == kind)
        .map(|finding| (finding.module.as_deref(), finding.severity))
        .collect();
    assert_eq!(
        levels,
        [
            (Some("app"), Severity::Warning),
            (Some("lib"), Severity::Error),
            (None, Severity::Warning),
        ]
    );
}

/// An entry with a position is its file's, and no finding of a compilation.
#[test]
fn an_entry_with_a_position_is_no_finding_of_a_compilation() {
    let project = Project::new(&[(FILE, "class A {}")]);
    let entry = positioned(&project, FILE, WARNING, Position::Index(0));
    let project = project.captured(vec![entry], Vec::new()).javac(&[]);
    assert!(
        project
            .found(&[DiagnosticKind::ProcessorWarning])
            .is_empty()
    );
}
