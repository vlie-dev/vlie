// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The rules on the directives of one module body: what may not be written
//! twice, and which modifiers a directive may not have (JLS 7.7).

use vlie_analysis_modules::modules::{ModuleDirectiveCheck, ModuleDirectiveOperandCheck};
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind::{
    ConflictingExports, ConflictingOpens, DuplicateQualifiedTarget, DuplicateRequires,
    ModifierOnRequiresJavaBase, OpensInOpenModule,
};

use crate::project::{DiagnosticProject as _, Expected, Project};

/// A case: what it shows, the descriptor, and what a check reports in it.
type Case<'a> = (&'a str, &'a str, &'a [Expected<'a>]);

/// A module of an interface, two implementations of it, and an enum, with
/// the descriptor `text`.
fn module(text: &str) -> Project {
    Project::new(&[
        ("module-info.java", text),
        ("p/S.java", "package p; public interface S {}"),
        ("p/A.java", "package p; public class A implements S {}"),
        ("p/B.java", "package p; public class B implements S {}"),
        ("p/E.java", "package p; public enum E {}"),
    ])
}

fn expect_all(check: fn() -> Box<dyn SemanticCheck>, cases: &[Case<'_>]) {
    for (case, text, expected) in cases {
        module(text).expect_of(&[check()], case, "module-info.java", expected);
    }
}

fn repetitions() -> Box<dyn SemanticCheck> {
    Box::new(ModuleDirectiveCheck)
}

fn operands() -> Box<dyn SemanticCheck> {
    Box::new(ModuleDirectiveOperandCheck)
}

#[test]
fn a_module_is_required_once_whatever_the_modifiers() {
    expect_all(
        repetitions,
        &[
            (
                "the same directive",
                "module m { requires java.base; requires java.base; }",
                &[(
                    DuplicateRequires,
                    "; ⟦requires java.base;⟧ }",
                    &["java.base"],
                )],
            ),
            (
                "other modifiers",
                "module m { requires java.sql; requires static transitive java.sql; }",
                &[(
                    DuplicateRequires,
                    "⟦requires static transitive java.sql;⟧",
                    &["java.sql"],
                )],
            ),
            (
                "each repetition",
                "module m { requires java.sql; requires java.sql; /**/ requires java.sql; }",
                &[
                    (
                        DuplicateRequires,
                        "; ⟦requires java.sql;⟧ /**/",
                        &["java.sql"],
                    ),
                    (
                        DuplicateRequires,
                        "/**/ ⟦requires java.sql;⟧",
                        &["java.sql"],
                    ),
                ],
            ),
            (
                "two modules, one name the start of the other",
                "module m { requires java.sql; requires java.sql.rowset; }",
                &[],
            ),
        ],
    );
}

/// javac reports `module.not.found` at both names and no repetition.
#[test]
fn a_module_that_does_not_exist_is_not_required_twice() {
    expect_all(
        repetitions,
        &[("missing", "module m { requires gone; requires gone; }", &[])],
    );
}

#[test]
fn a_package_is_exported_once_and_opened_once() {
    expect_all(
        repetitions,
        &[
            (
                "exported twice",
                "module m { exports p; exports p; }",
                &[(ConflictingExports, "; ⟦exports p;⟧ }", &["p"])],
            ),
            (
                "exported to other modules",
                "module m { exports p to java.sql; exports p to java.xml; }",
                &[(ConflictingExports, "⟦exports p to java.xml;⟧", &["p"])],
            ),
            (
                "opened twice",
                "module m { opens p; opens p to java.sql; }",
                &[(ConflictingOpens, "⟦opens p to java.sql;⟧", &["p"])],
            ),
            (
                "exported and opened",
                "module m { exports p; opens p; }",
                &[],
            ),
            (
                "a package and its subpackage",
                "module m { exports p; exports p.q; opens p; opens p.q; }",
                &[],
            ),
        ],
    );
}

#[test]
fn a_directive_without_a_name_repeats_nothing() {
    for check in [repetitions, operands] {
        expect_all(
            check,
            &[
                ("requires", "module m { requires ; requires ; }", &[]),
                ("exports", "module m { exports ; exports ; }", &[]),
                ("opens", "open module m { opens ; }", &[]),
                ("uses", "module m { uses ; uses ; }", &[]),
                ("provides", "module m { provides ; provides ; }", &[]),
            ],
        );
    }
}

#[test]
fn a_package_names_each_target_module_once() {
    expect_all(
        operands,
        &[
            (
                "exported",
                "module m { exports p to a.b, a.c, a.b; }",
                &[(DuplicateQualifiedTarget, ", ⟦a.b⟧;", &["a.b", "p"])],
            ),
            (
                "opened",
                "module m { opens p to a, a, a; }",
                &[
                    (DuplicateQualifiedTarget, "to a, ⟦a⟧", &["a", "p"]),
                    (DuplicateQualifiedTarget, "⟦a⟧;", &["a", "p"]),
                ],
            ),
            (
                "by a second directive of the package",
                "module m { exports p to a; exports p to b, a; }",
                &[(DuplicateQualifiedTarget, "b, ⟦a⟧", &["a", "p"])],
            ),
            (
                "distinct targets, packages and directives",
                "module m { exports p to a, b; opens p to a, b; exports q to a; }",
                &[],
            ),
            (
                "a target with no name",
                "module m { exports p to a, ; }",
                &[],
            ),
        ],
    );
}

#[test]
fn an_open_module_opens_no_package() {
    expect_all(
        operands,
        &[
            (
                "open",
                "open module m { opens p; exports p; opens q to a; }",
                &[
                    (OpensInOpenModule, "⟦opens p;⟧", &[]),
                    (OpensInOpenModule, "⟦opens q to a;⟧", &[]),
                ],
            ),
            ("not open", "module m { opens p; }", &[]),
            ("named open", "module open { opens p; }", &[]),
        ],
    );
}

#[test]
fn only_java_base_rejects_static_and_only_where_it_is_first_required() {
    expect_all(
        operands,
        &[
            (
                "static",
                "module m { requires static java.base; }",
                &[(
                    ModifierOnRequiresJavaBase,
                    "⟦requires static java.base;⟧",
                    &["static"],
                )],
            ),
            (
                "static and transitive",
                "module m { requires transitive static java.base; }",
                &[(
                    ModifierOnRequiresJavaBase,
                    "⟦requires transitive static java.base;⟧",
                    &["static"],
                )],
            ),
            (
                "transitive",
                "module m { requires transitive java.base; }",
                &[],
            ),
            (
                "another module",
                "module m { requires static java.sql; }",
                &[],
            ),
            (
                "a repetition",
                "module m { requires java.base; requires static java.base; }",
                &[],
            ),
        ],
    );
}

/// JDK 9 compiled `requires static java.base`, and `-source 9` still does.
#[test]
fn java_base_rejects_static_from_java_10() {
    let text = "module m { requires static java.base; }";
    let expected: [(u8, &[Expected<'_>]); 2] = [
        (9, &[]),
        (
            10,
            &[(
                ModifierOnRequiresJavaBase,
                "⟦requires static java.base;⟧",
                &["static"],
            )],
        ),
    ];
    for (level, expected) in expected {
        let case = format!("Java {level}");
        module(text)
            .java(level)
            .expect_of(&[operands()], &case, "module-info.java", expected);
    }
}
