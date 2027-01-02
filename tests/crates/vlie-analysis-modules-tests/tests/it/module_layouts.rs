// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where the files of a module lie: on a module source path, on a source
//! path, or in one compilation with another module's (JLS 7.4.3, 7.7).

use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind::{
    DuplicateModuleOnSourcePath, FileNotOnSourcePath, ModuleInfoNotAtModuleRoot,
    ModuleInfoWithoutModule, ModuleNameMismatch, NotInModuleOnModuleSourcePath,
    PackageInOtherModule, TooManyModules, UnnamedPackageInNamedModule,
};
use vlie_salsa::ModulePlacement;

use crate::archives::{Archives, ClassFile, ModuleInfo};
use crate::project::{DiagnosticProject as _, Expected, Project};

#[test]
fn a_descriptor_declares_the_module_its_directory_names_from_its_root() {
    let cases: &[(&str, &str, &str, &[Expected<'_>])] = &[
        ("src/a.b/module-info.java", "src/a.b", "module a.b { }", &[]),
        (
            "src/a.b/module-info.java",
            "src/a.b",
            "open module a.c { }",
            &[(ModuleNameMismatch, "⟦a.c⟧", &["a.c", "a.b"])],
        ),
        (
            "src/a.b/module-info.java",
            "src/a.b",
            "module a { }",
            &[(ModuleNameMismatch, "module ⟦a⟧", &["a", "a.b"])],
        ),
        // Below its root, where its name is not compared.
        (
            "src/a.b/sub/module-info.java",
            "src/a.b",
            "open module other { }",
            &[(ModuleInfoNotAtModuleRoot, "⟦module⟧", &["a.b"])],
        ),
    ];
    for (path, root, text, expected) in cases {
        Project::new(&[(path, text)])
            .on_module_source_path(&[(path, root)])
            .expect(text, path, expected);
    }
}

/// The parse reports what the declaration lacks, and no module `''` is
/// compared with the directory's.
#[test]
fn a_declaration_cut_short_has_no_name_to_compare() {
    let path = "src/a/module-info.java";
    for text in [
        "module { }",
        "module",
        "open { }",
        "open ;",
        "open module",
        "module a",
    ] {
        Project::new(&[(path, text)])
            .on_module_source_path(&[(path, "src/a")])
            .expect(text, path, &[]);
    }
}

#[test]
fn a_module_on_two_entries_of_a_module_source_path_is_a_duplicate_on_the_later() {
    let first = ("one/a/module-info.java", "module a { }");
    let second = ("two/a/module-info.java", "/* same */ open module a { }");
    let roots: &[(&str, &str)] = &[(first.0, "one/a"), (second.0, "two/a")];
    let duplicate: &[Expected<'_>] = &[(DuplicateModuleOnSourcePath, "⟦module⟧", &["a"])];

    let project = Project::new(&[first, second]).on_module_source_path(roots);
    project.expect("the first", first.0, &[]);
    project.expect("the second", second.0, duplicate);

    let project = Project::new(&[first, second])
        .on_module_source_path(roots)
        .compiled(&[(first.0, "x"), (second.0, "y")], None);
    project.expect("another compilation's", second.0, &[]);

    // The first descriptor is on no module source path.
    let project = Project::new(&[first, second]).on_module_source_path(&roots[1..]);
    project.expect("one placed", second.0, &[]);
}

#[test]
fn a_compilation_without_a_module_source_path_compiles_one_module() {
    let first = ("one/module-info.java", "module a { }");
    let second = ("two/module-info.java", "module b { }");
    let too_many: &[Expected<'_>] = &[(TooManyModules, "⟦module⟧", &[])];

    let project =
        Project::new(&[first, second]).compiled(&[(first.0, "main"), (second.0, "main")], None);
    project.expect("the first", first.0, &[]);
    project.expect("the second", second.0, too_many);

    for (case, compiled) in [
        (
            "other compilations",
            &[(first.0, "x"), (second.0, "y")] as &[_],
        ),
        ("only the first known", &[(first.0, "main")]),
        ("only the second known", &[(second.0, "main")]),
    ] {
        Project::new(&[first, second])
            .compiled(compiled, None)
            .expect(case, second.0, &[]);
    }
    Project::new(&[first, second]).expect("no compilation known", second.0, &[]);
    Project::new(&[first, second])
        .on_module_source_path(&[(first.0, "one")])
        .compiled(&[(first.0, "main"), (second.0, "main")], None)
        .expect("the first on a module source path", second.0, &[]);
}

#[test]
fn a_descriptor_file_on_a_module_source_path_declares_a_module() {
    let path = "src/a/module-info.java";
    let cases: &[(&str, &[Expected<'_>])] = &[
        (
            "package p; class C { }",
            &[(ModuleInfoWithoutModule, "⟦package p;⟧", &[])],
        ),
        (
            "interface C { }",
            &[(ModuleInfoWithoutModule, "⟦interface C { }⟧", &[])],
        ),
        ("module a { }", &[]),
    ];
    for (text, expected) in cases {
        Project::new(&[(path, text)])
            .on_module_source_path(&[(path, "src/a")])
            .expect(text, path, expected);
        // Compiling a single module, javac reads an ordinary file there.
        Project::new(&[(path, text)]).expect(text, path, &[]);
    }
}

/// With nothing in the file, javac reports at its end.
#[test]
fn an_empty_descriptor_file_is_reported_at_its_end() {
    let path = "src/a/module-info.java";
    for text in ["", "// nothing\n"] {
        let project = Project::new(&[(path, text)]).on_module_source_path(&[(path, "src/a")]);
        let found = project.module_diagnostics(path);
        let places: Vec<_> = found
            .iter()
            .map(|d| {
                (
                    d.kind,
                    usize::from(d.range.start()),
                    usize::from(d.range.end()),
                )
            })
            .collect();
        assert_eq!(
            places,
            [(ModuleInfoWithoutModule, text.len(), text.len())],
            "{text:?}"
        );
    }
}

#[test]
fn a_file_of_a_module_source_path_declares_a_package() {
    let path = "src/a/p/C.java";
    let cases: &[(&str, &[Expected<'_>])] = &[
        ("package p; class C { }", &[]),
        ("import java.util.*;", &[]),
        (
            "class C { }",
            &[(UnnamedPackageInNamedModule, "⟦class C { }⟧", &[])],
        ),
        (
            "interface I { } enum E { }",
            &[(UnnamedPackageInNamedModule, "⟦interface I { }⟧", &[])],
        ),
        (
            "enum E { }",
            &[(UnnamedPackageInNamedModule, "⟦enum E { }⟧", &[])],
        ),
        (
            "record R() { }",
            &[(UnnamedPackageInNamedModule, "⟦record R() { }⟧", &[])],
        ),
        (
            "@interface A { }",
            &[(UnnamedPackageInNamedModule, "⟦@interface A { }⟧", &[])],
        ),
    ];
    for (text, expected) in cases {
        let files = &[("src/a/module-info.java", "module a { }"), (path, text)];
        Project::new(files)
            .on_module_source_path(&[(files[0].0, "src/a"), (path, "src/a")])
            .expect(text, path, expected);
        // javac compiles it in its single-module mode, and where the build
        // patches it into the module.
        Project::new(files).expect(text, path, &[]);
        Project::new(files)
            .placed(vec![(
                path,
                ModulePlacement::Patch {
                    name: SmolStr::new("a"),
                },
            )])
            .expect(text, path, &[]);
    }
}

#[test]
fn a_file_outside_every_directory_of_a_module_source_path_is_in_no_module() {
    let args = &["--module-source-path", "src"];
    let inside = ("src/a/p/C.java", "package p; class C { }");
    let outside = "other/D.java";
    let cases: &[(&str, &[Expected<'_>])] = &[
        (
            "/* a */ package q; class D { }",
            &[(NotInModuleOnModuleSourcePath, "⟦package⟧", &[])],
        ),
        (
            "@Deprecated class D { }",
            &[(NotInModuleOnModuleSourcePath, "⟦@⟧", &[])],
        ),
        // Nothing but comments defines nothing.
        ("// nothing\n", &[]),
    ];
    for (text, expected) in cases {
        let files = &[inside, (outside, text)];
        let project = Project::new(files)
            .javac(args)
            .on_module_source_path(&[(inside.0, "src/a")]);
        project.expect(text, outside, expected);
        project.expect("inside", inside.0, &[]);
        Project::new(files).expect("no module source path", outside, &[]);
    }
    // Beside a descriptor of its own, the file is that module's.
    Project::new(&[
        ("x/module-info.java", "module x { }"),
        ("x/q/D.java", "package q;"),
    ])
    .javac(args)
    .expect("owned", "x/q/D.java", &[]);
}

const DESCRIPTOR: (&str, &str) = ("src/module-info.java", "module m { }");

#[test]
fn a_file_of_a_module_lies_on_the_source_path_it_is_compiled_with() {
    let stray = ("gen/p/C.java", "/* x */ package p; class C { }");
    let files = &[DESCRIPTOR, stray];
    let both = &[(DESCRIPTOR.0, "main"), (stray.0, "main")];
    let reported: &[Expected<'_>] = &[(FileNotOnSourcePath, "⟦package⟧", &[])];

    let compiled = |output| Project::new(files).compiled(both, output);
    compiled(None)
        .source_path(&["src"], &[])
        .expect("off the path", stray.0, reported);
    compiled(None)
        .source_path(&["src"], &[])
        .expect("the descriptor, on it", DESCRIPTOR.0, &[]);
    compiled(None)
        .source_path(&["src", "gen"], &[])
        .expect("on a second entry", stray.0, &[]);
    compiled(None).expect("no source path", stray.0, &[]);
    compiled(None)
        .source_path(&[], &[])
        .expect("an empty source path", stray.0, reported);

    // `-d` of the compilation is a place of the module's files too.
    compiled(Some("gen"))
        .source_path(&["src"], &[])
        .expect("in the class output", stray.0, &[]);
    compiled(Some("generated"))
        .source_path(&["src"], &[])
        .expect("beside the class output", stray.0, reported);

    // A patched file lies in the patch location.
    compiled(None)
        .source_path(&["src"], &[])
        .placed(vec![(
            stray.0,
            ModulePlacement::Patch {
                name: SmolStr::new("m"),
            },
        )])
        .expect("patched", stray.0, &[]);
}

#[test]
fn a_file_of_no_module_may_lie_off_the_source_path() {
    let stray = ("gen/p/C.java", "package p; class C { }");
    Project::new(&[stray])
        .compiled(&[(stray.0, "main")], None)
        .source_path(&["src"], &[])
        .expect("no descriptor", stray.0, &[]);
    Project::new(&[DESCRIPTOR, stray])
        .compiled(&[(DESCRIPTOR.0, "other"), (stray.0, "main")], None)
        .source_path(&["elsewhere"], &[])
        .expect("another compilation's descriptor", stray.0, &[]);
}

/// javac finds the descriptor at the root of a source path entry itself
/// (`ModuleFinder.findSingleModule`).
#[test]
fn a_descriptor_the_source_path_holds_names_the_module_uncompiled() {
    let stray = ("gen/p/C.java", "package p; class C { }");
    let descriptor_at = |path: &'static str| {
        Project::new(&[(path, "module m { }"), stray])
            .compiled(&[(stray.0, "main")], None)
            .source_path(&["src"], &[path])
    };
    descriptor_at("src/module-info.java").expect(
        "at an entry's root",
        stray.0,
        &[(FileNotOnSourcePath, "⟦package⟧", &[])],
    );
    descriptor_at("src/below/module-info.java").expect("below the root", stray.0, &[]);
}

/// Asserts the one report of `package p.q;` in `m/p/q/C.java` of module `m`
/// with `directives`, beside the module `n` with `exports`.
fn expect_package_of_n(directives: &str, exports: &str, expected: &[Expected<'_>]) {
    let own = format!("module m {{ {directives} }}");
    let other = format!("module n {{ {exports} }}");
    Project::new(&[
        ("m/module-info.java", &own),
        ("m/p/q/C.java", "/* x */ package p.q; class C { }"),
        ("n/module-info.java", &other),
        ("n/p/q/D.java", "package p.q; public class D { }"),
    ])
    .expect(&format!("{own} {other}"), "m/p/q/C.java", expected);
}

#[test]
fn a_package_of_a_module_is_exported_to_it_by_no_other() {
    let reported: &[Expected<'_>] = &[(PackageInOtherModule, "⟦package p.q;⟧", &["p.q", "n"])];
    expect_package_of_n("requires n;", "exports p.q;", reported);
    expect_package_of_n("requires n;", "exports p.q to m;", reported);
    expect_package_of_n("requires n;", "exports p.q to java.sql;", &[]);
    expect_package_of_n("requires n;", "", &[]);
    expect_package_of_n("", "exports p.q;", &[]);
    expect_package_of_n("requires n;", "exports p;", &[]);
}

#[test]
fn a_file_of_the_unnamed_module_declares_no_package_a_resolved_module_exports() {
    let lib = ModuleInfo {
        name: "lib",
        exports: &[("p", &[])],
        ..ModuleInfo::default()
    };
    let cases: &[(&str, &[&str], u8, &[Expected<'_>])] = &[
        (
            "java.sql",
            &[],
            25,
            &[(
                PackageInOtherModule,
                "⟦package java.sql;⟧",
                &["java.sql", "java.sql"],
            )],
        ),
        // Exported to `java.sql` alone.
        ("jdk.internal.misc", &[], 25, &[]),
        ("p", &[], 25, &[]),
        ("p", &["--module-path", "{lib}/lib.jar"], 25, &[]),
        (
            "p",
            &["--module-path", "{lib}/lib.jar", "--add-modules", "lib"],
            25,
            &[(PackageInOtherModule, "⟦package p;⟧", &["p", "lib"])],
        ),
        // No module system.
        ("java.sql", &[], 8, &[]),
    ];
    for (package, args, level, expected) in cases {
        let text = format!("package {package}; class C {{ }}");
        let archives =
            Archives::new()
                .standard_jdk()
                .jar("lib.jar", Some(lib), &[ClassFile::class("p/D")]);
        Project::new(&[("C.java", &text)])
            .with_archives(archives)
            .javac(args)
            .java(*level)
            .expect(&format!("{text} {args:?} {level}"), "C.java", expected);
    }
}

/// Whether the file is in the unnamed module is unknown beside a module of
/// the workspace that does not hold it, and a file without a package
/// declares none.
#[test]
fn a_package_is_compared_only_where_the_module_of_its_file_is_known() {
    Project::new(&[
        ("m/module-info.java", "module m { }"),
        ("C.java", "package java.sql; class C { }"),
    ])
    .with_archives(Archives::new().standard_jdk())
    .expect("unknown", "C.java", &[]);
    Project::new(&[("C.java", "class C { }")])
        .with_archives(Archives::new().standard_jdk())
        .expect("no package", "C.java", &[]);
}

#[test]
fn a_kotlin_file_has_no_module_diagnostics() {
    let text = "package java.sql\nclass C : sun.nio.ch.Hidden()";
    let project = Project::new(&[("C.kt", text)])
        .with_archives(Archives::new().standard_jdk())
        .compiled(&[("C.kt", "main")], Some("out"));
    project.expect("Kotlin", "C.kt", &[]);
}
