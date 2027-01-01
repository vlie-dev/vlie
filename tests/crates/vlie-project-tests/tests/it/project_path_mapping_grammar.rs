// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_project_model::path_map::split_declaration;

/// Only the drive letter's own colon belongs to a client root.
#[test]
fn a_declaration_splits_after_a_windows_drive() {
    for (client, daemon) in [
        ("/workspace", "/host/workspace"),
        ("/workspace", r"\\?\D:\host"),
        (r"C:\workspace", "/host/workspace"),
        ("C:/workspace", r"D:\host"),
        (r"\\?\C:\workspace", r"\\?\D:\host"),
        (r"\\?\UNC\server\share", r"D:\host"),
        (r"\\server\share", r"D:\host"),
    ] {
        assert_eq!(
            split_declaration(&format!("{client}:{daemon}")),
            Some((client, daemon))
        );
    }
    for malformed in ["", "/workspace", r"C:\workspace", r"\\?\C:\workspace"] {
        assert_eq!(split_declaration(malformed), None, "{malformed}");
    }
}
