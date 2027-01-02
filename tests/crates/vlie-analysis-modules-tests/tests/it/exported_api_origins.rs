// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the `exports` lint says of a type of another module in an exported
//! API: a client of the module reads only what it requires transitively
//! (JLS 7.7.1).

use vlie_diagnostics::DiagnosticKind::{
    ExportedApiTypeNotExported, ExportedApiTypeNotRequiredTransitive,
    ExportedApiTypeQualifiedExport,
};

use crate::archives::{Archives, ClassFile, ModuleInfo};
use crate::project::{DiagnosticProject as _, Expected, Project};

const LINT: &str = "-Xlint:exports";

/// The type `o.T` in the API of module `m` with `directives`, which module
/// `n` owns with `exports`; `a` passes `n` on, and `b` requires it alone.
fn of_source_module(directives: &str, exports: &str) -> Project {
    Project::new(&[
        (
            "m/module-info.java",
            &format!("module m {{ exports p; {directives} }}"),
        ),
        ("m/p/C.java", "package p; public class C { public o.T f; }"),
        ("n/module-info.java", &format!("module n {{ {exports} }}")),
        ("n/o/T.java", "package o; public enum T { }"),
        ("a/module-info.java", "module a { requires transitive n; }"),
        ("b/module-info.java", "module b { requires n; }"),
    ])
    .javac(&[LINT])
}

#[test]
fn a_type_of_another_module_is_read_by_the_clients_of_its_api() {
    let unread: &[Expected<'_>] = &[(
        ExportedApiTypeNotRequiredTransitive,
        "o⟦.T⟧",
        &["enum", "o.T", "n"],
    )];
    for (directives, expected) in [
        ("requires n;", unread),
        ("requires transitive n;", &[] as &[_]),
        ("requires transitive a;", &[]),
        ("requires a;", unread),
        ("requires n; requires transitive b;", unread),
        // What `gone` passes on is unknown.
        ("requires n; requires transitive gone;", &[]),
    ] {
        of_source_module(directives, "exports o;").expect(directives, "m/p/C.java", expected);
    }
}

#[test]
fn a_package_another_module_exports_to_this_one_is_closed_to_its_clients() {
    let qualified = (
        ExportedApiTypeQualifiedExport,
        "o⟦.T⟧",
        &["enum", "o.T", "n"] as &[&str],
    );
    of_source_module("requires transitive n;", "exports o to m;").expect(
        "read by the clients",
        "m/p/C.java",
        &[qualified],
    );
    of_source_module("requires n;", "exports o to m;").expect(
        "and unread by them",
        "m/p/C.java",
        &[
            qualified,
            (
                ExportedApiTypeNotRequiredTransitive,
                qualified.1,
                qualified.2,
            ),
        ],
    );
    // An unqualified export beside a qualified one decides, in either order.
    for exports in ["exports o to m; exports o;", "exports o; exports o to m;"] {
        of_source_module("requires transitive n;", exports).expect(exports, "m/p/C.java", &[]);
    }
}

/// A source the workspace attributes to no module is a missing fact.
#[test]
fn a_type_of_no_module_is_not_judged() {
    Project::new(&[
        ("m/module-info.java", "module m { exports p; }"),
        ("m/p/C.java", "package p; public class C { public o.T f; }"),
        ("x/o/T.java", "package o; public class T { }"),
    ])
    .javac(&[LINT])
    .expect("outside every module", "m/p/C.java", &[]);
}

/// The type `text` names in the API of module `m` with `requires`, read from
/// archives.
fn of_archives(requires: &str, text: &str, args: &[&str]) -> Project {
    let named = ModuleInfo {
        name: "named",
        requires: &[("java.base", false), ("java.sql", true)],
        exports: &[("open", &[]), ("closed", &["m"])],
        ..ModuleInfo::default()
    };
    let archives = Archives::new()
        .standard_jdk()
        .jar(
            "named.jar",
            Some(named),
            &[
                ClassFile::class("open/Open"),
                ClassFile::class("closed/Closed"),
            ],
        )
        .jar("automatic.jar", None, &[ClassFile::interface("auto/Auto")]);
    Project::new(&[
        (
            "m/module-info.java",
            &format!("module m {{ exports p; {requires} }}"),
        ),
        ("m/p/C.java", &format!("package p; {text}")),
    ])
    .with_archives(archives)
    .javac(&[&[LINT], args].concat())
}

#[test]
fn a_type_of_the_jdk_is_read_through_its_module() {
    let text = "public class C { public java.sql.Driver f; }";
    let unread: &[Expected<'_>] = &[(
        ExportedApiTypeNotRequiredTransitive,
        "sql⟦.Driver⟧",
        &["interface", "java.sql.Driver", "java.sql"],
    )];
    of_archives("requires java.sql;", text, &[]).expect("required", "m/p/C.java", unread);
    of_archives("requires transitive java.sql;", text, &[]).expect("passed on", "m/p/C.java", &[]);
    // `named` passes `java.sql` on, and `java.sql` `java.logging`.
    let logging = "public class C { public java.util.logging.Logger f; }";
    of_archives("requires transitive named;", logging, &[]).expect("twice", "m/p/C.java", &[]);
    of_archives(
        "requires transitive java.logging; requires java.sql;",
        text,
        &[],
    )
    .expect("the other way round", "m/p/C.java", unread);
    // Every module reads `java.base`.
    of_archives("", "public class C { public String f; }", &[]).expect("base", "m/p/C.java", &[]);
}

/// Each archive as the module the class path's jars stand for, and as the
/// one the module path makes it.
#[test]
fn a_type_of_an_archive_is_read_through_the_module_it_is() {
    let path: &[&str] = &["--module-path", "{lib}/named.jar:{lib}/automatic.jar"];
    for args in [&[] as &[&str], path] {
        let expect = |requires: &str, type_name: &str, expected: &[Expected<'_>]| {
            let text = format!("public class C {{ public {type_name} f; }}");
            of_archives(requires, &text, args).expect(
                &format!("{args:?} {requires}"),
                "m/p/C.java",
                expected,
            );
        };
        expect("requires transitive named;", "open.Open", &[]);
        expect(
            "requires named;",
            "open.Open",
            &[(
                ExportedApiTypeNotRequiredTransitive,
                "open⟦.Open⟧",
                &["class", "open.Open", "named"],
            )],
        );
        expect(
            "requires transitive named;",
            "closed.Closed",
            &[(
                ExportedApiTypeQualifiedExport,
                "closed⟦.Closed⟧",
                &["class", "closed.Closed", "named"],
            )],
        );
        expect("requires transitive automatic;", "auto.Auto", &[]);
        expect(
            "requires automatic;",
            "auto.Auto",
            &[(
                ExportedApiTypeNotRequiredTransitive,
                "auto⟦.Auto⟧",
                &["interface", "auto.Auto", "automatic"],
            )],
        );
        // An automatic module passes nothing on.
        expect(
            "requires java.sql; requires transitive automatic;",
            "java.sql.Driver",
            &[(
                ExportedApiTypeNotRequiredTransitive,
                "sql⟦.Driver⟧",
                &["interface", "java.sql.Driver", "java.sql"],
            )],
        );
    }
}

/// Beside a module path the class path is the unnamed module, which exports
/// nothing that a client reads.
#[test]
fn a_type_of_the_class_path_is_exported_to_no_client() {
    of_archives(
        "requires named;",
        "public class C { public auto.Auto f; }",
        &[
            "--module-path",
            "{lib}/named.jar",
            "--add-reads",
            "m=ALL-UNNAMED",
        ],
    )
    .expect(
        "class path",
        "m/p/C.java",
        &[(
            ExportedApiTypeNotExported,
            "auto⟦.Auto⟧",
            &["interface", "auto.Auto", "the unnamed module"],
        )],
    );
}

/// Without a module path each jar of the class path stands for the module it
/// would be there, which holds no other archive.
#[test]
fn an_archive_that_is_no_jar_is_no_module() {
    let unread: &[Expected<'_>] = &[(
        ExportedApiTypeNotRequiredTransitive,
        "auto⟦.Auto⟧",
        &["interface", "auto.Auto", "automatic"],
    )];
    for (name, expected) in [("automatic.jar", unread), ("automatic.zip", &[])] {
        let archives =
            Archives::new()
                .standard_jdk()
                .jar(name, None, &[ClassFile::interface("auto/Auto")]);
        Project::new(&[
            ("m/module-info.java", "module m { exports p; }"),
            (
                "m/p/C.java",
                "package p; public class C { public auto.Auto f; }",
            ),
        ])
        .with_archives(archives)
        .javac(&[LINT])
        .expect(name, "m/p/C.java", expected);
    }
}

#[test]
fn a_class_file_annotation_is_documented_by_its_own_annotations() {
    let archives = Archives::new().standard_jdk().jar(
        "notes.jar",
        None,
        &[
            ClassFile {
                documented: true,
                ..ClassFile::annotation("note/Doc")
            },
            ClassFile {
                documented: true,
                targets: Some(&["METHOD"]),
                ..ClassFile::annotation("note/OnMethod")
            },
            ClassFile {
                documented: true,
                targets: Some(&["FIELD", "PARAMETER"]),
                ..ClassFile::annotation("note/OnParameter")
            },
            ClassFile::annotation("note/Plain"),
        ],
    );
    Project::new(&[
        (
            "m/module-info.java",
            "module m { exports p; requires notes; }",
        ),
        (
            "m/p/C.java",
            "package p; @note.Doc @note.Plain public record C(@note.OnMethod int x, \
             @note.OnParameter int y) { }",
        ),
    ])
    .with_archives(archives)
    .javac(&[LINT])
    .expect(
        "class files",
        "m/p/C.java",
        &[
            (
                ExportedApiTypeNotRequiredTransitive,
                "note⟦.Doc⟧",
                &["class", "note.Doc", "notes"],
            ),
            (
                ExportedApiTypeNotRequiredTransitive,
                "note⟦.OnParameter⟧",
                &["class", "note.OnParameter", "notes"],
            ),
        ],
    );
}
