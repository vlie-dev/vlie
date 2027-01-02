// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The warnings over a module declaration, each where it applies, and the
//! javac options that turn each one on and off.

use vlie_diagnostics::DiagnosticKind::{
    self, EmptyOrMissingExportedPackage, EmptyOrMissingOpenedPackage, ModuleNameTerminalDigits,
    ProvidedServiceNotExportedOrUsed, QualifiedTargetModuleNotFound, RequiresAutomaticModule,
    RequiresDeprecatedModule, RequiresModuleDeprecatedForRemoval,
    RequiresTransitiveAutomaticModule, UnresolvedTypeRef,
};

use crate::archives::{Archives, ModuleInfo};
use crate::project::{DiagnosticProject as _, Expected, Project};

const DESCRIPTOR: &str = "m/module-info.java";

/// A module of the package `p`, with an interface and its implementation.
fn module(text: &str) -> Project {
    Project::new(&[
        (DESCRIPTOR, text),
        (
            "m/p/S.java",
            "package p; public interface S { interface T { } }",
        ),
        (
            "m/p/A.java",
            "package p; public class A implements S, S.T { }",
        ),
    ])
}

fn expect_all(cases: &[(&str, &[Expected<'_>])]) {
    for (text, expected) in cases {
        module(text).expect(text, DESCRIPTOR, expected);
    }
}

/// javac reports a later component at the `.` it is selected by.
#[test]
fn a_component_of_a_module_name_does_not_end_in_a_digit() {
    expect_all(&[
        (
            "module m1 { }",
            &[(ModuleNameTerminalDigits, "⟦m1⟧", &["m1"])],
        ),
        (
            "module a.b2.c34 { }",
            &[
                (ModuleNameTerminalDigits, "a⟦.b2⟧", &["b2"]),
                (ModuleNameTerminalDigits, "⟦.c34⟧", &["c34"]),
            ],
        ),
        (
            "module a . b2 { }",
            &[(ModuleNameTerminalDigits, "⟦. b2⟧", &["b2"])],
        ),
        ("module a1b.c2d { }", &[]),
    ]);
}

#[test]
fn a_target_of_an_export_exists() {
    expect_all(&[
        (
            "module m { exports p to gone, java.sql, a.b; }",
            &[
                (QualifiedTargetModuleNotFound, "⟦gone⟧", &["gone"]),
                (QualifiedTargetModuleNotFound, "⟦a.b⟧", &["a.b"]),
            ],
        ),
        (
            "module m { opens p to gone; }",
            &[(QualifiedTargetModuleNotFound, "⟦gone⟧", &["gone"])],
        ),
        ("module m { exports p to m; }", &[]),
        ("module m { exports p to ; }", &[]),
    ]);
}

#[test]
fn an_exported_or_opened_package_has_a_source_in_the_module() {
    expect_all(&[
        (
            "module m { exports p.q; opens p.r; exports p; opens p; }",
            &[
                (EmptyOrMissingExportedPackage, "⟦p.q⟧", &["p.q"]),
                (EmptyOrMissingOpenedPackage, "⟦p.r⟧", &["p.r"]),
            ],
        ),
        // The whole name is the package's, not its start.
        (
            "module m { exports pp; }",
            &[(EmptyOrMissingExportedPackage, "⟦pp⟧", &["pp"])],
        ),
    ]);
}

/// A descriptor alone may be all the editor has read, except on a module
/// source path, which holds every source of the module.
#[test]
fn a_module_with_no_source_lacks_a_package_only_on_a_module_source_path() {
    let text = "module m { exports p; opens q; }";
    let files = &[("src/m/module-info.java", text)];
    Project::new(files).expect("alone", files[0].0, &[]);
    Project::new(files)
        .on_module_source_path(&[(files[0].0, "src/m")])
        .expect(
            "on a module source path",
            files[0].0,
            &[
                (EmptyOrMissingExportedPackage, "exports ⟦p⟧", &["p"]),
                (EmptyOrMissingOpenedPackage, "opens ⟦q⟧", &["q"]),
            ],
        );
}

#[test]
fn a_service_of_the_module_is_exported_or_used_where_it_is_provided() {
    expect_all(&[
        (
            "module m { provides p.S with p.A; }",
            &[(
                ProvidedServiceNotExportedOrUsed,
                "⟦provides p.S with p.A;⟧",
                &["p.S"],
            )],
        ),
        (
            "module m { uses p.A; provides p.S.T with p.A; }",
            &[(
                ProvidedServiceNotExportedOrUsed,
                "⟦provides p.S.T with p.A;⟧",
                &["p.S.T"],
            )],
        ),
        ("module m { exports p; provides p.S with p.A; }", &[]),
        (
            "module m { exports p to java.sql; provides p.S with p.A; }",
            &[],
        ),
        ("module m { uses p.S; provides p.S with p.A; }", &[]),
        (
            "import p.S; module m { uses S; provides p.S with p.A; }",
            &[],
        ),
        // Opening a package gives no module its types.
        (
            "module m { opens p; provides p.S with p.A; }",
            &[(
                ProvidedServiceNotExportedOrUsed,
                "⟦provides p.S with p.A;⟧",
                &["p.S"],
            )],
        ),
        ("module m { provides ; }", &[]),
    ]);
}

/// The package of `p.q.S` is the longer of the module's two packages.
#[test]
fn a_provided_service_belongs_to_the_longest_package_of_its_name() {
    for (exported, expected) in [
        (
            "p",
            &[(
                ProvidedServiceNotExportedOrUsed,
                "⟦provides p.q.S with p.q.A;⟧",
                &["p.q.S"] as &[&str],
            )] as &[Expected<'_>],
        ),
        ("p.q", &[]),
    ] {
        let text = format!("module m {{ exports {exported}; provides p.q.S with p.q.A; }}");
        Project::new(&[
            (DESCRIPTOR, &text),
            ("m/p/C.java", "package p; public class C { }"),
            ("m/p/q/S.java", "package p.q; public interface S { }"),
            (
                "m/p/q/A.java",
                "package p.q; public class A implements S { }",
            ),
        ])
        .expect(&text, DESCRIPTOR, expected);
    }
}

/// Two services of one simple name are two services, and an import names a
/// service as its qualified name does. A name of no type is that error
/// alone.
#[test]
fn a_service_is_used_as_the_type_it_is_and_not_by_its_name() {
    let unused = |directive| {
        (
            ProvidedServiceNotExportedOrUsed,
            directive,
            &["p.S"] as &[&str],
        )
    };
    for (text, expected) in [
        (
            "module m { uses q.S; provides p.S with q.I; }",
            vec![unused("⟦provides p.S with q.I;⟧")],
        ),
        (
            "import p.S; module m { uses q.S; provides S with q.I; }",
            vec![unused("⟦provides S with q.I;⟧")],
        ),
        (
            "import p.S; module m { uses p.S; provides S with q.I; }",
            vec![],
        ),
        (
            "module m { provides p.Gone with q.I; }",
            vec![(UnresolvedTypeRef, "⟦Gone⟧", &["Gone"] as &[&str])],
        ),
    ] {
        Project::new(&[
            (DESCRIPTOR, text),
            ("m/p/S.java", "package p; public interface S { }"),
            ("m/q/S.java", "package q; public interface S { }"),
            ("m/q/I.java", "package q; public class I implements p.S { }"),
        ])
        .expect(text, DESCRIPTOR, &expected);
    }
}

#[test]
fn a_service_of_another_module_needs_no_export_here() {
    let text = "module m { provides java.lang.Runnable with p.R; }";
    Project::new(&[
        (DESCRIPTOR, text),
        (
            "m/p/R.java",
            "package p; public class R implements Runnable { public void run() { } }",
        ),
    ])
    .with_archives(Archives::new().standard_jdk())
    .expect(text, DESCRIPTOR, &[]);
}

/// A module with one of each warning that a `requires` has, on archives.
fn requiring_archives(text: &str) -> Project {
    let old = ModuleInfo {
        name: "java.old",
        deprecated: Some(false),
        ..ModuleInfo::default()
    };
    let doomed = ModuleInfo {
        name: "java.doomed",
        deprecated: Some(true),
        ..ModuleInfo::default()
    };
    let base = ModuleInfo {
        name: "java.base",
        exports: &[("java.lang", &[])],
        ..ModuleInfo::default()
    };
    let jar_old = ModuleInfo {
        name: "jar.old",
        ..old
    };
    let archives = Archives::new()
        .jdk(&[(base, &[]), (old, &[]), (doomed, &[])])
        .jar("automatic.jar", None, &[])
        .jar("old.jar", Some(jar_old), &[]);
    module(text).with_archives(archives)
}

#[test]
fn a_required_module_that_is_automatic_or_deprecated_is_reported_at_its_name() {
    let text = "module m { requires automatic; requires static transitive automatic; \
                requires java.old; requires java.doomed; requires jar.old; requires java.base; }";
    requiring_archives(text).javac(&["-Xlint:all"]).expect(
        text,
        DESCRIPTOR,
        &[
            (
                RequiresAutomaticModule,
                "requires ⟦automatic⟧",
                &["automatic"],
            ),
            (
                RequiresTransitiveAutomaticModule,
                "transitive ⟦automatic⟧",
                &["automatic"],
            ),
            (RequiresDeprecatedModule, "⟦java.old⟧", &["java.old"]),
            (
                RequiresModuleDeprecatedForRemoval,
                "⟦java.doomed⟧",
                &["java.doomed"],
            ),
            (RequiresDeprecatedModule, "⟦jar.old⟧", &["jar.old"]),
        ],
    );
}

#[test]
fn a_required_source_module_is_deprecated_by_its_own_annotation() {
    let text = "module m { requires a; requires b; requires c; requires d; }";
    Project::new(&[
        ("m/module-info.java", text),
        ("a/module-info.java", "@Deprecated module a { }"),
        (
            "b/module-info.java",
            "@Deprecated(since = \"2\", forRemoval = true) module b { }",
        ),
        (
            "c/module-info.java",
            "@Deprecated(forRemoval = false) module c { }",
        ),
        (
            "d/module-info.java",
            "@SuppressWarnings(\"x\") module d { }",
        ),
    ])
    .javac(&["-Xlint:all"])
    .expect(
        text,
        "m/module-info.java",
        &[
            (RequiresDeprecatedModule, "requires ⟦a⟧", &["a"]),
            (RequiresModuleDeprecatedForRemoval, "requires ⟦b⟧", &["b"]),
            (RequiresDeprecatedModule, "requires ⟦c⟧", &["c"]),
        ],
    );
}

/// Each warning with the lint category javac reports it under, whether that
/// category is on by default, and whether the warning is mandatory, which
/// `-nowarn` leaves. The exported package is an error no option turns off.
#[test]
fn each_warning_follows_its_lint_category() {
    let text = "module m1 { requires automatic; requires transitive automatic; \
                requires java.old; requires java.doomed; \
                exports p.none; opens p.gone to lost; provides p.S with p.A; }";
    let warnings: &[(DiagnosticKind, Option<&str>, bool, bool)] = &[
        (ModuleNameTerminalDigits, Some("module"), true, false),
        (QualifiedTargetModuleNotFound, Some("module"), true, false),
        (EmptyOrMissingOpenedPackage, Some("opens"), true, false),
        (ProvidedServiceNotExportedOrUsed, None, true, false),
        (
            RequiresAutomaticModule,
            Some("requires-automatic"),
            false,
            false,
        ),
        (
            RequiresTransitiveAutomaticModule,
            Some("requires-transitive-automatic"),
            true,
            false,
        ),
        (RequiresDeprecatedModule, Some("deprecation"), false, true),
        (
            RequiresModuleDeprecatedForRemoval,
            Some("removal"),
            true,
            true,
        ),
    ];
    let reported = |args: &[&str]| -> Vec<DiagnosticKind> {
        let found = requiring_archives(text)
            .javac(args)
            .module_diagnostics(DESCRIPTOR);
        let mut kinds: Vec<_> = found.iter().map(|d| d.kind).collect();
        assert!(
            kinds.contains(&EmptyOrMissingExportedPackage),
            "{args:?}: {kinds:?}"
        );
        kinds.retain(|kind| warnings.iter().any(|(warning, ..)| warning == kind));
        kinds
    };
    let all: Vec<DiagnosticKind> = reported(&["-Xlint:all"]);
    let defaults = reported(&[]);
    let quiet = reported(&["-nowarn"]);
    let none = reported(&["-Xlint:none"]);
    for (kind, category, default, mandatory) in warnings {
        let runs = |kinds: &[DiagnosticKind]| kinds.contains(kind);
        assert!(runs(&all), "{kind:?} under -Xlint:all");
        assert_eq!(runs(&defaults), *default, "{kind:?} by default");
        assert_eq!(
            runs(&quiet),
            *default && *mandatory,
            "{kind:?} under -nowarn"
        );
        let Some(category) = category else {
            continue;
        };
        assert!(!runs(&none), "{kind:?} under -Xlint:none");
        let on = reported(&[&format!("-Xlint:{category}")]);
        assert!(runs(&on), "{kind:?} under -Xlint:{category}");
        let off = reported(&["-Xlint:all", &format!("-Xlint:-{category}")]);
        assert!(!runs(&off), "{kind:?} under -Xlint:-{category}");
    }
}
