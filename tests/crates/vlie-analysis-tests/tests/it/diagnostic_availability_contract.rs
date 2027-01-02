// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis::composition::{compute_file_diagnostics, file_availability};
use vlie_salsa::Db;
use vlie_test_mocks::{TestDb, timed_parse_observations, with_parse_time};

#[test]
fn slow_parse_caps_only_untracked_composition() {
    use std::time::Duration;
    use vlie_salsa::AvailabilityLevel::*;
    let mut db = TestDb::new();
    db.db_mut()
        .set_parse_observations(timed_parse_observations());
    let file = db.add_java("class A { int n = true; }").0;
    db.seal_workspace();
    let semantic = compute_file_diagnostics(db.db(), file, FullSemantic);
    assert!(!semantic.diagnostics.is_empty());
    let parse = vlie_parse_queries::queries::full_cst(db.db(), file);
    let hash = file.content_hash(db.db());
    let id = file.file_id(db.db());
    // What the full parse reports, with no edit that would rerun a query.
    let observe = |time| {
        let observations = db.db().full_parse_observations();
        with_parse_time(time, || observations.measure(id, hash, || ()));
    };
    observe(Duration::from_secs(5));
    assert!(!compute_file_diagnostics(db.db(), file, FullSemantic).capped);
    observe(Duration::from_secs(6));
    for _ in 0..2 {
        let slow = compute_file_diagnostics(db.db(), file, FullSemantic);
        assert!(slow.capped);
        assert!(slow.diagnostics.is_empty());
        assert!(!slow.partial);
    }
    observe(Duration::ZERO);
    assert!(compute_file_diagnostics(db.db(), file, FullSemantic).capped);
    assert_eq!(vlie_parse_queries::queries::full_cst(db.db(), file), parse);
    assert!(!vlie_inference_bodies::type_diagnostics(db.db(), file).is_empty());
    let rebuilt = db.db().rebuild_into(vlie_salsa::VlieDatabase::new());
    let rebuilt_file = rebuilt.lookup_file(id).unwrap();
    assert!(compute_file_diagnostics(&rebuilt, rebuilt_file, FullSemantic).capped);
    assert_eq!(
        vlie_parse_queries::queries::full_cst(&rebuilt, rebuilt_file),
        parse
    );
    drop(rebuilt);
    db.set_file_text(file, "class A { int n = false; }");
    assert!(!compute_file_diagnostics(db.db(), file, FullSemantic).capped);
    assert_eq!(file_availability(db.db(), file, Lexical), Lexical);
}
