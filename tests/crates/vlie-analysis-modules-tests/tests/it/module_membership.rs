// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which module a file compiles into, and the directives it is compiled
//! against (JLS 7.7.5, REQ-2856).
//!
//! A source here has no space before a name a test expects a report at: the
//! syntax tree gives a node the space before it, and the analysis trims every
//! range once, after the checks (REQ-3419).

use vlie_diagnostics::DiagnosticKind;

use crate::archives::{Archives, ClassFile, ModuleInfo};
use crate::graphs::{compile, modules, named, on_source_path, patch};
use crate::project::{DiagnosticProject as _, Expected, Project};

/// Where no compilation is known, a patched file reads the descriptor whose
/// root is closest above it, and the module's common directives under none.
#[test]
fn a_patched_file_of_no_compilation_reads_the_closest_descriptor() {
    const USE: &str = "package a;import kit.Kit;\nclass Use {}\n";
    let project = Project::new(&[
        ("a/module-info.java", "module a {}\n"),
        ("a/it/module-info.java", "module a { requires kit; }\n"),
        ("kit/module-info.java", "module kit { exports kit; }\n"),
        ("kit/kit/Kit.java", "package kit;\npublic class Kit {}\n"),
        ("other/module-info.java", "module other {}\n"),
        ("a/a/Use.java", USE),
        ("a/it/a/Use.java", USE),
        ("other/a/Use.java", USE),
    ])
    .placed(vec![
        ("a/a/Use.java", patch("a")),
        ("a/it/a/Use.java", patch("a")),
        ("other/a/Use.java", patch("a")),
    ]);
    let unread: Expected<'_> = (
        DiagnosticKind::PackageNotVisible,
        "import kit.Kit;",
        &["kit", "a", "kit"],
    );
    project.expect("the outer descriptor", "a/a/Use.java", &[unread]);
    project.expect("the closer descriptor", "a/it/a/Use.java", &[]);
    project.expect("the merged directives", "other/a/Use.java", &[]);
}

/// A file patched into a module of the module path is compiled against that
/// module's descriptor; an automatic module and one nothing describes state
/// no `requires`, which leaves every rule over the file out (REQ-9784).
#[test]
fn a_file_patched_into_a_module_path_module_reads_its_descriptor() {
    const USE: &str = "package u;import seen.S;import unseen.U;\nclass Use {}\n";
    let exporting = |name, package| ModuleInfo {
        name,
        exports: package,
        ..ModuleInfo::default()
    };
    let lib = ModuleInfo {
        name: "lib",
        requires: &[("seen", false)],
        ..ModuleInfo::default()
    };
    let archives = Archives::new()
        .jar("lib.jar", Some(lib), &[])
        .jar("auto.jar", None, &[])
        .jar(
            "seen.jar",
            Some(exporting("seen", &[("seen", &[])])),
            &[ClassFile::class("seen/S")],
        )
        .jar(
            "unseen.jar",
            Some(exporting("unseen", &[("unseen", &[])])),
            &[ClassFile::class("unseen/U")],
        );
    let mut project = Project::new(&[("src/u/Use.java", USE)])
        .with_archives(archives)
        .javac(&["-p", "{lib}/"]);
    let unread: Expected<'_> = (
        DiagnosticKind::PackageNotVisible,
        "import unseen.U;",
        &["unseen", "lib", "unseen"],
    );
    for (module, expected) in [
        ("lib", &[unread][..]),
        ("auto", &[]),
        ("nothing.declares.it", &[]),
    ] {
        project = project.placed(vec![("src/u/Use.java", patch(module))]);
        assert_eq!(
            modules(&project, ["src/u/Use.java"])[..],
            named(&[Some(module)])
        );
        project.expect(module, "src/u/Use.java", expected);
    }
}

/// REQ-9784: where nothing says which module a file compiles into, no
/// module rule holds over it; what says it is a compilation, a module path,
/// or a workspace without any named module.
#[test]
fn a_file_is_in_the_unnamed_module_only_where_something_says_so() {
    const USE: &str = "package u;import jdk.internal.misc.Unsafe;\nclass Use {}\n";
    let hidden: Expected<'_> = (
        DiagnosticKind::PackageNotExportedToUnnamed,
        "import jdk.internal.misc.Unsafe;",
        &["jdk.internal.misc", "java.base"],
    );
    let with = |descriptor: bool, path: &'static str| {
        let mut sources = vec![(path, USE)];
        if descriptor {
            sources.push(("m/module-info.java", "module m {}\n"));
        }
        Project::new(&sources).with_archives(Archives::new().standard_jdk())
    };
    const AT: &str = "app/u/Use.java";
    with(false, AT).expect("no named module", AT, &[hidden]);
    with(true, AT).expect("beside a named module", AT, &[]);
    with(false, "").expect("no path", "", &[]);
    with(true, AT)
        .javac(&["-p", "/lib"])
        .expect("given a module path", AT, &[hidden]);
    with(false, AT)
        .placed(vec![(AT, on_source_path("absent", "app"))])
        .expect("a module directory without a descriptor", AT, &[]);
    let mut compiled = with(true, AT);
    compile(&mut compiled, &[(AT, ":app/main")], &[], &[]);
    compiled.expect("compiled by itself", AT, &[hidden]);
    let mut compiled = with(true, AT);
    compile(
        &mut compiled,
        &[(AT, ":m/main"), ("m/module-info.java", ":m/main")],
        &[],
        &[],
    );
    compiled.expect(
        "compiled into m",
        AT,
        &[(
            DiagnosticKind::TypeNotVisibleAcrossModule,
            "import jdk.internal.misc.Unsafe;",
            &["Unsafe", "java.base", "jdk.internal.misc", "m"],
        )],
    );
}
