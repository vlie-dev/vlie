// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Engine command dispatch rejects agent configuration commands (`REQ-6225`).

#[test]
fn the_engine_refuses_agent_commands() {
    let out = std::process::Command::new(crate::vlied_beside(&crate::vlie_bin()))
        .args(["--oneshot", "agent", "status"])
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(2), "{out:?}");
}
