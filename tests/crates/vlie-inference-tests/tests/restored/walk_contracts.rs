// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/walk/contracts.rs`.

use vlie_hir_queries::FunctionLoc;
use vlie_test_mocks::TestDb;

#[test]
fn escaping_member_run_on_type_param_and_anonymous_object_not_marked_in_place() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\ninline fun <T, R> T.run(block: T.() -> R): R = block()");
    let (sf, _) = db.add_kotlin(
        r#"
            open class Box {
                fun run(block: () -> Unit) {}
            }
            class Plain
            fun <T : Box> onTypeParam(t: T, p: String?) {
                var x = p
                t.run { x = null }
                if (x != null) {
                    x.length
                }
            }
            fun onAnonymous(p: String?) {
                val box = object {
                    fun run(block: () -> Unit) {}
                }
                var x = p
                box.run { x = null }
                if (x != null) {
                    x.length
                }
            }
            fun onPlain(plain: Plain, p: String?) {
                var x = p
                plain.run { x = null }
                if (x != null) {
                    x.length
                }
            }
            "#,
    );
    db.seal_workspace();
    let db = db.db();
    let file_id = sf.file_id(db);
    let type_param_fn = FunctionLoc::of_member(
        db,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(2),
        0,
    );
    let anon_fn = FunctionLoc::of_member(
        db,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(3),
        0,
    );
    let plain_fn = FunctionLoc::of_member(
        db,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(4),
        0,
    );

    let tp_res = crate::infer_compat::inference_cyclic(db, type_param_fn);
    assert!(
        tp_res.capture_in_place_closures().is_empty(),
        "escaping member `Box.run` on `<T : Box>` must not be marked in-place via `kotlin.run`"
    );
    let anon_res = crate::infer_compat::inference_cyclic(db, anon_fn);
    assert!(
        anon_res.capture_in_place_closures().is_empty(),
        "escaping member `run` on anonymous object must not be marked in-place via `kotlin.run`"
    );
    let plain_res = crate::infer_compat::inference_cyclic(db, plain_fn);
    assert!(
        !plain_res.capture_in_place_closures().is_empty(),
        "control: `Plain` has no member `run`, so `kotlin.run` must classify the lambda in-place"
    );
}
