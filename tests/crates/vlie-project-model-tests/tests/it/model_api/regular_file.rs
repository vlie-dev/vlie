// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{ErrorKind, Read};
use vlie_project_model::regular_file::{self, Opened};

#[test]
fn regular_file_adapter_distinguishes_files_directories_and_missing_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("model.json");
    assert!(matches!(regular_file::open(&path), Err(error) if error.kind() == ErrorKind::NotFound));
    assert!(matches!(regular_file::open(root), Ok(Opened::Special)));
    let contents = [0xff, 0x00, b'a'];
    std::fs::write(&path, contents).unwrap();
    let Opened::Regular(mut file) = regular_file::open(&path).unwrap() else {
        panic!("expected a regular file")
    };
    let mut observed = Vec::new();
    file.read_to_end(&mut observed).unwrap();
    assert_eq!(observed, contents);
    assert_eq!(regular_file::read(&path).unwrap(), contents);
    assert_eq!(regular_file::read_workspace(&path, 3).unwrap(), contents);
    assert_eq!(
        regular_file::read_workspace(&path, 2).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(
        regular_file::read_workspace_text(&path, 3)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    std::fs::write(&path, b"").unwrap();
    assert_eq!(regular_file::read_workspace_text(&path, 0).unwrap(), "");
}
