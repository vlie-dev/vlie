// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! White space and comments may stand between the parts of a dotted name
//! (JLS 3.5, 6.2): the name a check compares and reports leaves them out, and
//! the range it reports takes them in.

use vlie_analysis_modules::modules::ModuleDirectiveCheck;
use vlie_diagnostics::DiagnosticKind::{
    ConflictingExports, DuplicateUses, EmptyOrMissingExportedPackage, EmptyOrMissingOpenedPackage,
    InvalidServiceImplementation, ModuleNameMismatch, ModuleNameTerminalDigits, ModuleNotFound,
    ProvidedServiceNotExportedOrUsed, QualifiedTargetModuleNotFound, ServiceIsEnum,
};

use crate::project::{DiagnosticProject as _, Expected, Project};

fn project(descriptor: &str) -> Project {
    Project::new(&[
        ("m/module-info.java", descriptor),
        ("m/a/b/S.java", "package a.b; public interface S {}"),
        ("m/a/b/E.java", "package a.b; public enum E { X }"),
        ("m/a/b/I.java", "package a.b; public class I {}"),
        (
            "m/a/b/G.java",
            "package a.b; public class G implements S {}",
        ),
    ])
}

#[test]
fn a_name_is_reported_without_the_comments_between_its_parts() {
    let cases: &[(&str, &[Expected<'_>])] = &[
        (
            "module m { requires gone /* . */ . one; }",
            &[(
                ModuleNotFound,
                "⟦requires gone /* . */ . one;⟧",
                &["gone.one"],
            )],
        ),
        (
            "module m { exports a\n  . gone; }",
            &[(EmptyOrMissingExportedPackage, "⟦a\n  . gone⟧", &["a.gone"])],
        ),
        (
            "module m { opens a. // no b\n gone; }",
            &[(
                EmptyOrMissingOpenedPackage,
                "⟦a. // no b\n gone⟧",
                &["a.gone"],
            )],
        ),
        (
            "module m { exports a.b to x /**/ . y; }",
            &[(QualifiedTargetModuleNotFound, "⟦x /**/ . y⟧", &["x.y"])],
        ),
        (
            "module m { uses a . b . /**/ E; }",
            &[(ServiceIsEnum, "⟦a . b . /**/ E⟧", &["a.b.E"])],
        ),
        (
            "module m { exports a.b; provides a.b.S with a /**/ .b. I; }",
            &[(
                InvalidServiceImplementation,
                "⟦a /**/ .b. I⟧",
                &["a.b.I", "a.b.S"],
            )],
        ),
        (
            "module m { provides a /**/ . b.S with a.b.G; }",
            &[(
                ProvidedServiceNotExportedOrUsed,
                "⟦provides a /**/ . b.S with a.b.G;⟧",
                &["a.b.S"],
            )],
        ),
        // Only the last part ends in a digit, and the `.` before it is its own.
        (
            "module m . /* 1 */ n2 { }",
            &[(ModuleNameTerminalDigits, "⟦. /* 1 */ n2⟧", &["n2"])],
        ),
    ];
    for (descriptor, expected) in cases {
        project(descriptor).expect(descriptor, "m/module-info.java", expected);
    }
}

#[test]
fn a_name_repeats_however_its_parts_are_spread() {
    let twice = "module m { exports a.b; exports a /* . */ . b; exports a.bb; }";
    project(twice).expect_of(
        &[Box::new(ModuleDirectiveCheck)],
        twice,
        "m/module-info.java",
        &[(ConflictingExports, "⟦exports a /* . */ . b;⟧", &["a.b"])],
    );
    let used = "module m { uses a.b.S; uses a\n.b\n.S; }";
    project(used).expect(
        used,
        "m/module-info.java",
        &[(DuplicateUses, "⟦uses a\n.b\n.S;⟧", &["a.b.S"])],
    );
}

#[test]
fn a_module_name_matches_its_directory_however_its_parts_are_spread() {
    for (name, expected) in [
        ("a /**/ . b", &[] as &[Expected<'_>]),
        (
            "a /**/ . c",
            &[(ModuleNameMismatch, "⟦a /**/ . c⟧", &["a.c", "a.b"])],
        ),
    ] {
        let descriptor = format!("module {name} {{ }}");
        Project::new(&[("a.b/module-info.java", &descriptor)])
            .on_module_source_path(&[("a.b/module-info.java", "a.b")])
            .expect(name, "a.b/module-info.java", expected);
    }
}
