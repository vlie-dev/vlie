// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlied_engine::worker_client::{worker_editor_buffers, worker_text_sources};

#[test]
fn standalone_workers_have_no_daemon_buffers() {
    let root = Path::new("missing-workspace");
    assert!(worker_text_sources(None, root).unwrap().is_empty());
    assert!(worker_editor_buffers(None, root).unwrap().is_empty());
}
