// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A package name that stands where a value is needed, by kotlinc's
//! `EXPRESSION_EXPECTED_PACKAGE_FOUND`.

use std::sync::Arc;

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{ClasspathInput, TestDb};
use vlie_test_mocks::MemoryArchiveSource;

use crate::support::Project;

const KIND: DiagnosticKind = DiagnosticKind::KExpressionExpectedPackageFound;

/// The package the sources write, `pkga.inner`, with what it declares.
const PACKAGE: &str = "package pkga.inner\nclass Thing { class Deep }\nobject Single
val top = Thing()\nfun make() = Thing()\n";

/// Holders of a property named like the package's first segment.
const HOLDERS: &str = "package use
class R(val inner: Any)
open class Holder { val pkga = R(1) }
fun <A, B> with(a: A, f: A.() -> B): B = a.f()
fun <B> lam(f: (R) -> B): B = f(R(1))
fun <B> Holder.scope(f: Holder.() -> B): B = f()\n";

fn fixture() -> Vec<&'static str> {
    vec![PACKAGE, HOLDERS]
}

/// Assert that each source of the package `use` reports the marked paths.
#[track_caller]
fn packages(sources: &[&str]) {
    for source in sources {
        reports(&fixture(), &format!("package use\n{source}"));
    }
}

/// Assert that `source` reports each marked path by its own text.
#[track_caller]
fn reports(libraries: &[&str], source: &str) {
    let paths: Vec<String> = source
        .split('«')
        .skip(1)
        .map(|rest| rest.split('»').next().unwrap_or_default().replace('`', ""))
        .collect();
    let expected: Vec<Vec<String>> = paths.into_iter().map(|path| vec![path]).collect();
    let project = Project::new(libraries, source);
    let errors = vlie_parse_queries::queries::full_cst(project.db.db(), project.file).errors;
    assert!(errors.is_empty(), "syntax errors {errors:?} in:\n{source}");
    assert_eq!(project.expect(KIND), expected, "source:\n{source}");
}

#[test]
fn a_package_where_a_value_is_needed_is_reported() {
    packages(&[
        "val x = «pkga.inner»",
        "val x get() = «pkga.inner»",
        "fun f() = «pkga.inner»",
        "fun f() { «pkga.inner» }",
        "fun f(x: Any = «pkga.inner») {}",
        "fun f() { lam { «pkga.inner» } }",
        "val x = («pkga.inner»)",
        "val x = «pkga.inner» == 1",
        "val x = «pkga.`inner`»",
        "class C { init { «pkga.inner» } }",
        "class C(val x: Any = «pkga.inner»)",
        "annotation class T(val x: Any)\n@T(«pkga.inner») fun f() {}",
        "val x = lam(«pkga.inner»)",
    ]);
}

/// A segment after the package makes the path name what the package declares.
#[test]
fn a_member_of_a_package_is_a_value_or_an_error_of_its_own() {
    packages(&[
        "val x = pkga.inner.Single",
        "val x = pkga.inner.top",
        "val x = pkga.inner.make()",
        "val x = pkga.inner.Thing()",
        "val x = pkga.inner.Thing.Deep()",
        "val x = pkga.inner.Gone",
        "val x = pkga.inner?.Gone",
        "val x = pkga.inner()",
        "val x = pkga.gone",
        // The first segment alone is an unresolved name.
        "val x = pkga",
        "val x = gone.inner",
    ]);
}

/// Parentheses end the path, so what follows selects nothing in the package.
#[test]
fn a_parenthesized_package_is_a_value_position() {
    packages(&[
        "val x = («pkga.inner»).Thing()",
        "val x = («pkga.inner»).top",
        "val x = (pkga).inner",
        "val x = «pkga.inner»::class",
    ]);
}

#[test]
fn a_directive_writes_a_package_and_no_value() {
    reports(&fixture(), "package pkga.inner\nclass Own");
    reports(&fixture(), "import pkga.inner.Thing\nval x = Thing()");
    reports(&fixture(), "import pkga.inner.*\nval x = «pkga.inner»");
}

/// A package whose name is also a class is the class.
#[test]
fn a_class_named_like_the_package_is_the_value() {
    let mut fixture = fixture();
    fixture.push("package pkga\nobject inner\n");
    reports(&fixture, "val x = pkga.inner");
}

/// A package that declares a property named like a deeper package gives the
/// value, where the property can be read without a receiver.
#[test]
fn a_property_of_the_outer_package_is_the_value() {
    const VALUES: &str = "package q1\nval open = 1\ninternal val own = 1
private val hidden = 1\nval Int.ext: Int get() = 1\nfun call() = 1\n";
    let fixture = [
        VALUES,
        "package q1.open\nclass X\n",
        "package q1.own\nclass X\n",
        "package q1.hidden\nclass X\n",
        "package q1.ext\nclass X\n",
        "package q1.call\nclass X\n",
        "package q1.here\nclass X\n",
    ];
    for source in [
        "val x = q1.open",
        "val x = q1.own",
        "val x = «q1.hidden»",
        "val x = «q1.ext»",
        "val x = «q1.call»",
        "package q1\nprivate val here = 1\nval x = q1.here",
        "val x = «q1.here»",
    ] {
        reports(&fixture, source);
    }
}

/// A property of a library is a value as one of the sources is. The jar has the
/// property `answer`, the extension property `doubled` and the function `join`
/// in the package `lib19`.
#[test]
fn a_property_of_a_library_package_is_the_value() {
    let mut archives = MemoryArchiveSource::new();
    let library = archives.zip(
        "mock/kotlin-legacy-1.9.jar",
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../vlie-binary-library-tests/tests/fixtures/kotlin-legacy-1.9.jar"
        ))
        .as_slice(),
    );
    for (name, reported) in [("answer", 0), ("doubled", 1), ("join", 1)] {
        let mut db = TestDb::new();
        let package = format!("package lib19.{name}\nclass X");
        db.add_file_at("Package.kt", &package, Language::Kotlin);
        let source = format!("val x = lib19.{name}");
        let (file, _) = db.add_file_at("Main.kt", &source, Language::Kotlin);
        archives.install(db.db_mut());
        let classpath = ClasspathInput::new(db.db(), Arc::from([library.clone()]));
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        let project = Project::over(db, file);
        let found = project.findings(KIND);
        assert_eq!(found.len(), reported, "reports {found:?} of {source}");
    }
}

/// The first name of a path is looked up as a value before it is a package.
#[test]
fn a_variable_hides_the_package_of_its_name() {
    packages(&[
        "fun f(pkga: R) = pkga.inner",
        "fun f(): Any { val pkga = R(1); return pkga.inner }",
        "fun f(): Any { val (pkga, b) = Pair(R(1), R(2)); return pkga.inner }",
        "fun f(rs: List<R>) { for (pkga in rs) pkga.inner }",
        "val x = lam { pkga -> pkga.inner }",
        "val x = fun(pkga: R) = pkga.inner",
        "fun f(r: R) = when (val pkga = r) { else -> pkga.inner }",
        "fun f() = try { 1 } catch (pkga: Exception) { pkga.inner }",
        "fun f(pkga: R) { fun g() = pkga.inner }",
        "fun f(pkga: R) { lam { pkga.inner } }",
        "fun f(pkga: R, x: Any = pkga.inner) {}",
        "fun f(pkga: Gone) = pkga.inner",
    ]);
}

#[test]
fn a_variable_hides_the_package_only_in_its_scope() {
    packages(&[
        "fun f(): Any { val v = «pkga.inner»; val pkga = R(1); return v }",
        "fun f() { { val pkga = R(1) }\n «pkga.inner» }",
        "fun f() { lam { pkga -> pkga.inner }\n «pkga.inner» }",
        "fun f(pkga: R) {}\nfun g() = «pkga.inner»",
        "fun f() { for (pkga in listOf(1)) { }\n «pkga.inner» }",
    ]);
}

#[test]
fn a_property_hides_the_package_of_its_name() {
    packages(&[
        "class C(val pkga: R) { val x = pkga.inner\n fun f() = pkga.inner }",
        "class C { val pkga = R(1)\n val x = pkga.inner }",
        "class C : Holder() { val x = pkga.inner\n fun f() = pkga.inner }",
        "class C { companion object { val pkga = R(1) }\n val x = pkga.inner }",
        "class C { val pkga = R(1)\n inner class D { val x = pkga.inner } }",
        "val pkga = R(1)\nval x = pkga.inner",
        "val pkga = R(1)\nfun f() = pkga.inner",
        "fun Holder.f() = pkga.inner",
        "fun Holder.f() { lam { pkga.inner } }",
        "fun f(h: Holder) = with(h) { pkga.inner }",
        "fun f(h: Holder) = h.scope { pkga.inner }",
    ]);
}

#[test]
fn a_property_out_of_reach_hides_nothing() {
    packages(&[
        // A plain constructor parameter is in scope of the initializers alone.
        "class C(pkga: R) { val x = pkga.inner\n fun f() = «pkga.inner» }",
        "class C { val pkga = R(1) }\nval x = «pkga.inner»",
        "fun f(h: Holder) { with(h) { pkga.inner }\n «pkga.inner» }",
        "fun f(h: Holder) = «pkga.inner»",
        // A property with a receiver is no value without one.
        "val R.pkga: R get() = this\nval x = «pkga.inner»",
        "fun pkga() = R(1)\nval x = «pkga.inner»",
    ]);
}

#[test]
fn a_declared_or_imported_name_hides_the_package() {
    const NAMES: &str = "package names\nval pkga = use.R(1)\n";
    for source in [
        "import names.pkga\nval x = pkga.inner",
        "import names.*\nval x = pkga.inner",
        "val x = «pkga.inner»",
        "import names.pkga as other\nval x = «pkga.inner»",
    ] {
        reports(&[PACKAGE, HOLDERS, NAMES], source);
    }
}

/// A classifier is looked up before a package too, whatever it declares.
#[test]
fn a_classifier_hides_the_package_of_its_name() {
    packages(&[
        "object pkga { val inner = 1 }\nval x = pkga.inner",
        "class pkga\nval x = pkga.inner",
        "typealias pkga = R\nval x = pkga.inner",
        "class C { object pkga\n val x = pkga.inner }",
        "class C { class pkga }\nval x = «pkga.inner»",
        "fun f() { class pkga\n pkga.inner }",
        "fun f() { «pkga.inner»\n class pkga }",
        // A type parameter is no value and hides nothing.
        "fun <pkga> f() = «pkga.inner»",
    ]);
}

#[test]
fn an_annotation_argument_reads_the_values_around_its_declaration() {
    packages(&[
        "annotation class T(val x: Any)\nconst val pkga = \"\"\n@T(pkga.inner) fun f() {}",
        "annotation class T(val x: Any)\n@T(«pkga.inner») fun f(pkga: R) {}",
    ]);
}

#[test]
fn an_unfinished_path_is_no_package() {
    for source in ["val x = pkga.", "val x = pkga.inner.", "val x = .inner"] {
        assert!(Project::new(&fixture(), source).expect(KIND).is_empty());
    }
}

/// An edit that declares a variable of the name takes the report away.
#[test]
fn a_report_follows_an_edit_that_declares_the_name() {
    let mut db = TestDb::new();
    db.add_file_at("Package.kt", PACKAGE, Language::Kotlin);
    let (names, _) = db.add_file_at("Names.kt", "package use", Language::Kotlin);
    let (file, _) = db.add_file_at(
        "Main.kt",
        "package use\nval x = pkga.inner",
        Language::Kotlin,
    );
    db.seal_workspace();
    let mut project = Project::over(db, file);
    assert_eq!(
        project.findings(KIND).len(),
        1,
        "nothing but the package has the name"
    );
    project.db.set_file_text(names, "package use\nobject pkga");
    assert!(
        project.findings(KIND).is_empty(),
        "the object of the package has the name"
    );
    project.db.set_file_text(names, "package use");
    assert_eq!(project.findings(KIND).len(), 1, "the object is gone again");
}

#[test]
fn a_package_path_ignores_comments_and_backticks() {
    for marked in [
        "val x = «pkga.inner»",
        "val x = «pkga /* a name */ . /* another name */ inner»",
        "val x = «`pkga`.`inner`»",
    ] {
        let project = Project::new(&fixture(), marked);
        assert_eq!(project.expect(KIND), [vec!["pkga.inner".to_owned()]]);
    }
}

#[test]
fn a_truncated_package_path_reports_only_ranges_in_the_source() {
    let source = "val x = far . away";
    let package = "package far.away\nclass Near";
    for end in 0..=source.len() {
        let text = &source[..end];
        let project = Project::new(&[package], text);
        for diagnostic in project.findings(KIND) {
            let range = diagnostic.range;
            assert!(!range.is_empty());
            assert!(usize::from(range.end()) <= end, "range {range:?} in {text}");
            assert_eq!(diagnostic.args[0], "far.away");
        }
    }
}

#[test]
fn a_nonpackage_path_does_not_infer_the_body() {
    let (project, logs) = Project::logged(
        &fixture(),
        "package use\nfun f(holder: Holder) = holder.pkga.inner",
    );
    *logs.lock() = Some(Vec::new());
    assert!(project.expect(KIND).is_empty());
    let queries = logs.lock().take().expect("the query log is enabled");
    assert!(
        !queries.iter().any(|query| {
            query.contains("inference_acyclic(") || query.contains("inference_cyclic(")
        }),
        "queries executed: {queries:?}"
    );
}

#[test]
fn many_package_value_bodies_only_infer_their_own_candidates() {
    let mut source = String::from("package use\n");
    const BODIES: usize = 32;
    for index in 0..BODIES {
        source.push_str(&format!(
            "fun value{index}(holder: Holder): Any = holder.pkga.inner\n\
             fun package{index}(): Any = «pkga.inner»\n",
        ));
    }
    let (project, logs) = Project::logged(&fixture(), &source);
    *logs.lock() = Some(Vec::new());
    assert_eq!(project.expect(KIND).len(), BODIES);
    let queries = logs.lock().take().expect("the query log is enabled");
    let inferred = queries
        .iter()
        .filter(|query| query.contains("inference_acyclic(") || query.contains("inference_cyclic("))
        .count();
    assert_eq!(
        inferred, BODIES,
        "only package candidates ask for inference: {queries:?}"
    );
}
