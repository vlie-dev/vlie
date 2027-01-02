// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a module declaration reports about the modules it requires: one that
//! does not exist, a cycle, and two that export one package (JLS 7.7.1).

use vlie_diagnostics::DiagnosticKind::{CyclicRequires, ModuleNotFound, PackageClashFromRequires};

use crate::archives::{Archives, ModuleInfo};
use crate::project::{DiagnosticProject as _, Expected, Project};

/// The modules `descriptors`, each in the directory of its name.
fn modules(descriptors: &[(&str, &str)]) -> Project {
    let paths: Vec<String> = descriptors
        .iter()
        .map(|(name, _)| format!("{name}/module-info.java"))
        .collect();
    let files: Vec<(&str, &str)> = paths
        .iter()
        .zip(descriptors)
        .map(|(path, (_, text))| (path.as_str(), *text))
        .collect();
    Project::new(&files)
}

/// Asserts what each module of a case reports, by its name.
fn expect_each(case: &str, project: &Project, expected: &[(&str, &[Expected<'_>])]) {
    for (module, expected) in expected {
        project.expect(case, &format!("{module}/module-info.java"), expected);
    }
}

#[test]
fn a_required_module_exists_in_the_sources_or_the_platform() {
    let project = modules(&[
        (
            "m",
            "module m { requires n; requires gone; requires n.gone; requires java.sql; }",
        ),
        ("n", "module n { }"),
    ]);
    expect_each(
        "sources without a JDK, whose java.* modules are taken to exist",
        &project,
        &[
            (
                "m",
                &[
                    (ModuleNotFound, "⟦requires gone;⟧", &["gone"]),
                    (ModuleNotFound, "⟦requires n.gone;⟧", &["n.gone"]),
                ],
            ),
            ("n", &[]),
        ],
    );
}

#[test]
fn a_required_module_exists_in_the_archives_of_the_compilation() {
    let named = ModuleInfo {
        name: "lib.named",
        ..ModuleInfo::default()
    };
    let archives = Archives::new()
        .standard_jdk()
        .jar("anything.jar", Some(named), &[])
        .jar("lib-automatic-1.2.jar", None, &[]);
    modules(&[(
        "m",
        "module m { requires java.sql; requires java.gone; requires lib.named; \
         requires lib.automatic; requires anything; }",
    )])
    .with_archives(archives)
    .expect(
        "archives",
        "m/module-info.java",
        &[
            (ModuleNotFound, "⟦requires java.gone;⟧", &["java.gone"]),
            (ModuleNotFound, "⟦requires anything;⟧", &["anything"]),
        ],
    );
}

/// The parse reports the missing name, and the directives beside it are read.
#[test]
fn a_directive_without_a_name_leaves_the_others_checked() {
    for text in [
        "module m { requires ; requires gone; }",
        "module m { requires gone; exports ; provides ; uses ; opens ; }",
    ] {
        modules(&[("m", text)]).expect(
            text,
            "m/module-info.java",
            &[(ModuleNotFound, "⟦requires gone;⟧", &["gone"])],
        );
    }
}

/// A second declaration in the file is read as the first is.
#[test]
fn each_module_of_one_file_is_checked() {
    modules(&[(
        "m",
        "module m { requires gone; } module n { requires lost; }",
    )])
    .expect(
        "two modules",
        "m/module-info.java",
        &[
            (ModuleNotFound, "⟦requires gone;⟧", &["gone"]),
            (ModuleNotFound, "⟦requires lost;⟧", &["lost"]),
        ],
    );
}

#[test]
fn a_cycle_is_reported_at_the_name_that_leads_back() {
    let itself = modules(&[("m", "module m { requires m; }")]);
    expect_each(
        "itself",
        &itself,
        &[("m", &[(CyclicRequires, "requires ⟦m⟧;", &["m"])])],
    );

    let three = modules(&[
        (
            "a",
            "module a { requires d; requires static transitive b.b; }",
        ),
        ("b", "module b.b { requires c; }"),
        ("c", "module c { requires a; }"),
        ("d", "module d { }"),
    ]);
    expect_each(
        "three modules and one beside them",
        &three,
        &[
            ("a", &[(CyclicRequires, "transitive ⟦b.b⟧;", &["b.b"])]),
            ("b", &[(CyclicRequires, "requires ⟦c⟧;", &["c"])]),
            ("c", &[(CyclicRequires, "requires ⟦a⟧;", &["a"])]),
            ("d", &[]),
        ],
    );
}

#[test]
fn a_module_that_only_leads_to_a_cycle_or_to_one_module_twice_has_none() {
    let project = modules(&[
        ("a", "module a { requires b; }"),
        ("b", "module b { requires c; }"),
        ("c", "module c { requires b; }"),
    ]);
    expect_each("before the cycle", &project, &[("a", &[])]);

    let project = modules(&[
        ("a", "module a { requires b; requires c; }"),
        ("b", "module b { requires d; }"),
        ("c", "module c { requires d; }"),
        ("d", "module d { }"),
    ]);
    expect_each(
        "a diamond",
        &project,
        &[("a", &[]), ("b", &[]), ("c", &[]), ("d", &[])],
    );
}

/// Every module requires every later one: 2^40 paths, 40 modules to visit.
#[test]
fn a_module_reached_by_many_paths_is_visited_once() {
    let descriptors: Vec<(String, String)> = (0..40)
        .map(|index| {
            let requires: String = (index + 1..40)
                .map(|later| format!("requires m{later}x; "))
                .collect();
            let name = format!("m{index}x");
            let text = format!("module {name} {{ {requires}}}");
            (name, text)
        })
        .collect();
    let descriptors: Vec<(&str, &str)> = descriptors
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    modules(&descriptors).expect("first of 40", "m0x/module-info.java", &[]);
}

/// A module exporting `package`, with a class in it.
fn exporting(name: &str, directives: &str, package: &str) -> [(String, String); 2] {
    [
        (
            format!("{name}/module-info.java"),
            format!("module {name} {{ {directives} }}"),
        ),
        (
            format!("{name}/{package}/C.java"),
            format!("package {package}; public class C {{ }}"),
        ),
    ]
}

#[test]
fn two_modules_a_module_reads_do_not_export_one_package_to_it() {
    let clash: &[Expected<'_>] = &[(
        PackageClashFromRequires,
        "⟦module⟧ m",
        &["p", "a", "b", "m"],
    )];
    let cases: &[(&str, &str, &str, &str, &[Expected<'_>])] = &[
        (
            "both required",
            "requires a; requires b;",
            "exports p;",
            "exports p;",
            clash,
        ),
        (
            "one read through the other",
            "requires a;",
            "requires transitive b; exports p;",
            "exports p;",
            clash,
        ),
        (
            "exported to this module",
            "requires a; requires b;",
            "exports p to m;",
            "exports p to x, m;",
            clash,
        ),
        (
            "one exported to another module",
            "requires a; requires b;",
            "exports p;",
            "exports p to a;",
            &[],
        ),
        (
            "one not exported",
            "requires a; requires b;",
            "exports p;",
            "opens p;",
            &[],
        ),
        (
            "one not read",
            "requires a;",
            "requires b; exports p;",
            "exports p;",
            &[],
        ),
    ];
    for (case, own, first, second, expected) in cases {
        let mut files = vec![(
            "m/module-info.java".to_string(),
            format!("module m {{ {own} }}"),
        )];
        files.extend(exporting("a", first, "p"));
        files.extend(exporting("b", second, "p"));
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        Project::new(&files).expect(case, "m/module-info.java", expected);
    }
}

#[test]
fn a_release_without_modules_reads_no_packages_to_clash() {
    let mut files = vec![(
        "m/module-info.java".to_string(),
        "module m { requires a; requires b; }".to_string(),
    )];
    files.extend(exporting("a", "exports p;", "p"));
    files.extend(exporting("b", "exports p;", "p"));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    Project::new(&files)
        .java(8)
        .expect("Java 8", "m/module-info.java", &[]);
}
