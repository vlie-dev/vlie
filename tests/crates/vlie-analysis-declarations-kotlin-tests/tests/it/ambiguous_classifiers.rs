// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A type or an annotation whose name two star imports bring in, which kotlinc
//! reports as `OVERLOAD_RESOLUTION_AMBIGUITY`.

use vlie_analysis_declarations_kotlin::semantic::resolution::{
    KotlinAmbiguousClassifierCheck, KotlinUnresolvedTypeRefCheck,
};
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::TestDb;

use crate::marked::{Fixture, reports_of};

const LEFT: &str = "package left
class Shared { class In }\nclass Left\nannotation class Mark\n";
const RIGHT: &str = "package right
class Shared { class In; class Own }\nclass Right\nannotation class Mark\n";

/// Both packages, whose `Shared` and `Mark` collide.
fn fixture() -> Fixture {
    Fixture::new(|| Box::new(KotlinAmbiguousClassifierCheck))
        .with("left/Left.kt", LEFT)
        .with("right/Right.kt", RIGHT)
}

/// Assert that each source after `imports` reports the marked names.
#[track_caller]
fn ambiguous(fixture: &Fixture, imports: &str, sources: &[&str]) {
    for source in sources {
        let names: Vec<[&str; 1]> = source
            .split('«')
            .skip(1)
            .map(|rest| [rest.split('»').next().unwrap_or_default()])
            .collect();
        let expected: Vec<_> = names
            .iter()
            .map(|args| (DiagnosticKind::KOverloadResolutionAmbiguity, &args[..]))
            .collect();
        fixture.reports(&format!("{imports}\n{source}"), &expected);
    }
}

const STARS: &str = "import left.*\nimport right.*";

#[test]
fn a_type_name_of_two_star_imports_is_ambiguous() {
    ambiguous(
        &fixture(),
        STARS,
        &[
            "fun f(x: «Shared») {}",
            "fun f(): «Shared»? = null",
            "class C : «Shared»()",
            "val x: Lazy<«Shared»>? = null",
            "fun f(x: Any) = x is «Shared»",
            "fun f(x: Left, y: Right) {}",
            "fun f(x: left.Shared, y: right.Shared) {}",
            "fun f(x: Gone) {}",
        ],
    );
}

/// The report stands at the first segment, which is the name they share, once
/// for the whole qualified type.
#[test]
fn a_qualified_type_is_reported_at_its_first_segment() {
    ambiguous(
        &fixture(),
        STARS,
        &[
            "fun f(x: «Shared».In) {}",
            "fun f(x: Left.In) {}",
            // Only one of the two classes has the rest of the name.
            "fun f(x: Shared.Own) {}",
        ],
    );
}

#[test]
fn an_annotation_name_is_ambiguous_as_a_type_is() {
    ambiguous(
        &fixture(),
        STARS,
        &[
            "@«Mark» fun f() {}",
            "@«Mark» class C",
            "@[«Mark» Gone] class C",
            "@get:«Mark» val x = 1",
            "@left.Mark fun f() {}",
            "@Gone fun f() {}",
            "@Left fun f() {}",
        ],
    );
}

#[test]
fn a_nearer_declaration_ends_the_ambiguity() {
    ambiguous(
        &fixture(),
        &format!("{STARS}\nimport left.Shared"),
        &["fun f(x: Shared) {}"],
    );
    ambiguous(
        &fixture(),
        STARS,
        &[
            "class Shared\nfun f(x: Shared) {}",
            "class C { class Shared\n fun f(x: Shared) {} }",
            "class C { class Shared }\nfun f(x: «Shared») {}",
            "fun f() { class Shared\n val x: Shared? = null }",
            "fun f() { val x: «Shared»? = null\n class Shared }",
            "fun <Shared> f(x: Shared) {}",
            "class C { annotation class Mark\n @Mark fun f() {} }",
        ],
    );
}

/// One star import leaves nothing to choose, whatever it brings.
#[test]
fn a_single_star_import_is_not_ambiguous() {
    for imports in ["import left.*", "import left.*\nimport right.Right", ""] {
        ambiguous(
            &fixture(),
            imports,
            &["fun f(x: Shared) {}", "@Mark fun f() {}"],
        );
    }
}

/// The ambiguous name has one report, so it isn't unresolved as well.
#[test]
fn an_ambiguous_name_is_not_unresolved() {
    Fixture::new(|| Box::new(KotlinUnresolvedTypeRefCheck))
        .with("left/Left.kt", LEFT)
        .with("right/Right.kt", RIGHT)
        .reports(
            &format!("{STARS}\nfun f(x: Shared, y: «Gone») {{}}"),
            &[(DiagnosticKind::KUnresolvedTypeRef, &["Gone"])],
        );
}

#[test]
fn an_unfinished_name_is_not_ambiguous() {
    let fixture = fixture().malformed();
    for source in ["fun f(x: ) {}", "@ fun f() {}", "@[] fun f() {}"] {
        fixture.silent(&format!("{STARS}\n{source}"));
    }
}

/// The ambiguity ends and comes back with the second declaration of the name.
#[test]
fn a_report_follows_the_declarations_of_the_imported_packages() {
    let mut db = TestDb::new();
    db.add_file_at("left/Left.kt", LEFT, Language::Kotlin);
    let (right, _) = db.add_file_at("right/Right.kt", RIGHT, Language::Kotlin);
    let source = format!("{STARS}\nval x: Shared? = null");
    let (file, _) = db.add_file_at("Main.kt", &source, Language::Kotlin);
    db.seal_workspace();
    for (text, expected) in [
        (RIGHT, 1),
        ("package right\nclass Other", 0),
        ("package right\ntypealias Shared = left.Left", 1),
        ("package right\ntypealias Shared = left.Shared", 1),
        ("package right\nfun Shared() = 1", 0),
        ("package right\nprivate class Shared", 0),
        ("package elsewhere\nclass Shared", 0),
        ("package right\nobject Shared", 1),
    ] {
        db.set_file_text(right, text);
        let found = reports_of(&db, file, Box::new(KotlinAmbiguousClassifierCheck));
        assert_eq!(
            found.len(),
            expected,
            "{found:?} after the edit to `{text}`"
        );
    }
}
