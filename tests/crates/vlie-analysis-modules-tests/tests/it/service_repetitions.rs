// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A module uses a service once, provides it once, and names each
//! implementation of it once (JLS 7.7.3, 7.7.4). javac 25 compares the
//! classes the names give, reports one error at a name, and counts a name of
//! no class as no use of anything.

use vlie_diagnostics::DiagnosticKind::{
    DuplicateServiceImplementation, DuplicateUses, InvalidServiceImplementation,
    RepeatedProvidesForService, ServiceImplementationWithoutNoArgsConstructor, ServiceIsEnum,
    UnresolvedTypeRef,
};

use crate::project::{DiagnosticProject as _, Expected, Project};

/// A case: what it shows, the descriptor, and what its module reports.
type Case<'a> = (&'a str, &'a str, &'a [Expected<'a>]);

fn expect_all(cases: &[Case<'_>]) {
    for (case, text, expected) in cases {
        Project::new(&[
            ("module-info.java", text),
            ("p/S.java", "package p; public interface S {}"),
            ("p/A.java", "package p; public class A implements S {}"),
            ("p/B.java", "package p; public class B implements S {}"),
            ("p/E.java", "package p; public enum E {}"),
            (
                "p/Args.java",
                "package p; public class Args implements S { public Args(int x) {} }",
            ),
        ])
        .expect(case, "module-info.java", expected);
    }
}

#[test]
fn a_service_is_used_once_and_provided_once() {
    expect_all(&[
        (
            "used twice",
            "module m { exports p; uses p.S; uses p.S; }",
            &[(DuplicateUses, "; ⟦uses p.S;⟧ }", &["p.S"])],
        ),
        (
            "used three times",
            "module m { exports p; uses p.S; uses p.S; /**/ uses p.S; }",
            &[
                (DuplicateUses, "; ⟦uses p.S;⟧ /**/", &["p.S"]),
                (DuplicateUses, "/**/ ⟦uses p.S;⟧", &["p.S"]),
            ],
        ),
        (
            "provided twice",
            "module m { exports p; provides p.S with p.A; provides p.S with p.B; }",
            &[(
                RepeatedProvidesForService,
                "⟦provides p.S with p.B;⟧",
                &["p.S"],
            )],
        ),
        (
            "used and provided",
            "module m { exports p; uses p.S; provides p.S with p.A; }",
            &[],
        ),
        (
            "two services",
            "module m { exports p; uses p.S; uses p.A; }",
            &[],
        ),
        (
            "two services with one implementation",
            "module m { exports p; provides p.S with p.A; provides p.A with p.A; }",
            &[],
        ),
    ]);
}

/// javac compares the types two directives name, so a simple name repeats a
/// qualified one.
#[test]
fn a_service_repeats_under_another_spelling_of_its_name() {
    expect_all(&[(
        "imported",
        "import p.*; module m { exports p; uses S; uses p.S; \
         provides p.S with A; provides S with B; }",
        &[
            (DuplicateUses, "⟦uses p.S;⟧", &["p.S"]),
            (RepeatedProvidesForService, "⟦provides S with B;⟧", &["S"]),
        ],
    )]);
}

/// An unresolved name is that error at each place, and an enum is no service
/// to have been used before: javac reports neither as a repetition.
#[test]
fn a_name_of_no_service_does_not_repeat() {
    expect_all(&[
        (
            "an unresolved one",
            "module m { exports p; uses p.Gone; /**/ uses p.Gone; \
             provides p.None with p.A; /**/ provides p.None with p.A; }",
            &[
                (UnresolvedTypeRef, "p; uses p.⟦Gone⟧", &["Gone"]),
                (UnresolvedTypeRef, "/**/ uses p.⟦Gone⟧", &["Gone"]),
                (UnresolvedTypeRef, "Gone; provides p.⟦None⟧", &["None"]),
                (UnresolvedTypeRef, "/**/ provides p.⟦None⟧", &["None"]),
            ],
        ),
        (
            "an enum",
            "module m { exports p; uses p.E; /**/ uses p.E; }",
            &[
                (ServiceIsEnum, "p; uses ⟦p.E⟧", &["p.E"]),
                (ServiceIsEnum, "/**/ uses ⟦p.E⟧", &["p.E"]),
            ],
        ),
    ]);
}

/// javac knows a service as provided by the implementations it has.
#[test]
fn a_service_with_no_resolved_implementation_is_not_provided_yet() {
    expect_all(&[(
        "an unresolved implementation",
        "module m { exports p; provides p.S with p.Gone; provides p.S with p.A; \
         /**/ provides p.S with p.B; }",
        &[
            (UnresolvedTypeRef, "⟦Gone⟧", &["Gone"]),
            (
                RepeatedProvidesForService,
                "/**/ ⟦provides p.S with p.B;⟧",
                &["p.S"],
            ),
        ],
    )]);
}

#[test]
fn a_service_names_each_implementation_once() {
    expect_all(&[
        (
            "in one directive",
            "module m { exports p; provides p.S with p.A, p.B, p.A; }",
            &[(DuplicateServiceImplementation, "B, ⟦p.A⟧", &["p.A", "p.S"])],
        ),
        (
            "by a second directive of the service",
            "module m { exports p; provides p.S with p.A; provides p.S with p.B, p.A; }",
            &[
                (
                    RepeatedProvidesForService,
                    "⟦provides p.S with p.B, p.A;⟧",
                    &["p.S"],
                ),
                (DuplicateServiceImplementation, "B, ⟦p.A⟧", &["p.A", "p.S"]),
            ],
        ),
        (
            "under another spelling",
            "import p.A; module m { exports p; provides p.S with A, p.A; }",
            &[(DuplicateServiceImplementation, "A, ⟦p.A⟧", &["p.A", "p.S"])],
        ),
        (
            "an unresolved one",
            "module m { exports p; provides p.S with p.Gone, /**/ p.Gone; }",
            &[
                (UnresolvedTypeRef, "with p.⟦Gone⟧", &["Gone"]),
                (UnresolvedTypeRef, "/**/ p.⟦Gone⟧", &["Gone"]),
            ],
        ),
    ]);
}

/// The fault of a repeated implementation is the one error at its name.
#[test]
fn a_repeated_implementation_with_a_fault_has_the_fault_alone() {
    expect_all(&[
        (
            "no constructor to call",
            "module m { exports p; provides p.S with p.Args, /**/ p.Args; }",
            &[
                (
                    ServiceImplementationWithoutNoArgsConstructor,
                    "with ⟦p.Args⟧",
                    &["p.Args"],
                ),
                (
                    ServiceImplementationWithoutNoArgsConstructor,
                    "/**/ ⟦p.Args⟧",
                    &["p.Args"],
                ),
            ],
        ),
        (
            "no subtype",
            "module m { exports p; provides p.B with p.A, /**/ p.A; }",
            &[
                (InvalidServiceImplementation, "with ⟦p.A⟧", &["p.A", "p.B"]),
                (InvalidServiceImplementation, "/**/ ⟦p.A⟧", &["p.A", "p.B"]),
            ],
        ),
    ]);
}

/// What a class lacks as an implementation does not depend on the service,
/// except that no class is a subtype of a service that is none.
#[test]
fn the_implementations_of_an_unresolved_service_are_judged_by_themselves() {
    expect_all(&[(
        "a constructor, and a repetition in one directive",
        "module m { exports p; provides p.None with p.Args, p.A, p.B, p.A; }",
        &[
            (UnresolvedTypeRef, "⟦None⟧", &["None"]),
            (
                ServiceImplementationWithoutNoArgsConstructor,
                "⟦p.Args⟧",
                &["p.Args"],
            ),
            (
                DuplicateServiceImplementation,
                "p.B, ⟦p.A⟧",
                &["p.A", "p.None"],
            ),
        ],
    )]);
}
