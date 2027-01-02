// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which module names one file's compilation observes, which of them
//! `--limit-modules` hides, and which archive a name of its class path means
//! (REQ-6964).

use vlie_diagnostics::DiagnosticKind::{
    ImportModuleDoesNotRead, ModuleNotFound, PackageClashFromRequires, PackageNotVisible,
};

use crate::graphs::{MODULE_PATH, path_archives};
use crate::project::{DiagnosticProject as _, Project, range_of};

/// A project on [`path_archives`] compiled with `limit`, the arguments of
/// `--limit-modules` and then of `--add-modules`, when it isn't empty.
fn limited(files: &[(&str, &str)], limit: &str, added: &str) -> Project {
    let mut args = vec!["-p", MODULE_PATH, "-Xlint:all", "--limit-modules", limit];
    if !added.is_empty() {
        args.extend(["--add-modules", added]);
    }
    Project::new(files)
        .with_archives(path_archives())
        .javac(&args)
}

/// javac 27 resolves a required module only within the closure of the
/// modules `--limit-modules` names and those `--add-modules` names
/// themselves, whatever the modifiers of the `requires`. `java.base` and what
/// the limited module itself requires, when the limit names it, are within.
#[test]
fn a_limit_hides_a_required_module_outside_its_closure() {
    for (limit, added, name, hidden) in [
        ("java.base", "", "java.sql", true),
        ("java.sql", "", "java.sql", false),
        ("java.sql", "", "java.logging", false),
        ("java.logging", "", "java.sql", true),
        ("java.logging", "", "java.base", false),
        ("m", "", "java.sql", false),
        ("java.base", "java.sql", "java.sql", false),
        ("java.base", "java.sql", "java.logging", true),
        ("java.base", "ALL-SYSTEM", "java.sql", true),
        ("java.base", "", "lib", true),
        ("lib", "", "lib", false),
        ("lib", "", "dep", false),
        ("lib", "", "other", true),
        ("java.base", "lib", "lib", false),
        ("java.base", "lib", "dep", true),
        ("java.base", "ALL-MODULE-PATH", "lib", true),
        ("java.base", "", "auto", true),
    ] {
        for modifiers in ["", "transitive ", "static "] {
            let directive = format!("requires {modifiers}{name};");
            let text = format!("module m {{ {directive} }}\n");
            let case = format!("{directive} limited to {limit} adding {added:?}");
            let args = [name];
            let expected = [(ModuleNotFound, directive.as_str(), &args[..])];
            limited(&[("m/module-info.java", &text)], limit, added).expect(
                &case,
                "m/module-info.java",
                if hidden { &expected } else { &[] },
            );
        }
    }
}

/// javac reports a hidden module at the `module` keyword, so once however
/// many a descriptor requires, and an absent one at its own name.
#[test]
fn a_hidden_module_is_reported_where_the_declaration_starts() {
    let text = "/** The module. */\n@Deprecated\nopen module m {\n    requires gone;\n    \
                requires java.sql;\n    requires java.logging;\n}\n";
    let project = limited(&[("m/module-info.java", text)], "java.base", "");
    let keyword = range_of(text, "open ⟦module⟧ m").start();
    let found = project.module_diagnostics("m/module-info.java");
    let found: Vec<_> = found
        .iter()
        .map(|d| (d.kind, d.args[0].as_str(), d.reported_at() == keyword))
        .collect();
    assert_eq!(
        found,
        [
            (ModuleNotFound, "gone", false),
            (ModuleNotFound, "java.sql", true),
            (ModuleNotFound, "java.logging", true),
        ]
    );
}

/// javac 27 finds a hidden module for an `import module`, which it reports
/// as not read, and for the target of a qualified directive, which it accepts
/// without the warning an absent target gets.
#[test]
fn a_limit_hides_a_module_from_requires_alone() {
    let descriptor = "module m { exports pm to java.sql, lib; opens pm to java.sql; }\n";
    let source = "package pm;import module java.sql;import module lib;\nclass P {}\n";
    let files = [("m/module-info.java", descriptor), ("m/pm/P.java", source)];
    for limit in ["java.base", "java.sql,lib"] {
        let project = limited(&files, limit, "");
        project.expect(limit, "m/module-info.java", &[]);
        project.expect(
            limit,
            "m/pm/P.java",
            &[
                (
                    ImportModuleDoesNotRead,
                    "import module java.sql;",
                    &["java.sql"],
                ),
                (ImportModuleDoesNotRead, "import module lib;", &["lib"]),
            ],
        );
    }
}

/// A compiled module loses a `requires transitive` of a hidden module in
/// silence, so its readers don't read that module. A hidden module the
/// reader requires itself ends the compilation at the descriptor, and no
/// other error of the module follows from it.
#[test]
fn a_hidden_module_is_not_read_through_the_module_that_carries_it() {
    let files = [
        (
            "m/module-info.java",
            "module m { requires java.sql; requires lib; }\n",
        ),
        (
            "m/pm/P.java",
            "package pm;import java.util.logging.Logger;import dep.api.D;\
             import module java.logging;import module dep;\nclass P {}\n",
        ),
    ];
    limited(&files, "java.sql,lib", "").expect("within", "m/pm/P.java", &[]);
    limited(&files, "java.base", "java.sql,lib").expect(
        "outside",
        "m/pm/P.java",
        &[
            (
                PackageNotVisible,
                "import java.util.logging.Logger;",
                &["java.util.logging", "m", "java.logging"],
            ),
            (
                PackageNotVisible,
                "import dep.api.D;",
                &["dep.api", "m", "dep"],
            ),
            (
                ImportModuleDoesNotRead,
                "import module java.logging;",
                &["java.logging"],
            ),
            (ImportModuleDoesNotRead, "import module dep;", &["dep"]),
        ],
    );
    limited(&files, "java.base", "lib").expect("required and hidden", "m/pm/P.java", &[]);
}

/// A package clashes only with one of a module the limit leaves readable.
#[test]
fn a_hidden_modules_package_clashes_with_none() {
    let files = [(
        "m/module-info.java",
        "module m { requires lib; requires other; }\n",
    )];
    limited(&files, "lib,other", "").expect(
        "within",
        "m/module-info.java",
        &[(
            PackageClashFromRequires,
            "⟦module⟧ m",
            &["dep.api", "dep", "other", "m"],
        )],
    );
    limited(&files, "java.base", "lib,other").expect("outside", "m/module-info.java", &[]);
}

/// The limit never hides a module of the same compilation, whose own error
/// at a hidden `requires` is the only one, and hides a workspace module that
/// another compilation compiles, as any module of the module path.
#[test]
fn a_limit_hides_a_workspace_module_another_compilation_compiles() {
    let (a, z, use_z) = ("a/module-info.java", "z/module-info.java", "a/pa/A.java");
    let files = [
        (a, "module a { requires z; }\n"),
        (
            use_z,
            "package pa;import pz.Z;import java.sql.Driver;\nclass A {}\n",
        ),
        (
            z,
            "module z { requires transitive java.sql; exports pz; }\n",
        ),
        ("z/pz/Z.java", "package pz;\npublic class Z {}\n"),
    ];
    let hidden_sql = (
        ModuleNotFound,
        "requires transitive java.sql;",
        &["java.sql"][..],
    );
    let hidden_z = (ModuleNotFound, "requires z;", &["z"][..]);
    let unread = (
        PackageNotVisible,
        "import java.sql.Driver;",
        &["java.sql", "a", "java.sql"][..],
    );
    let units_of = |[a_unit, z_unit]: [&'static str; 2]| {
        [
            (a, a_unit),
            (use_z, a_unit),
            (z, z_unit),
            ("z/pz/Z.java", z_unit),
        ]
    };
    for (case, limit, added, other, at_a, at_use) in [
        ("no build model", "java.base", "", None, &[][..], &[][..]),
        ("one compilation", "java.base", "", Some(":a"), &[], &[]),
        (
            "two compilations",
            "java.base",
            "",
            Some(":z"),
            &[hidden_z],
            &[],
        ),
        (
            "two, one added",
            "java.base",
            "z",
            Some(":z"),
            &[],
            &[unread],
        ),
        ("two, one named", "z", "", Some(":z"), &[], &[]),
    ] {
        let mut project = limited(&files, limit, added);
        if let Some(other) = other {
            project = project.compiled(&units_of([":a", other]), None);
            if other == ":a" {
                project = project.on_module_source_path(&units_of(["a", "z"]));
            }
        }
        project.expect(case, a, at_a);
        project.expect(case, use_z, at_use);
        let at_z: &[_] = if limit == "z" { &[] } else { &[hidden_sql] };
        project.expect(case, z, at_z);
    }
}

/// REQ-9784: without a readable JDK, or with a module the limit reaches that
/// has no descriptor to follow, what the limit hides isn't known.
#[test]
fn a_limit_hides_nothing_while_its_closure_is_unknown() {
    let files = [("m/module-info.java", "module m { requires java.sql; }\n")];
    let limit = ["--limit-modules", "java.base"];
    Project::new(&files)
        .javac(&limit)
        .expect("no JDK", "m/module-info.java", &[]);
    limited(&files, "gone", "").expect("an absent module", "m/module-info.java", &[]);
    limited(&files, "java.base,gone", "").expect("beside one", "m/module-info.java", &[]);
}

/// Each option set has its own limit, read again when the options change.
#[test]
fn a_changed_limit_changes_which_modules_are_hidden() {
    let files = [("m/module-info.java", "module m { requires java.sql; }\n")];
    let hidden = [(ModuleNotFound, "requires java.sql;", &["java.sql"][..])];
    let mut project = Project::new(&files).with_archives(path_archives());
    for (limit, expected) in [
        ("java.base", &hidden[..]),
        ("java.sql", &[]),
        ("java.logging", &hidden[..]),
    ] {
        project = project.javac(&["--limit-modules", limit]);
        project.expect(limit, "m/module-info.java", expected);
    }
}
