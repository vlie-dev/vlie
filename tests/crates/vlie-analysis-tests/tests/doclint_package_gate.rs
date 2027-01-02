// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Package exclusions gate the registered semantic visitors before dispatch.
//! This binary has one test because the semantic visit counter is process-wide.

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_analysis_symbols::counters::SEMANTIC_VISITS;
use vlie_diagnostics::DiagnosticKind;
use vlie_runtime::counters::check_executions;
use vlie_salsa::{CompilerOptions, JavacOptions, SourceFile};
use vlie_test_mocks::TestDb;
use vlie_test_support as _;

#[test]
fn doclint_excluded_packages_skip_semantic_dispatch() {
    let source = "package p.excluded;
/** Doc. */
interface A {
    static void missing() {}
    /** Doc.
     * @return invalid
     */
    void reference();
}";
    let setup = |options: &[&str]| {
        let (mut db, file) = TestDb::single_java(source);
        let args: Vec<String> = options.iter().map(|option| option.to_string()).collect();
        let options = CompilerOptions::new(
            db.db(),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(JavacOptions::parse(&args)),
            BTreeMap::new(),
            Arc::from([]),
        );
        db.db_mut().set_compiler_options(options);
        (db, file)
    };
    let analyze = |db: &TestDb, file: SourceFile| {
        let kinds = [
            DiagnosticKind::DocMissingComment,
            DiagnosticKind::DocReturnInvalid,
        ];
        let before = kinds.map(check_executions);
        let visits = SEMANTIC_VISITS.get();
        let diagnostics = vlie_analysis::all_diagnostics(db.db(), file);
        let ran = kinds.map(check_executions);
        let ran = [ran[0] - before[0], ran[1] - before[1]];
        let reported = kinds.map(|kind| diagnostics.iter().any(|d| d.kind == kind));
        (SEMANTIC_VISITS.get() - visits, ran, reported)
    };
    let (off_db, off_file) = setup(&["-Xdoclint:none"]);
    let off = analyze(&off_db, off_file);
    let (included_db, included_file) =
        setup(&["-Xdoclint:missing,reference", "-Xdoclint/package:p.*"]);
    let included = analyze(&included_db, included_file);
    let (mut db, file) = setup(&[
        "-Xdoclint:missing,reference",
        "-Xdoclint/package:p.*,-p.excluded",
    ]);
    let excluded = analyze(&db, file);
    assert_eq!(
        excluded, off,
        "excluded doclint visitors must not be dispatched"
    );
    assert!(
        included.0 > off.0,
        "included doclint visitors were dispatched"
    );
    assert_eq!(included.1, [1, 1]);
    assert_eq!(included.2, [true, true]);
    assert_eq!(off.1, [0, 0]);
    assert_eq!(off.2, [false, false]);

    db.set_file_text(file, &source.replace("p.excluded", "p.included"));
    let after_edit = analyze(&db, file);
    assert_eq!(
        after_edit, included,
        "a package edit opens the memoized gate"
    );
    db.set_file_text(file, source);
    let restored = analyze(&db, file);
    assert_eq!(
        restored, off,
        "restoring the excluded package closes the gate"
    );
}
