// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A module declaration stands in no package, so it names only `public`
//! classes as services and as the implementations of another module
//! (JLS 6.6.1, 7.7.3, 7.7.4). The expected faults are those javac 25 reports
//! for the same sources.

use vlie_diagnostics::DiagnosticKind::{
    InaccessibleType, ProvidedServiceNotExportedOrUsed, ServiceImplementationNotInModule,
    ServiceImplementationNotPublic, ServiceImplementationWithoutNoArgsConstructor,
    TypeNotVisibleAcrossModule,
};

use crate::archives::{Archives, ClassFile, ModuleInfo, PRIVATE, PUBLIC, STATIC};
use crate::project::{DiagnosticProject as _, Expected, Project};

const OUTER: &str = "package p; public class O {
  public interface Open {}
  interface Plain { class Deep {} }
  protected static class Kept { public interface In {} }
  private static class Own { public static class Deep {} }
}";

/// Asserts what the module of `descriptor` reports, which holds `p.O`, a
/// package-private `p.H` with a public member, and an implementation `q.I`.
fn expect(descriptor: &str, expected: &[Expected<'_>]) {
    Project::new(&[
        ("m/module-info.java", descriptor),
        ("m/p/O.java", OUTER),
        ("m/p/H.java", "package p; interface H { interface In {} }"),
        (
            "m/q/I.java",
            "package q; public class I { public I(int x) {} }",
        ),
    ])
    .expect(descriptor, "m/module-info.java", expected);
}

#[test]
fn a_used_service_is_public_with_every_class_around_it() {
    let cases: &[(&str, Option<(&str, &str)>)] = &[
        ("p.O", None),
        ("p.O.Open", None),
        ("p.H", Some(("H", "package-private"))),
        ("p.H.In", Some(("H", "package-private"))),
        ("p.O.Plain", Some(("Plain", "package-private"))),
        ("p.O.Plain.Deep", Some(("Plain", "package-private"))),
        ("p.O.Kept", Some(("Kept", "protected"))),
        ("p.O.Kept.In", Some(("Kept", "protected"))),
        ("p.O.Own", Some(("Own", "private"))),
        ("p.O.Own.Deep", Some(("Own", "private"))),
    ];
    for (name, hidden) in cases {
        let at = format!("⟦{name}⟧");
        let args = hidden.map(|(class, access)| [class, access]);
        let expected: Vec<Expected<'_>> = args
            .iter()
            .map(|args| (InaccessibleType, at.as_str(), &args[..]))
            .collect();
        expect(&format!("module m {{ uses {name}; }}"), &expected);
    }
}

/// javac reports the `.` that selects the hidden class, and for a hidden
/// top-level class, which reads as a package there, the `.` after it.
#[test]
fn a_hidden_class_is_reported_at_the_dot_javac_names_it_at() {
    for (name, before) in [
        ("p.H", "H"),
        ("p.H.In", "In"),
        ("p.O.Plain", "Plain"),
        ("p.O.Plain.Deep", "Plain"),
        ("p.O.Own.Deep", "Own"),
    ] {
        let descriptor = format!("module m {{ uses {name}; }}");
        let project = Project::new(&[
            ("m/module-info.java", descriptor.as_str()),
            ("m/p/O.java", OUTER),
            ("m/p/H.java", "package p; interface H { interface In {} }"),
        ]);
        let found = project.module_diagnostics("m/module-info.java");
        let places: Vec<_> = found.iter().map(|d| usize::from(d.reported_at())).collect();
        let dot = descriptor.find(&format!(".{before}")).unwrap();
        assert_eq!(places, [dot], "{name}");
    }
}

/// Two uses of a hidden class are two errors, and no repetition.
#[test]
fn a_hidden_service_repeats_nothing() {
    expect(
        "module m { uses p.H; /**/ uses p.H; \
         provides p.O.Own with q.I; /**/ provides p.O.Own with q.I; }",
        &[
            (InaccessibleType, "{ uses ⟦p.H⟧", &["H", "package-private"]),
            (
                InaccessibleType,
                "/**/ uses ⟦p.H⟧",
                &["H", "package-private"],
            ),
            (
                InaccessibleType,
                "; provides ⟦p.O.Own⟧",
                &["Own", "private"],
            ),
            (
                ServiceImplementationWithoutNoArgsConstructor,
                "p.O.Own with ⟦q.I⟧; /**/",
                &["q.I"],
            ),
            (
                InaccessibleType,
                "/**/ provides ⟦p.O.Own⟧",
                &["Own", "private"],
            ),
            (
                ServiceImplementationWithoutNoArgsConstructor,
                "with ⟦q.I⟧; }",
                &["q.I"],
            ),
        ],
    );
}

/// javac puts a service out of reach before it asks who uses it.
#[test]
fn a_hidden_service_is_not_called_unused() {
    let descriptor = "module m { provides p.H with q.I; provides p.T with p.T; }";
    Project::new(&[
        ("m/module-info.java", descriptor),
        ("m/p/H.java", "package p; class H {}"),
        ("m/p/T.java", "package p; public class T {}"),
        ("m/q/I.java", "package q; public class I {}"),
    ])
    .expect(
        descriptor,
        "m/module-info.java",
        &[
            (InaccessibleType, "⟦p.H⟧", &["H", "package-private"]),
            (
                ProvidedServiceNotExportedOrUsed,
                "⟦provides p.T with p.T;⟧",
                &["p.T"],
            ),
        ],
    );
}

/// An import in a module declaration is out of reach by itself, and so is
/// each place that uses the name.
#[test]
fn an_imported_service_is_reported_at_its_simple_name() {
    expect(
        "import p.H; module m { uses H; }",
        &[(InaccessibleType, "uses ⟦H⟧", &["H", "package-private"])],
    );
}

/// The module's own implementation is found whatever its access, which is
/// then the fault J04008 names; another module's is not found.
#[test]
fn a_hidden_implementation_is_named_by_the_module_it_is_in() {
    let descriptor = "module m { requires n; uses p.S; \
                      provides p.S with p.Own, r.Other, r.O.In, r.O.Open; }";
    Project::new(&[
        ("m/module-info.java", descriptor),
        ("m/p/S.java", "package p; public class S {}"),
        ("m/p/Own.java", "package p; class Own extends S {}"),
        ("n/module-info.java", "module n { exports r; }"),
        ("n/r/Other.java", "package r; class Other extends p.S {}"),
        (
            "n/r/O.java",
            "package r; public class O { protected static class In extends p.S {} \
             public static class Open extends p.S {} }",
        ),
    ])
    .expect(
        descriptor,
        "m/module-info.java",
        &[
            (ServiceImplementationNotPublic, "⟦p.Own⟧", &["p.Own"]),
            (InaccessibleType, "⟦r.Other⟧", &["Other", "package-private"]),
            (InaccessibleType, "⟦r.O.In⟧", &["In", "protected"]),
            (
                ServiceImplementationNotInModule,
                "⟦provides⟧",
                &["r.O.Open"],
            ),
        ],
    );
}

/// A Kotlin `internal` class is `public` on the JVM, and a `private`
/// top-level one is package-private.
#[test]
fn a_kotlin_service_has_the_access_of_its_class_file() {
    let cases: &[(&str, &[Expected<'_>])] = &[
        ("interface T", &[]),
        ("internal interface T", &[]),
        (
            "private interface T",
            &[(InaccessibleType, "⟦p.T⟧", &["T", "package-private"])],
        ),
    ];
    for (class, expected) in cases {
        Project::new(&[
            ("m/module-info.java", "module m { uses p.T; }"),
            ("m/p/T.kt", &format!("package p\n{class}")),
        ])
        .expect(class, "m/module-info.java", expected);
    }
}

#[test]
fn a_library_class_is_named_by_its_access_too() {
    let lib = ModuleInfo {
        name: "lib",
        exports: &[("lp", &[])],
        ..ModuleInfo::default()
    };
    let archives = Archives::new().standard_jdk().jar(
        "lib.jar",
        Some(lib),
        &[
            ClassFile::interface("lp/S"),
            ClassFile {
                access: 0x0020,
                ..ClassFile::class("lp/Hidden")
            },
            ClassFile::class("lp/O"),
            ClassFile {
                access: 0x0020,
                nested: &[PRIVATE | STATIC],
                ..ClassFile::class("lp/O$Own")
            },
            ClassFile {
                nested: &[PUBLIC | STATIC],
                ..ClassFile::class("lp/O$Open")
            },
        ],
    );
    let descriptor = "module m { requires lib; uses lp.S; uses lp.Hidden; \
                      uses lp.O.Own; uses lp.O.Open; provides lp.S with lp.Hidden; }";
    Project::new(&[("m/module-info.java", descriptor)])
        .with_archives(archives)
        .javac(&["--module-path", "{lib}/lib.jar"])
        .expect(
            descriptor,
            "m/module-info.java",
            &[
                (
                    InaccessibleType,
                    "uses ⟦lp.Hidden⟧",
                    &["Hidden", "package-private"],
                ),
                (InaccessibleType, "uses ⟦lp.O.Own⟧", &["Own", "private"]),
                (
                    InaccessibleType,
                    "with ⟦lp.Hidden⟧",
                    &["Hidden", "package-private"],
                ),
            ],
        );
}

/// A package the module can't see is the one error at each name of it: no
/// repetition is counted and no rule is checked over the class.
#[test]
fn a_type_of_an_unseen_package_repeats_nothing() {
    let descriptor = "module m { requires n; uses h.T; /**/ uses h.T; \
                      provides p.S with h.T, /**/ h.T; uses p.S; }";
    let args: &[&str] = &["T", "n", "h", "m"];
    Project::new(&[
        ("m/module-info.java", descriptor),
        ("m/p/S.java", "package p; public interface S {}"),
        ("n/module-info.java", "module n {}"),
        ("n/h/T.java", "package h; public class T {}"),
    ])
    .expect(
        descriptor,
        "m/module-info.java",
        &[
            (TypeNotVisibleAcrossModule, "n; uses ⟦h.T⟧", args),
            (TypeNotVisibleAcrossModule, "/**/ uses ⟦h.T⟧", args),
            (TypeNotVisibleAcrossModule, "with ⟦h.T⟧", args),
            (TypeNotVisibleAcrossModule, "/**/ ⟦h.T⟧", args),
        ],
    );
}
