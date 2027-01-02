// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis::all_diagnostics;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;

#[test]
fn earlier_source_path_misses_remove_only_the_shared_classes() {
    let mut db = vlie_test_mocks::TestDb::new();
    db.add_java("class First { p.Z z; p.A a; }");
    let (second, _) = db.add_java("class Second { p.A a; p.M m; p.Z z; }");
    let paths = ["A", "M", "Z"].map(|name| {
        db.add_file_at(
            &format!("sourcepath/p/{name}.java"),
            &format!("package other; class {name} {{}}"),
            Language::Java,
        )
        .1
    });
    db.seal_workspace();
    let source_paths = vlie_salsa::SourcePaths::new(
        db.db(),
        Default::default(),
        Some(vec!["sourcepath".into()]),
        paths.into_iter().collect(),
    );
    db.db_mut().set_source_paths(source_paths);
    let diagnostics = all_diagnostics(db.db(), second);
    let reported: Vec<_> = diagnostics
        .iter()
        .filter(|finding| finding.kind == DiagnosticKind::SourceFileWithoutClass)
        .map(|finding| finding.args[0].as_str())
        .collect();
    assert_eq!(reported, ["p.M"]);
}
