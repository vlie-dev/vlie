// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What holds for every check of a declaration's written form, whatever the
//! source: a cut source is no failure, and trivia changes no report.

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_analysis_declarations_kotlin::semantic::delegation::{
    KotlinDelegateAnnotationTargetCheck, KotlinDelegatedPropertyDeclarationCheck,
};
use vlie_analysis_declarations_kotlin::semantic::operators::KotlinInfixModifierCheck;
use vlie_analysis_declarations_kotlin::semantic::receivers::{
    KotlinAmbiguousSuperCheck, KotlinNoThisCheck, KotlinSuperNotAvailableCheck,
};
use vlie_analysis_declarations_kotlin::semantic::redundant::{
    KotlinRedundantReturnUnitTypeCheck, KotlinRedundantSetterParameterTypeCheck,
};
use vlie_analysis_declarations_kotlin::semantic::resolution::{
    KotlinAmbiguousClassifierCheck, KotlinUnresolvedTypeRefCheck,
};
use vlie_analysis_declarations_kotlin::semantic::resolution_labels::KotlinUnresolvedLabelCheck;
use vlie_analysis_declarations_kotlin::semantic::visibility::{
    KotlinExposedVisibilityCheck, KotlinInaccessibleTypeCheck,
};
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_core::Language;
use vlie_salsa::{
    Compilation, CompilationId, FileCompilations, KotlincOptions, SourceFile, TestDb,
};

use crate::marked::reports_of;

fn checks() -> Vec<Box<dyn SemanticCheck>> {
    vec![
        Box::new(KotlinDelegateAnnotationTargetCheck),
        Box::new(KotlinDelegatedPropertyDeclarationCheck),
        Box::new(KotlinInfixModifierCheck),
        Box::new(KotlinAmbiguousSuperCheck),
        Box::new(KotlinNoThisCheck),
        Box::new(KotlinSuperNotAvailableCheck),
        Box::new(KotlinRedundantReturnUnitTypeCheck),
        Box::new(KotlinRedundantSetterParameterTypeCheck),
        Box::new(KotlinAmbiguousClassifierCheck),
        Box::new(KotlinUnresolvedTypeRefCheck),
        Box::new(KotlinUnresolvedLabelCheck),
        Box::new(KotlinExposedVisibilityCheck),
        Box::new(KotlinInaccessibleTypeCheck),
    ]
}

/// Sources with a report, each of another check or another shape.
const SOURCES: [&str; 19] = [
    "interface I { abstract const val x : Any by Cell ( ) }",
    "class C { @delegate:Mark val x = 1 }",
    "fun f ( ) { val _ by Cell ( ) }",
    "infix fun f ( x : Any ) { }",
    "val x : Any get ( ) = this . y",
    "@Tag( this ) fun Any . f ( ) { }",
    "fun f ( ) { super . f ( ) }",
    "interface A { fun f ( ) { } } interface B { fun f ( ) { } } \
     class C : A , B { fun g ( ) { super . f ( ) } }",
    "fun f ( ) : Unit { }",
    "class C { var x : Mark = m\n set ( v : Mark ) { } }",
    "fun f ( x : Map < Gone , far . away . Lost > ) { }",
    "enum class E { A } fun f ( x : E . A ) { }",
    "class C : Gone ( ) , Lost < Gone > by gone",
    "fun f ( ) { return@other }",
    "fun f ( ) { fun g ( ) { return@f } }",
    "private class H fun < T : H > f ( x : ( H ) -> Any ) : H ? = null",
    "private class H class C ( val x : H ) where T : H",
    "open class C { protected class N } private fun f ( x : C . N ) { }",
    "class C { private class N { class M } } typealias A = C . N . M",
];

/// A workspace with what the sources name, and the file to put a source in. It
/// is compiled with `-Wextra`, which the redundant types are reported under.
fn workspace() -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    db.add_file_at("Far.kt", "package far.away\nclass Near", Language::Kotlin);
    db.add_file_at(
        "Mark.kt",
        "annotation class Mark\nannotation class Tag(val x: Int)",
        Language::Kotlin,
    );
    let (file, id) = db.add_file_at("Main.kt", "", Language::Kotlin);
    db.seal_workspace();
    let module = CompilationId {
        module: "own".into(),
        name: "main".into(),
    };
    let compilation = Compilation {
        kotlinc: Some(Arc::new(KotlincOptions::parse(&["-Wextra".to_string()]))),
        ..Compilation::default()
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(id, module.clone())]),
        BTreeMap::from([(module, compilation)]),
    );
    db.db_mut().set_file_compilations(compilations);
    (db, file)
}

/// Whether the text can end at `end`: between two tokens, or inside a word
/// after its first letter, which stands for every other cut of the word.
fn is_cut(source: &str, end: usize) -> bool {
    let word = |at: usize| {
        source
            .as_bytes()
            .get(at)
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
    };
    end == 0 || !word(end - 1) || !word(end) || end < 2 || !word(end - 2)
}

/// A source is analyzed at every keystroke, so one that ends anywhere gives
/// reports inside its text, each of a kind its check declares.
#[test]
fn a_source_cut_anywhere_is_checked_to_its_end() {
    let (mut db, file) = workspace();
    for source in SOURCES {
        for end in (0..=source.len()).filter(|&end| is_cut(source, end)) {
            let text = &source[..end];
            db.set_file_text(file, text);
            for check in checks() {
                let (name, codes) = (check.name(), check.codes());
                for (start, end, kind, args) in reports_of(&db, file, check) {
                    assert!(codes.contains(&kind), "{name} gives {kind:?} in {text}");
                    assert!(
                        text.get(start..end).is_some_and(|at| !at.is_empty()),
                        "{name} reports {start}..{end} {args:?} in {text}"
                    );
                }
            }
        }
    }
}

/// The reports of every check: the kind, the arguments and the tokens covered.
fn tokens_reported(db: &TestDb, file: SourceFile, text: &str, comment: &str) -> Vec<String> {
    checks()
        .into_iter()
        .flat_map(|check| reports_of(db, file, check))
        .map(|(start, end, kind, args)| {
            let covered = text[start..end].replace(comment, "");
            format!("{kind:?} {args:?} at {}", covered.replace([' ', '\n'], ""))
        })
        .collect()
}

/// A comment between any two tokens, and on the lines around a declaration, is
/// no part of a name, a modifier or a label.
#[test]
fn a_comment_between_tokens_changes_no_report() {
    const COMMENT: &str = "/* infix Gone this */";
    let (mut db, file) = workspace();
    for source in SOURCES {
        db.set_file_text(file, source);
        let plain = tokens_reported(&db, file, source, COMMENT);
        assert!(!plain.is_empty(), "no report in {source}");
        let commented = source.replace(' ', &format!(" {COMMENT} "));
        db.set_file_text(file, &commented);
        let found = tokens_reported(&db, file, &commented, COMMENT);
        assert_eq!(found, plain, "with comments in {source}");
        let quoted = source.replace("Gone", "`Gone`").replace("far", "`far`");
        db.set_file_text(file, &quoted);
        let found: Vec<String> = tokens_reported(&db, file, &quoted, COMMENT)
            .iter()
            .map(|report| report.replace('`', ""))
            .collect();
        assert_eq!(found, plain, "with quoted names in {source}");
    }
}

/// Every check has a name of its own, by which a log and a profile know it.
#[test]
fn each_check_has_its_own_name_and_codes() {
    let mut names = Vec::new();
    let mut codes = Vec::new();
    for check in checks() {
        names.push(check.name());
        codes.extend(check.codes().iter().map(|code| format!("{code:?}")));
    }
    for listed in [names.iter().map(ToString::to_string).collect(), codes] {
        let mut single: Vec<String> = listed.clone();
        single.sort_unstable();
        single.dedup();
        assert_eq!(single.len(), listed.len(), "a repeated entry in {listed:?}");
    }
}
