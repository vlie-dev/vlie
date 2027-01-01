// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashSet;
use vlie_salsa::VlieDatabase;
use vlie_lsp_session::delivery::configuration::{ConfigurationNotices, descriptorless_configuration, newly_active_configuration};
use vlie_lsp_session::diagnostics::Rendering;

#[test]
fn missing_platform_notice_is_delivered_once_until_the_fault_clears() {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::write(workspace.path().join("A.java"), "class A {}").unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, workspace.path());
    let cp = vlie_salsa::ClasspathInput::new(&db, Vec::new().into());
    db.set_classpath(cp);
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let mut active = FxHashSet::default();
    let notices = |db: &VlieDatabase| ConfigurationNotices(descriptorless_configuration(db));
    let first = newly_active_configuration(&mut active, notices(&db));
    assert!(first.iter().any(|d| d.code() == "J33062"));
    assert!(newly_active_configuration(&mut active, notices(&db)).is_empty());
    let installed = vlie_salsa::ClasspathInput::new(
        &db,
        vec![vlie_salsa::JarEntry::jdk_companion(
            "rt.jar".into(),
            [1; 16],
        )]
        .into(),
    );
    db.set_classpath(installed);
    assert!(newly_active_configuration(&mut active, notices(&db)).is_empty());
    db.set_classpath(cp);
    let returned = newly_active_configuration(&mut active, notices(&db));
    assert_eq!(returned.len(), 1);
    assert_eq!(returned[0].code(), "J33062");
    std::fs::write(workspace.path().join("pom.xml"), "<project/>").unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, workspace.path());
    let cp = vlie_salsa::ClasspathInput::new(&db, Vec::new().into());
    db.set_classpath(cp);
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    assert!(descriptorless_configuration(&db).is_empty());
    let reports = vlie_lsp_session::diagnostics::compilation_reports(&db, Rendering::default());
    assert!(
        reports
            .iter()
            .any(|(path, report)| path.ends_with("pom.xml")
                && report.sources.iter().any(|d| d.code() == "J33062"))
    );
}
