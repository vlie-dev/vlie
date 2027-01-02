// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic recovery when a class has no known module.
use crate::archives::{Archives, ClassFile};
use crate::project::{DiagnosticProject as _, Project};
use vlie_analysis_modules::module_graph::module_holds_class;
use vlie_salsa::{DeclOrigin, FqName, TypeId};

const FROM: &str = "a/pa/A.java";

/// A platform archive without module descriptors, as JDK 8's `rt.jar`,
/// leaves the module of its classes unknown.
#[test]
fn a_platform_class_of_no_described_package_has_no_module() {
    let archives =
        Archives::new()
            .standard_jdk()
            .jar("rt.jar", None, &[ClassFile::class("sun/old/Old")]);
    let project = Project::new(&[(FROM, "package pa;\nimport sun.old.Old;\nclass A {}\n")])
        .with_archives(archives);
    let db = project.db.db();
    let class = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("sun.old", &["Old"]),
    );
    assert!(
        ["java.base", "rt", "sun.old"]
            .iter()
            .all(|name| !module_holds_class(db, project.file(FROM), name, class))
    );
    project.expect("an unknown module", FROM, &[]);
}
