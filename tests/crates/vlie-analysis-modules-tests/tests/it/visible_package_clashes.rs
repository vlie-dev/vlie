// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which modules make a package visible to a file that declares the same
//! package (JLS 7.4.3).

use vlie_diagnostics::DiagnosticKind::PackageInOtherModule;

use crate::archives::{Archives, ClassFile, ModuleInfo};
use crate::graphs::assign;
use crate::project::{DiagnosticProject as _, Expected, Project};

const USE: &str = "a/shared/A.java";

/// Module `a` declaring package `shared` beside `b`, which `directives`
/// describe.
fn beside(requires: &str, directives: &str) -> Project {
    Project::new(&[
        (
            "a/module-info.java",
            &format!("module a {{ {requires} }}\n"),
        ),
        (USE, "package shared;\nclass A {}\n"),
        (
            "b/module-info.java",
            &format!("module b {{ {directives} }}\n"),
        ),
        ("b/shared/B.java", "package shared;\npublic class B {}\n"),
        ("c/module-info.java", "module c { exports shared; }\n"),
        ("c/shared/C.java", "package shared;\npublic class C {}\n"),
    ])
}

fn held_by<'a>(args: &'a [&'a str]) -> Expected<'a> {
    (PackageInOtherModule, "package shared;", args)
}

/// Only a package a module the file's own reads exports to it is visible
/// there; the first such module in declaration order is named.
#[test]
fn a_declared_package_clashes_with_one_a_read_module_exports() {
    let (b, c) = (held_by(&["shared", "b"]), held_by(&["shared", "c"]));
    for (requires, directives, expected) in [
        ("requires b;", "exports shared;", &[b][..]),
        ("requires b;", "exports shared to a;", &[b]),
        ("requires b;", "exports shared to x;", &[]),
        ("requires b;", "", &[]),
        ("", "exports shared;", &[]),
        ("requires b;", "requires transitive c;", &[c]),
        ("requires b;", "requires c;", &[]),
        ("requires c; requires b;", "exports shared;", &[c]),
        ("requires b; requires c;", "exports shared;", &[b]),
        ("requires ghost; requires b;", "exports shared;", &[b]),
        ("requires ghost;", "exports shared;", &[]),
        ("requires a;", "exports shared;", &[]),
    ] {
        let case = format!("module a {{ {requires} }} module b {{ {directives} }}");
        beside(requires, directives).expect(&case, USE, expected);
    }
}

/// An added export makes a package visible as a declared one does, and an
/// added read follows the reads of its target.
#[test]
fn an_added_export_or_read_makes_a_package_visible() {
    let b = [held_by(&["shared", "b"])];
    let c = [held_by(&["shared", "c"])];
    for (requires, args, expected) in [
        ("requires b;", &["--add-exports", "b/shared=a"][..], &b[..]),
        ("requires b;", &["--add-exports", "b/shared=x"], &[]),
        (
            "requires b;",
            &["--add-exports", "b/shared=ALL-UNNAMED"],
            &[],
        ),
        ("", &["--add-exports", "b/shared=a"], &[]),
        ("", &["--add-reads", "a=c"], &c),
        ("", &["--add-reads", "b=c"], &[]),
        ("", &["--add-reads", "a=ALL-UNNAMED"], &c),
    ] {
        beside(requires, "")
            .javac(args)
            .expect(&args.join(" "), USE, expected);
    }
}

/// A module the build model hides from the file's build module makes
/// nothing visible, though the workspace compiles it.
#[test]
fn an_unobserved_module_makes_no_package_visible() {
    let with_edges = |edges: &[&str]| {
        let mut project = beside("requires b;", "exports shared; requires transitive c;");
        assign(
            &mut project,
            &[
                ("a/module-info.java", ":a"),
                (USE, ":a"),
                ("b/module-info.java", ":b"),
                ("c/module-info.java", ":c"),
            ],
            &[(":a", edges), (":b", &[]), (":c", &[])],
        );
        project
    };
    let b = [held_by(&["shared", "b"])];
    with_edges(&[":b"]).expect("observed", USE, &b);
    with_edges(&[]).expect("hidden", USE, &[]);
}

/// The modules of the module path and the JDK export their packages to
/// named and unnamed readers, an automatic module every package it holds.
#[test]
fn a_package_of_the_module_path_or_the_jdk_clashes_when_exported() {
    let build = |requires: &str, package: &str, args: &[&str]| {
        let exporting = ModuleInfo {
            name: "explicit",
            exports: &[("out", &[]), ("out.to.a", &["a"])],
            ..ModuleInfo::default()
        };
        let archives = Archives::new()
            .standard_jdk()
            .jar(
                "explicit.jar",
                Some(exporting),
                &[ClassFile::class("out/O"), ClassFile::class("kept/K")],
            )
            .jar("auto.jar", None, &[ClassFile::class("in/auto/A")]);
        let text = format!("package {package};\nclass A {{}}\n");
        let mut sources = vec![("src/A.java", text.as_str())];
        let descriptor = format!("module a {{ {requires} }}\n");
        if !requires.is_empty() {
            sources.push(("src/module-info.java", &descriptor));
        }
        let mut all = vec!["-p", "{lib}/explicit.jar:{lib}/auto.jar"];
        all.extend(args);
        Project::new(&sources).with_archives(archives).javac(&all)
    };
    let both = "requires explicit; requires auto;";
    let added = &["--add-modules", "explicit,auto"][..];
    for (requires, args, package, owner) in [
        (both, &[][..], "out", Some("explicit")),
        (both, &[], "out.to.a", Some("explicit")),
        (both, &[], "kept", None),
        (both, &[], "in.auto", Some("auto")),
        (both, &[], "java.util", Some("java.base")),
        (both, &[], "java.sql", None),
        ("", &[], "out", None),
        ("", added, "out", Some("explicit")),
        ("", added, "out.to.a", None),
        ("", added, "in.auto", Some("auto")),
        ("", added, "java.sql", Some("java.sql")),
        ("", added, "jdk.hidden", None),
    ] {
        let project = build(requires, package, args);
        let case = format!("package {package} in module {{ {requires} }} with {args:?}");
        let at = format!("package {package};");
        let arguments = owner.map(|owner| [package, owner]);
        let expected: Vec<Expected<'_>> = arguments
            .iter()
            .map(|arguments| (PackageInOtherModule, at.as_str(), &arguments[..]))
            .collect();
        project.expect(&case, "src/A.java", &expected);
    }
}
