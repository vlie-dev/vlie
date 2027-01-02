// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The written-class access query follows its declaring graph.
use crate::project::Project;
const USE: &str = "a/pa/Use.java";

/// The written-type access query shares the graph's incremental visibility
/// facts while leaving the resolved class identity available for diagnostics.
#[test]
fn written_class_access_follows_descriptor_edits() {
    use vlie_jpms::{ClassModuleAccess, class_module_access};

    let mut project = Project::new(&[
        ("a/module-info.java", "module a {}"),
        (USE, "package pa; class Use { pd.D d; }"),
        ("d/module-info.java", "module d { exports pd; }"),
        ("d/pd/D.java", "package pd; public class D {}"),
    ]);
    let access = |project: &Project| {
        let db = project.db.db();
        let source = project.file(USE);
        let class = vlie_declaration_index::resolve_type_id_from(db, source.file_id(db), "pd", "D")
            .expect("the declaration remains known across module edits");
        class_module_access(db, source, class)
    };
    assert_eq!(access(&project), ClassModuleAccess::Unreadable);
    project.edit("a/module-info.java", "module a { requires d; }");
    assert_eq!(access(&project), ClassModuleAccess::Visible);
    project.edit("d/module-info.java", "module d { exports pd to x; }");
    assert_eq!(access(&project), ClassModuleAccess::Unexported);
    project.edit("d/module-info.java", "module d { exports pd to a; }");
    assert_eq!(access(&project), ClassModuleAccess::Visible);
}

/// Unnamed readers resolve visible system modules, while unplaced sources
/// of a named workspace have no known module access facts.
#[test]
fn unnamed_and_unknown_written_class_access() {
    use crate::archives::Archives;
    use vlie_jpms::{ClassModuleAccess, class_module_access};
    use vlie_salsa::{DeclOrigin, FqName, TypeId};

    let project =
        Project::new(&[("Use.java", "class Use {}")]).with_archives(Archives::new().standard_jdk());
    let access = |project: &Project, package: &str, name: &str| {
        let db = project.db.db();
        let class = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments(package, &[name]),
        );
        class_module_access(db, project.file("Use.java"), class)
    };
    assert_eq!(
        access(&project, "java.lang", "String"),
        ClassModuleAccess::Visible
    );
    assert_eq!(
        access(&project, "jdk.internal.misc", "Unsafe"),
        ClassModuleAccess::Unexported
    );
    assert_eq!(
        access(&project, "jdk.hidden", "Secret"),
        ClassModuleAccess::Unreadable
    );
    assert_eq!(
        access(&project, "absent", "Missing"),
        ClassModuleAccess::Unknown
    );

    let project = Project::new(&[
        ("m/module-info.java", "module m {}"),
        ("Use.java", "class Use {}"),
    ])
    .with_archives(Archives::new().standard_jdk());
    assert_eq!(
        access(&project, "jdk.internal.misc", "Unsafe"),
        ClassModuleAccess::Unknown
    );
}
