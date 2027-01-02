// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A provider that declares a text and a choice option, and the checks on
//! the answers.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_test_mocks::TestDb;

use vlie_ide_code_actions::code_actions::*;
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError};

/// Renames a class header, asking for the name and the visibility.
struct Header;

static HEADER: &[&dyn CodeActionProvider] = &[&Header];

impl CodeActionProvider for Header {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        "header".into()
    }

    fn offer_range(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        _range: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        let Some(start) = file.content(db).find("class Old") else {
            return Vec::new();
        };
        vec![(
            "Change header".to_owned(),
            CodeActionData::Refactoring {
                action: "header".into(),
                kind: CodeActionKind::Rewrite,
                start: start as u32,
                end: (start + "class Old".len()) as u32,
                options: Answers::new(),
            },
        )]
    }

    fn options(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        _: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        vec![
            RefactoringOption {
                key: "name".into(),
                label: "New name".to_owned(),
                kind: OptionKind::Text,
                default: None,
            },
            RefactoringOption {
                key: "visibility".into(),
                label: "Visibility".to_owned(),
                kind: OptionKind::Choice(vec!["public".into(), "final".into()]),
                default: Some("public".into()),
            },
        ]
    }

    fn compute(
        &self,
        _: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let CodeActionData::Refactoring {
            start,
            end,
            options,
            ..
        } = data
        else {
            return None;
        };
        let name = options.get("name")?;
        let visibility = options.get("visibility")?;
        Some((|| {
            check_identifier("name", name, file.language(db))?;
            let range = TextRange::new((*start).into(), (*end).into());
            let mut transaction = RefactoringTransaction::new("Change header");
            let id = file.file_id(db);
            transaction.edit(db, id, range, format!("{visibility} class {name}"))?;
            transaction.validate(db)
        })())
    }
}

fn answers(pairs: &[(&str, &str)]) -> Answers {
    pairs
        .iter()
        .map(|&(key, value)| (key.into(), value.into()))
        .collect()
}

/// The text the header refactoring of `class Old {}` makes with `given`.
fn compute(given: &[(&str, &str)]) -> Result<String, TransactionError> {
    let (db, file) = TestDb::single_java("class Old {}\n");
    let registry = CodeActionRegistry::new(HEADER);
    let layout = || FormatOptions::default().imports;
    let actions = registry.code_actions(
        db.db(),
        file,
        &Listing {
            range: Some(TextRange::default()),
            diagnostics: &[],
            shown: &[],
            wanted: &|_| true,
            layout: &layout,
        },
    );
    let mut data = actions[0].data.clone();
    assert_eq!(registry.options(db.db(), file, &data).len(), 2);
    data.set_answers(answers(given));
    let transaction =
        registry.compute_code_action(db.db(), file, &data, &FormatOptions::default())?;
    let edits = &transaction.file_edits[0].edits;
    Ok(vlie_ide_edit::transaction::apply(
        file.content(db.db()),
        edits,
    ))
}

#[test]
fn a_refactoring_computes_its_edit_from_the_answers() {
    assert_eq!(
        compute(&[("name", "Fresh"), ("visibility", "final")]).unwrap(),
        "final class Fresh {}\n"
    );
    assert_eq!(
        compute(&[("name", "Fresh")]).unwrap(),
        "public class Fresh {}\n"
    );
}

#[test]
fn an_unsuitable_answer_is_refused_before_any_edit() {
    for (given, refused) in [
        (vec![("name", "1x")], "name"),
        (vec![("name", "class")], "name"),
        (vec![], "name"),
        (vec![("name", "A"), ("visibility", "static")], "visibility"),
        (vec![("name", "A"), ("other", "B")], "other"),
    ] {
        match compute(&given) {
            Err(TransactionError::InvalidOption { key, .. }) => assert_eq!(key, refused),
            other => panic!("{given:?}: {other:?}"),
        }
    }
}

#[test]
fn type_package_and_class_answers_name_what_exists() {
    let mut db = TestDb::new();
    db.add_java("package p;\npublic class Box<T> {}\n");
    let (file, _) = db.add_java("import p.Box;\nclass A {}\n");
    db.seal_workspace();
    let check = |file, kind: OptionKind, value: &str| {
        let option = RefactoringOption {
            key: "k".into(),
            label: "K".to_owned(),
            kind,
            default: None,
        };
        checked(db.db(), file, &[option], &answers(&[("k", value)])).is_ok()
    };
    for value in ["int", "int[]", "A", "Box<A>[]", "p.Box<? extends A>", " A "] {
        assert!(check(file, OptionKind::TypeName, value), "{value}");
    }
    for value in [
        "Missing",
        "Box<Missing>",
        "p.Box<? extends Missing>",
        "@Missing A",
        "A x; A",
        "A A,",
        "A probe, A",
        "A x",
        "A[] x,",
        "A = 1",
        "A /* A */",
        "public A",
        "? extends A",
        "void",
        "var",
        "Box<",
        "",
    ] {
        assert!(!check(file, OptionKind::TypeName, value), "{value}");
    }
    for value in ["p", ""] {
        assert!(check(file, OptionKind::PackageName, value), "{value}");
    }
    for value in ["q", "p.Box", "p.."] {
        assert!(!check(file, OptionKind::PackageName, value), "{value}");
    }
    for value in ["p.Box", "Box", "A"] {
        assert!(check(file, OptionKind::ClassName, value), "{value}");
    }
    for value in ["int", "Box<A>", "p.Missing"] {
        assert!(!check(file, OptionKind::ClassName, value), "{value}");
    }

    let mut kotlin_db = TestDb::new();
    let (kotlin, _) = kotlin_db.add_kotlin("class B\nclass C<T>\n");
    kotlin_db.seal_workspace();
    let option = RefactoringOption {
        key: "k".into(),
        label: "K".to_owned(),
        kind: OptionKind::TypeName,
        default: None,
    };
    for (value, known) in [
        ("B?", true),
        ("C<out B>", true),
        ("C<*>", true),
        ("(B) -> C<B>", true),
        ("B.(B?) -> B", true),
        ("Missing", false),
        ("C<Missing>", false),
        ("(Missing) -> B", false),
        ("B = B", false),
        ("B get() = B", false),
        ("B by B", false),
    ] {
        let given = answers(&[("k", value)]);
        let checked = checked(
            kotlin_db.db(),
            kotlin,
            std::slice::from_ref(&option),
            &given,
        );
        assert_eq!(checked.is_ok(), known, "{value}");
    }
}
