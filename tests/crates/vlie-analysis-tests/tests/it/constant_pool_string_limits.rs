// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;

use vlie_analysis_hir_java::java::string_limits::{BodyStrings, Entry, OPERAND_READS};
use vlie_type_model::constant::ConstantString;

/// A chain of additions is flattened once from its outermost one, not
/// again from each addition inside it.
#[test]
fn a_chain_of_additions_reads_each_operand_once() {
    const ADDITIONS: usize = 100;
    for first in ["i", "\"\""] {
        let chain = " + i".repeat(ADDITIONS);
        let source = format!("class T {{ Object f(int i) {{ return {first}{chain}; }} }}");
        let (mut db, file) = TestDb::single_java(&source);
        db.seal_workspace();
        let db = db.db();
        OPERAND_READS.set(0);
        for func in vlie_hir_queries::file_functions(db, file) {
            let bwsm = vlie_hir_queries::function_body(db, func);
            let constants = vlie_name_resolution::constant::body_constants(db, func);
            let strings = BodyStrings::new(db, func, &bwsm.body, &constants, true);
            assert!(strings.collect().is_empty(), "{first}");
        }
        // Each addition but the outermost one, and each term.
        assert_eq!(OPERAND_READS.get(), 2 * ADDITIONS, "{first}");
    }
}

/// A chain of constants that each double the one before reaches a length
/// no `usize` holds, which stays the largest one.
#[test]
fn a_string_of_saturated_length_overflows_its_recipe() {
    let longest = (0..80).fold(ConstantString::from("ab"), |text, _| text.concat(&text));
    assert_eq!(longest.utf16_len(), usize::MAX);
    let recipe = |constants: &[&ConstantString], others| Entry::Recipe {
        constants: constants.iter().copied().cloned().collect(),
        others,
    };
    let short = ConstantString::from("ab");
    assert!(recipe(&[&longest], 1).overflows());
    assert!(recipe(&[&short, &longest, &longest], 2).overflows());
    assert!(!recipe(&[&short], 1).overflows());
    assert!(Entry::Value(longest.clone()).is_rejected_by_gen());
    assert!(Entry::Argument(longest).overflows());
}
