// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runs the real oracle on `tests/fixtures/facts-project`. With no JDK 21 or
//! newer in `JAVA_HOME` or on `PATH`, each test logs a warning and returns
//! early, so a machine without a JDK still runs the rest of the suite. In CI it
//! fails instead, so the oracle is never left untested there.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use super::documents::VarHint;
use super::positions::{Category, Expected, Location, Site};
use super::schema::{Pos, Span};
use super::{Facts, derive_into};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-bench-harness-tests/tests/fixtures/facts-project")
}

/// The home of a JDK 21 or newer: `JAVA_HOME`, else the one `java` on `PATH`
/// reports as `java.home`.
fn jdk_home() -> Option<PathBuf> {
    let candidates = std::env::var_os("JAVA_HOME")
        .map(PathBuf::from)
        .into_iter()
        .chain(path_java_home());
    candidates.into_iter().find(|home| {
        let Ok(out) = Command::new(home.join("bin/java")).arg("-version").output() else {
            return false;
        };
        let text = String::from_utf8_lossy(&out.stderr);
        let major = text
            .split('"')
            .nth(1)
            .and_then(|v| v.split('.').next())
            .and_then(|v| v.parse::<u32>().ok());
        major.is_some_and(|m| m >= 21)
    })
}

fn path_java_home() -> Option<PathBuf> {
    let out = Command::new("java")
        .args(["-XshowSettings:properties", "-version"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .find_map(|l| l.trim().strip_prefix("java.home = ").map(PathBuf::from))
}

/// The fixture's facts, derived into a cache the test processes share, so a
/// run after the first reads them instead of compiling again. The oracle
/// renames a finished file into place, so concurrent derives can't tear it.
fn facts() -> Option<&'static Facts> {
    static FACTS: OnceLock<Option<Facts>> = OnceLock::new();
    FACTS
        .get_or_init(|| {
            let Some(home) = jdk_home() else {
                vlie_fixtures::testing::lacks("a JDK 21 or newer in JAVA_HOME or on PATH", false);
                return None;
            };
            let cache = std::env::temp_dir().join("vlie-bench-facts-tests");
            Some(derive_into(&fixture(), &home, 0, &cache).unwrap())
        })
        .as_ref()
}

fn file(name: &str) -> PathBuf {
    fixture().join("src/main/java/shapes").join(name)
}

#[test]
fn the_oracle_lists_every_declared_type_and_method() {
    let Some(facts) = facts() else { return };
    assert_eq!(facts.summary().files, 5);
    assert_eq!(facts.summary().unresolved, 0);
    assert_eq!(facts.summary().errors, 0);
    let declared = facts
        .decls
        .iter()
        .filter(|d| ["class", "interface", "method", "constructor"].contains(&d.kind.as_str()))
        .count();
    // Five named types, twelve methods (one in an anonymous class) and two
    // constructors; the default constructors are javac's and have no
    // declaration.
    assert_eq!(declared, 19);
    // The five and the annotation type `Test`.
    assert_eq!(facts.decls.iter().filter(|d| d.top).count(), 6);
}

fn test_file(name: &str) -> PathBuf {
    fixture().join("src/test/java").join(name)
}

#[test]
fn every_multi_line_body_and_block_must_be_folded() {
    let Some(facts) = facts() else { return };
    let folds = facts.folds(&test_file("shapes/AppTest.java"));
    let lines: Vec<(u32, u32)> = folds.iter().map(|f| (f.first, f.last)).collect();
    // The class; `emptyArea` from its annotation to its `{`; its `if` block;
    // `eachArea`; its `for` block; `shapes`; the anonymous class from its
    // `new`; and `run` from its annotation.
    assert_eq!(
        lines,
        vec![
            (5, 5),
            (7, 8),
            (17, 17),
            (22, 23),
            (24, 24),
            (29, 29),
            (30, 30),
            (31, 32)
        ]
    );
    let shape = facts.folds(&file("Shape.java"));
    assert_eq!(shape.len(), 1, "{shape:?}");
}

#[test]
fn a_comment_lists_its_links_and_a_plain_word_inside_it() {
    let Some(facts) = facts() else { return };
    assert_eq!(facts.comments.len(), 7);
    let links = facts.link_files(10);
    let found: Vec<(PathBuf, Vec<String>)> =
        links.into_iter().map(|l| (l.file, l.expected)).collect();
    // The string literal's and the text block's URLs are not in comments.
    assert_eq!(
        found,
        vec![
            (
                test_file("org/junit/jupiter/api/Test.java"),
                vec!["https://junit.org/junit5/docs/current/user-guide/".to_string()]
            ),
            (
                test_file("shapes/AppTest.java"),
                vec![
                    "https://example.com/shapes/guide".to_string(),
                    "https://example.com/shapes/empty".to_string()
                ]
            ),
        ]
    );
    let line = facts.positions(Category::LineComment, 10);
    assert_eq!(
        line,
        vec![Site {
            file: test_file("shapes/AppTest.java"),
            position: Pos(6, 10),
            expected: Expected::Empty,
        }]
    );
    let block = facts.positions(Category::BlockComment, 10);
    let at: Vec<(PathBuf, Pos)> = block.into_iter().map(|s| (s.file, s.position)).collect();
    // Only a plain block comment is a site: the documentation comments are
    // left out, because a server completes their words to types and tags.
    assert_eq!(at, vec![(test_file("shapes/AppTest.java"), Pos(11, 17))]);
}

#[test]
fn a_var_local_carries_its_inferred_type() {
    let Some(facts) = facts() else { return };
    let files = facts.var_files(10);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].file, test_file("shapes/AppTest.java"));
    assert_eq!(
        files[0].expected,
        vec![
            VarHint {
                line: 9,
                type_name: "ArrayList".into()
            },
            VarHint {
                line: 24,
                type_name: "Shape".into()
            },
        ]
    );
    let shapes = facts.decls.iter().find(|d| d.is_var).unwrap();
    assert_eq!(
        shapes.type_text.as_deref(),
        Some("java.util.ArrayList<shapes.Shape>")
    );
    assert!(facts.decls.iter().filter(|d| d.is_var).count() == 2);
}

#[test]
fn a_test_method_is_found_by_its_annotation() {
    let Some(facts) = facts() else { return };
    let files = facts.test_files(10);
    assert_eq!(files.len(), 1);
    assert_eq!(
        (files[0].file.clone(), files[0].expected),
        (test_file("shapes/AppTest.java"), 2)
    );
    let area = facts
        .decls
        .iter()
        .find(|d| d.sym == "shapes.Circle#area()")
        .unwrap();
    assert_eq!(area.annotations, vec!["java.lang.Override".to_string()]);
    let main = facts
        .decls
        .iter()
        .find(|d| d.sym == "shapes.App#main(java.lang.String[])")
        .unwrap();
    assert!(main.annotations.is_empty());
}

#[test]
fn inline_values_expect_the_method_locals_used_in_the_range() {
    let Some(facts) = facts() else { return };
    let sites = facts.positions(Category::LocalIdentifier, usize::MAX);
    let area = sites
        .iter()
        .find(|s| s.file == test_file("shapes/AppTest.java") && s.position == Pos(17, 12))
        .unwrap();
    // Stopped on `area`'s line: `shapes` is used above the range, `shape` in
    // another method, and `quoted`, `quote` and `block` only after the stop.
    assert_eq!(facts.inline_value_names(area, 12..22), vec!["area"]);
    assert!(facts.inline_value_names(area, 30..40).is_empty());
}

#[test]
fn the_largest_list_is_asked_where_the_scope_is_largest() {
    let Some(facts) = facts() else { return };
    // `main`'s last statement sees five locals and the field `count`.
    assert_eq!(
        facts.largest_scopes(1),
        vec![Site {
            file: file("App.java"),
            position: Pos(17, 8),
            expected: Expected::Label("args".into()),
        }]
    );
    let all = facts.largest_scopes(usize::MAX);
    let size = |s: &Site| {
        let scope = facts
            .scopes
            .iter()
            .find(|f| facts.absolute(&f.file) == s.file && f.pos == s.position)
            .unwrap();
        scope.locals.len() + scope.fields.len()
    };
    assert!(all.windows(2).all(|w| size(&w[0]) >= size(&w[1])));
}

#[test]
fn a_member_select_lists_the_method_written_there() {
    let Some(facts) = facts() else { return };
    let sites = facts.positions(Category::MemberSelect, 100);
    let site = sites
        .iter()
        .find(|s| s.file == file("App.java") && s.position == Pos(13, 30))
        .unwrap();
    assert_eq!(site.expected, Expected::Label("area".into()));
    let select = facts.selects.iter().find(|s| s.pos == Pos(13, 30)).unwrap();
    assert!(select.members.contains(&"scaled".to_string()));
    assert!(
        !select.members.contains(&"radius".to_string()),
        "private to Circle"
    );
}

#[test]
fn an_interface_lists_both_implementors() {
    let Some(facts) = facts() else { return };
    let sites = facts.positions(Category::InterfaceWithImplementors, 10);
    let expected = Site {
        file: file("Shape.java"),
        position: Pos(3, 17),
        expected: Expected::Implementors(vec![
            Location {
                file: file("Figures.java"),
                range: Span(2, 12, 2, 18),
            },
            Location {
                file: file("Figures.java"),
                range: Span(20, 12, 20, 18),
            },
        ]),
    };
    assert_eq!(sites, vec![expected]);
}

#[test]
fn a_call_names_its_callee_and_its_dependents() {
    let Some(facts) = facts() else { return };
    let sites = facts.positions(Category::MethodWithCallers, 100);
    let area = sites
        .iter()
        .find(|s| s.file == file("Figures.java") && s.position == Pos(10, 18))
        .unwrap();
    let call = Location {
        file: file("App.java"),
        range: Span(13, 30, 13, 34),
    };
    assert_eq!(area.expected, Expected::Callers(vec![call.clone()]));
    // `Circle.area` implements `Shape.area`, so the call still resolves to
    // the interface's method after a signature edit, and javac breaks no
    // file (REQ-3994).
    assert!(facts.signature_edit_dependents(area).is_empty());
    let call_sites = facts.positions(Category::CallSite, 100);
    let at_call = call_sites
        .iter()
        .find(|s| s.position == Pos(13, 30))
        .unwrap();
    let Expected::Target(target) = &at_call.expected else {
        panic!("{at_call:?}")
    };
    assert_eq!(
        target.location,
        Some(Location {
            file: file("Figures.java"),
            range: Span(10, 18, 10, 22),
        })
    );
    assert_eq!(target.type_text.as_deref(), Some("double"));
    assert!(target.occurrences.contains(&call));
}

/// Methods javac matches to a supertype method, with or without `@Override`,
/// beside a call among overloads and a control javac breaks.
const OVERRIDE_MODELS: &str = "package p;

interface Prop { boolean isRequired(); }

abstract class PropBase implements Prop {
    public boolean isRequired() { return true; }
}

abstract class Reader<T> { abstract T read(String p); }

class IntReader extends Reader<Integer> {
    @Override
    Integer read(String p) { return 1; }
}

class Base { static int make() { return 0; } }

class Made extends Base { static int make() { return 1; } }

class Writer {
    Writer writeAll(Object[] v) { return this; }
    Writer writeAll(Iterable<?> i) { return this; }
}

class Resolver { Object resolver() { return null; } }

class Uses {
    void use(PropBase base, IntReader reader, Writer writer, Resolver resolver) {
        base.isRequired();
        reader.read(\"x\");
        Made.make();
        writer.writeAll(new Object[0]);
        resolver.resolver();
    }
}
";

/// REQ-3994: the oracle marks each method that implements, overrides or
/// hides a supertype method, whether or not it carries `@Override`, and a
/// signature edit picks only the method whose call javac then rejects.
#[test]
fn the_oracle_marks_overriding_methods_and_the_edit_skips_them() {
    let Some(_) = facts() else { return };
    let home = jdk_home().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("override-project");
    let source = project.join("src/main/java/p");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(project.join(".vlie")).unwrap();
    std::fs::copy(
        fixture().join(".vlie/project.json"),
        project.join(".vlie/project.json"),
    )
    .unwrap();
    std::fs::write(source.join("Models.java"), OVERRIDE_MODELS).unwrap();
    let facts = derive_into(&project, &home, 0, &dir.path().join("cache")).unwrap();
    let mut overriding: Vec<String> = facts
        .decls
        .iter()
        .filter(|d| d.overrides)
        .map(|d| format!("{}#{}", d.owner, d.name))
        .collect();
    overriding.sort();
    assert_eq!(
        overriding,
        ["p.IntReader#read", "p.Made#make", "p.PropBase#isRequired"]
    );
    let resolver = facts.decls.iter().find(|d| d.name == "resolver").unwrap();
    let picked: Vec<Pos> = facts
        .positions(Category::SignatureEdit, 100)
        .iter()
        .map(|s| s.position)
        .collect();
    assert_eq!(picked, vec![resolver.name_range.start()]);
}

/// A project override, two JDK overrides and a label two loops name.
const RENAME_MODELS: &str = "package p;

interface Shape { double area(); }

class Circle implements Shape, Comparable<Circle> {
    Circle() {}
    public double area() { return 1; }
    public int compareTo(Circle o) { return 0; }
    public String toString() { return \"c\"; }
}

class Loops {
    int count(int[][] grid) {
        int n = 0;
        outer:
        for (int[] row : grid) {
            for (int v : row) {
                if (v < 0) continue outer;
                if (v > 9) break outer;
                n++;
            }
        }
        return n;
    }
}
";

const OUTER: &str = "package p;

public class Outer {
    public static class Inner {}
}
";

const USES: &str = "package q;

import p.Outer.Inner;

class Uses {
    Inner inner;
}
";

/// The facts of a scratch project holding `files`, each a path under
/// `src/main/java` and its text.
fn scratch_facts(dir: &Path, files: &[(&str, &str)]) -> Facts {
    let home = jdk_home().unwrap();
    let project = dir.join("scratch-project");
    std::fs::create_dir_all(project.join(".vlie")).unwrap();
    std::fs::copy(
        fixture().join(".vlie/project.json"),
        project.join(".vlie/project.json"),
    )
    .unwrap();
    for (path, text) in files {
        let path = project.join("src/main/java").join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    derive_into(&project, &home, 0, &dir.join("cache")).unwrap()
}

/// REQ-3998, REQ-4010: the oracle reports each method's overridden methods
/// with their origin, each type an import names, and each label with the
/// `break` and `continue` naming it; rename picks no method overriding a
/// JDK method.
#[test]
fn the_oracle_reports_overridden_methods_import_types_and_labels() {
    let Some(_) = facts() else { return };
    let dir = tempfile::tempdir().unwrap();
    let facts = scratch_facts(
        dir.path(),
        &[
            ("p/Models.java", RENAME_MODELS),
            ("p/Outer.java", OUTER),
            ("q/Uses.java", USES),
        ],
    );
    let overridden = |sym: &str| -> Vec<(String, String)> {
        let decl = facts.decls.iter().find(|d| d.sym == sym).unwrap();
        decl.overridden
            .iter()
            .map(|o| (o.sym.clone(), o.origin.clone()))
            .collect()
    };
    assert_eq!(
        overridden("p.Circle#area()"),
        [("p.Shape#area()".to_string(), "source".to_string())]
    );
    assert_eq!(
        overridden("p.Circle#compareTo(p.Circle)"),
        [(
            "java.lang.Comparable#compareTo(java.lang.Object)".to_string(),
            "jdk".to_string()
        )]
    );
    assert_eq!(
        overridden("p.Circle#toString()"),
        [("java.lang.Object#toString()".to_string(), "jdk".to_string())]
    );
    let import = facts
        .imports
        .iter()
        .find(|i| i.name == "p.Outer.Inner")
        .unwrap();
    let types: Vec<(&str, Span)> = import
        .types
        .iter()
        .map(|t| (t.sym.as_str(), t.range))
        .collect();
    assert_eq!(
        types,
        [
            ("p.Outer", Span(2, 9, 2, 14)),
            ("p.Outer$Inner", Span(2, 15, 2, 20))
        ]
    );
    assert_eq!(facts.labels.len(), 1, "{:?}", facts.labels);
    let label = &facts.labels[0];
    assert_eq!(
        (label.name.as_str(), label.name_range),
        ("outer", Span(14, 8, 14, 13))
    );
    assert_eq!(label.uses, [Span(17, 36, 17, 41), Span(18, 33, 18, 38)]);
    let renamed: Vec<Pos> = facts
        .rename_positions(Category::DeclarationName, usize::MAX)
        .iter()
        .map(|s| s.position)
        .collect();
    assert!(renamed.contains(&Pos(6, 18)), "area: {renamed:?}");
    assert!(!renamed.contains(&Pos(7, 15)), "compareTo: {renamed:?}");
    assert!(!renamed.contains(&Pos(8, 18)), "toString: {renamed:?}");
}

#[test]
fn a_removed_import_breaks_each_use_of_its_type() {
    let Some(facts) = facts() else { return };
    let imports = facts.positions(Category::ImportedType, 10);
    let list = imports.iter().find(|s| s.position == Pos(3, 17)).unwrap();
    let uses = facts.removed_import_errors(list);
    assert_eq!(
        uses,
        vec![Location {
            file: file("App.java"),
            range: Span(9, 8, 9, 12),
        }]
    );
    assert!(facts.error_lines(&file("App.java")).is_empty());
}

#[test]
fn every_category_draws_the_same_sites_twice() {
    let Some(facts) = facts() else { return };
    for category in Category::ALL {
        let once = facts.positions(category, 3);
        assert_eq!(once, facts.positions(category, 3), "{category:?}");
        assert!(once.len() <= 3);
    }
    for category in [
        Category::StaticSelect,
        Category::MethodReference,
        Category::LambdaParameterSelect,
        Category::GenericChain,
        Category::UnqualifiedName,
        Category::ConstructorCall,
        Category::JavadocTag,
        Category::StringLiteral,
        Category::LineComment,
        Category::BlockComment,
        Category::OverrideSite,
        Category::OverloadedCall,
        Category::LocalIdentifier,
        Category::GenericLocal,
        Category::JdkType,
        Category::PrivateMember,
        Category::TypeHierarchy,
        Category::SourceFile,
    ] {
        assert!(
            !facts.positions(category, 1).is_empty(),
            "{category:?} found nothing"
        );
    }
}

#[test]
fn the_rule_spreads_across_the_sorted_sites() {
    let Some(facts) = facts() else { return };
    let all = facts.positions(Category::LocalIdentifier, usize::MAX);
    let three = facts.positions(Category::LocalIdentifier, 3);
    assert!(all.len() > 3);
    assert_eq!(three.first(), all.first());
    assert_eq!(three.last(), all.last());
    assert_eq!(three[1], all[(all.len() - 1) / 2]);
    let ordered = all
        .windows(2)
        .all(|w| (&w[0].file, w[0].position) < (&w[1].file, w[1].position));
    assert!(ordered);
}

#[test]
fn the_files_on_disk_name_the_expected_symbols() {
    let Some(facts) = facts() else { return };
    let small = facts.smallest_class_file().unwrap();
    assert_eq!(small.file, file("Shape.java"));
    assert_eq!(
        small.expected,
        Expected::Symbols(vec!["Shape".into(), "area".into(), "scaled".into()])
    );
    assert_eq!(
        facts.largest_file(5000).unwrap().file,
        test_file("shapes/AppTest.java")
    );
}

#[test]
fn a_second_derive_reads_the_cache() {
    let Some(facts) = facts() else { return };
    let home = jdk_home().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let first = derive_into(&fixture(), &home, 0, cache.path()).unwrap();
    let written: Vec<PathBuf> = std::fs::read_dir(cache.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(written.len(), 1, "{written:?}");
    let name = written[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        name.starts_with("facts-project-") && name.ends_with(".jsonl"),
        "{name}"
    );
    let modified = std::fs::metadata(&written[0]).unwrap().modified().unwrap();
    let again = derive_into(&fixture(), &home, 0, cache.path()).unwrap();
    assert_eq!(again, first);
    assert_eq!(&again, facts);
    assert_eq!(
        std::fs::metadata(&written[0]).unwrap().modified().unwrap(),
        modified
    );
}

#[test]
fn unresolved_symbols_over_the_threshold_fail_naming_the_project() {
    let Some(_) = facts() else { return };
    let home = jdk_home().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("broken-project");
    let source = project.join("src/main/java/p");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(project.join(".vlie")).unwrap();
    std::fs::copy(
        fixture().join(".vlie/project.json"),
        project.join(".vlie/project.json"),
    )
    .unwrap();
    std::fs::write(
        source.join("A.java"),
        "package p;\nclass A { Missing m; }\n",
    )
    .unwrap();
    let cache = dir.path().join("cache");
    let error = derive_into(&project, &home, 0, &cache)
        .unwrap_err()
        .to_string();
    assert!(error.contains("broken-project"), "{error}");
    assert!(error.contains("--max-unresolved 0"), "{error}");
    let allowed = derive_into(&project, &home, 1, &cache).unwrap();
    assert_eq!(allowed.summary().unresolved, 1);
    assert_eq!(allowed.error_lines(&source.join("A.java")), vec![1]);
}
