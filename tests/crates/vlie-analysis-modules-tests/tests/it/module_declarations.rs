// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where a module declaration may stand, and that a file holds one
//! (JLS 7.3, 7.7).

use vlie_analysis_modules::modules::{DuplicateModuleCheck, PackageInModuleInfoCheck};
use vlie_analysis_semantic_context::semantic::run_semantic_checks;
use vlie_diagnostics::DiagnosticKind::{
    DuplicateModule, ModuleDeclarationOutsideModuleInfo, PackageDeclarationInModuleInfo,
};
use vlie_parse_queries::positioning::significant_range;

use crate::project::{DiagnosticProject as _, Expected, Project, range_of};

/// javac stops at the end of the first declaration, where it expected the
/// end of the file.
#[test]
fn a_module_after_the_first_is_reported_at_the_end_of_the_first() {
    let text = "module a { } // one\nopen module b { }\nmodule c { }\n";
    let project = Project::new(&[("module-info.java", text)]);
    let found = run_semantic_checks(
        project.db.db(),
        project.file("module-info.java"),
        &[Box::new(DuplicateModuleCheck)],
    );
    let file = project.file("module-info.java");
    let root = vlie_parse_queries::queries::full_cst(project.db.db(), file).cst();
    let places: Vec<_> = found
        .iter()
        .map(|d| (d.kind, significant_range(&root, d.range), d.reported_at()))
        .collect();
    let first_end = range_of(text, "module a { }").end();
    assert_eq!(
        places,
        [
            (DuplicateModule, range_of(text, "open module b"), first_end),
            (DuplicateModule, range_of(text, "module c"), first_end),
        ]
    );
}

#[test]
fn one_module_is_no_duplicate_beside_other_declarations() {
    for text in [
        "module a { }",
        "package p; module a { }",
        "import java.util.*; module a { } class C { }",
        "class C { } class D { }",
    ] {
        let project = Project::new(&[("module-info.java", text)]);
        project.expect_of(
            &[Box::new(DuplicateModuleCheck)],
            text,
            "module-info.java",
            &[],
        );
    }
}

#[test]
fn a_module_is_declared_only_in_its_own_file_and_that_file_has_no_package() {
    let cases: &[(&str, &str, &[Expected<'_>])] = &[
        ("module-info.java", "module m { }", &[]),
        ("src/a/module-info.java", "open module m { }", &[]),
        (
            "module-info.java",
            "package p.q; module m { }",
            &[(PackageDeclarationInModuleInfo, "⟦package p.q;⟧", &[])],
        ),
        // No module: an ordinary unit, whatever the file's name.
        ("module-info.java", "package p; class C { }", &[]),
        ("Other.java", "package p; class C { }", &[]),
        (
            "Other.java",
            "module m { }",
            &[(ModuleDeclarationOutsideModuleInfo, "⟦module⟧", &[])],
        ),
        // The name of the file decides, and its package is not judged again.
        (
            "p/Module-Info.java",
            "package p; open module m { }",
            &[(ModuleDeclarationOutsideModuleInfo, "⟦module⟧", &[])],
        ),
        // The first module alone is judged; the second has an error of its own.
        (
            "Other.java",
            "module a { } open module b { }",
            &[(ModuleDeclarationOutsideModuleInfo, "⟦module⟧ a", &[])],
        ),
    ];
    for (path, text, expected) in cases {
        Project::new(&[(path, text)]).expect_of(
            &[Box::new(PackageInModuleInfoCheck)],
            text,
            path,
            expected,
        );
    }
}
