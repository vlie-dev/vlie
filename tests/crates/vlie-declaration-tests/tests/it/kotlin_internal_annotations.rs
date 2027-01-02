// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{has_low_priority_in_overload_resolution, has_only_input_types};

#[test]
fn internal_overload_annotations_resolve_identity_with_imports_and_aliases() {
    let (db_user, file_user) = vlie_test_mocks::TestDb::single_kotlin(
        r#"
        annotation class LowPriorityInOverloadResolution
        annotation class OnlyInputTypes
        @LowPriorityInOverloadResolution
        fun <@OnlyInputTypes T> userAnnotated(x: T): T = x
    "#,
    );
    let db_u = db_user.db();
    let tree_u = vlie_item_tree::queries::item_tree(db_u, file_user);
    let f_u = tree_u
        .items
        .iter()
        .find_map(|i| match i {
            vlie_item_tree::Item::Function(f) => Some(f),
            _ => None,
        })
        .expect("function");
    assert!(!has_low_priority_in_overload_resolution(
        db_u,
        Some(file_user.file_id(db_u)),
        &f_u.annotations
    ));
    assert!(!has_only_input_types(
        db_u,
        Some(file_user.file_id(db_u)),
        &f_u.type_params[0].annotations
    ));

    let (db_real, file_real) = vlie_test_mocks::TestDb::single_kotlin(
        r#"
        import kotlin.internal.LowPriorityInOverloadResolution as LowPrio
        import kotlin.internal.OnlyInputTypes
        @LowPrio
        fun <@OnlyInputTypes T> internalAnnotated(x: T): T = x
    "#,
    );
    let db_r = db_real.db();
    let tree_r = vlie_item_tree::queries::item_tree(db_r, file_real);
    let f_r = tree_r
        .items
        .iter()
        .find_map(|i| match i {
            vlie_item_tree::Item::Function(f) => Some(f),
            _ => None,
        })
        .expect("function");
    assert!(has_low_priority_in_overload_resolution(
        db_r,
        Some(file_real.file_id(db_r)),
        &f_r.annotations
    ));
    assert!(has_only_input_types(
        db_r,
        Some(file_real.file_id(db_r)),
        &f_r.type_params[0].annotations
    ));
}
