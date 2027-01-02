// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What `import module M;` asks of `M` (JLS 7.5.5): that it exists, and that
//! the module of the importing file reads it.

use vlie_diagnostics::DiagnosticKind::{
    ImportModuleDoesNotRead, ImportModuleDoesNotReadUnnamed, ImportModuleNotFound,
};

use crate::archives::{Archives, ModuleInfo};
use crate::project::{DiagnosticProject as _, Expected, Project};

/// A JDK and the named module `lib`, which passes `java.sql` on.
fn archives() -> Archives {
    let lib = ModuleInfo {
        name: "lib",
        requires: &[("java.base", false), ("java.sql", true)],
        ..ModuleInfo::default()
    };
    Archives::new()
        .standard_jdk()
        .jar("lib.jar", Some(lib), &[])
}

#[test]
fn a_named_module_imports_the_modules_it_reads() {
    let cases: &[(&str, &str, &[Expected<'_>])] = &[
        ("", "java.base", &[]),
        ("", "m", &[]),
        ("requires java.sql;", "java.sql", &[]),
        // Passed on by `java.sql`.
        ("requires java.sql;", "java.logging", &[]),
        (
            "",
            "java.sql",
            &[(
                ImportModuleDoesNotRead,
                "⟦import module java.sql;⟧",
                &["java.sql"],
            )],
        ),
        (
            "requires java.logging;",
            "java.sql",
            &[(
                ImportModuleDoesNotRead,
                "⟦import module java.sql;⟧",
                &["java.sql"],
            )],
        ),
        ("requires n;", "n", &[]),
        (
            "",
            "n",
            &[(ImportModuleDoesNotRead, "⟦import module n;⟧", &["n"])],
        ),
        (
            "requires java.sql;",
            "java.gone",
            &[(
                ImportModuleNotFound,
                "⟦import module java.gone;⟧",
                &["java.gone"],
            )],
        ),
    ];
    for (requires, imported, expected) in cases {
        let text = format!("import module {imported}; class C {{ }}");
        Project::new(&[
            ("m/module-info.java", &format!("module m {{ {requires} }}")),
            ("m/p/C.java", &format!("package p; {text}")),
            ("n/module-info.java", "module n { }"),
        ])
        .with_archives(archives())
        .expect(requires, "m/p/C.java", expected);
    }
}

/// javac reads the descriptor's own imports as the module's.
#[test]
fn a_descriptor_imports_what_its_module_reads() {
    let text = "import module java.sql; import module java.base; module m { }";
    Project::new(&[("m/module-info.java", text)])
        .with_archives(archives())
        .expect(
            text,
            "m/module-info.java",
            &[(
                ImportModuleDoesNotRead,
                "⟦import module java.sql;⟧",
                &["java.sql"],
            )],
        );
}

#[test]
fn the_unnamed_module_imports_the_modules_it_resolves() {
    let hidden = "⟦import module jdk.hidden;⟧";
    let lib = "⟦import module lib;⟧";
    let cases: &[(&[&str], &str, &[Expected<'_>])] = &[
        (&[], "java.sql", &[]),
        // A module that exports nothing is no root of the unnamed module.
        (
            &[],
            "jdk.hidden",
            &[(ImportModuleDoesNotReadUnnamed, hidden, &["jdk.hidden"])],
        ),
        (&["--add-modules", "jdk.hidden"], "jdk.hidden", &[]),
        (
            &["--module-path", "{lib}/lib.jar"],
            "lib",
            &[(ImportModuleDoesNotReadUnnamed, lib, &["lib"])],
        ),
        (
            &["--module-path", "{lib}/lib.jar", "--add-modules", "lib"],
            "lib",
            &[],
        ),
        // Of a class path archive javac knows no module, and the class path
        // may be a module path the project does not state.
        (&[], "lib", &[]),
        (
            &[],
            "gone",
            &[(ImportModuleNotFound, "⟦import module gone;⟧", &["gone"])],
        ),
    ];
    for (args, imported, expected) in cases {
        let text = format!("import module {imported}; class C {{ }}");
        Project::new(&[("C.java", &text)])
            .with_archives(archives())
            .javac(args)
            .expect(&format!("{args:?} {text}"), "C.java", expected);
    }
}

/// Without a JDK's modules, which of them the unnamed module resolves is a
/// missing fact, and each module a JDK is known to have is taken to exist.
#[test]
fn a_platform_module_is_taken_to_exist_without_a_jdk() {
    let text = "import module java.sql; import module jdk.compiler; \
                import module gone; class C { }";
    Project::new(&[("C.java", text)]).expect(
        text,
        "C.java",
        &[(ImportModuleNotFound, "⟦import module gone;⟧", &["gone"])],
    );
}

#[test]
fn each_module_import_is_read_and_no_other_import() {
    let text = "import module gone; import java.util.List; import module lost; \
                import static java.lang.Object.*; import module ; class C { }";
    Project::new(&[("C.java", text)]).expect(
        text,
        "C.java",
        &[
            (ImportModuleNotFound, "⟦import module gone;⟧", &["gone"]),
            (ImportModuleNotFound, "⟦import module lost;⟧", &["lost"]),
        ],
    );
}

/// Before Java 25 the import is no feature of the language, which the parse
/// says.
#[test]
fn a_module_import_is_checked_from_java_25() {
    let text = "import module gone; class C { }";
    let missing: &[Expected<'_>] = &[(ImportModuleNotFound, "⟦import module gone;⟧", &["gone"])];
    for (level, expected) in [(24, &[] as &[_]), (25, missing)] {
        Project::new(&[("C.java", text)]).java(level).expect(
            &format!("Java {level}"),
            "C.java",
            expected,
        );
    }
}
