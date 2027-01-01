// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0




/// A cancelled first scan can install a platform after the index failed.
/// Full semantic availability alone must never admit a clean empty check.
#[test]
fn failed_index_refuses_commands_even_at_full_semantic() {
    let mut state = vlie_lsp_tests::state::closed_state();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    assert!(state.command_index_ready());
    vlie_lsp_session::executor::indexing_failed(
        &mut state,
        async_lsp::ErrorCode::REQUEST_CANCELLED,
        "cancelled".into(),
    );
    assert!(!state.command_index_ready());
}
